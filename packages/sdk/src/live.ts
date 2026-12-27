// SPDX-License-Identifier: Apache-2.0
// The live stream (doc 08 §5): `GET /v1/live?topics=…` as Server-Sent Events over `fetch`, so it
// works with a bearer key in Node and the browser alike. Frames: `ready` (the topics), `sync` (a
// flow's ticker input), `event` (the public projection of an event) and `resync` (the server
// dropped this subscriber's backlog: re-read what you show). Reconnects with `Last-Event-ID`.
// No money action ever rides the stream; the stream is never a dependency.

import { errorFromResponse } from "./errors.ts";
import type { Transport } from "./http.ts";
import { earnedNano, type InstantLike, measureSkewNs } from "./ticker.ts";
import type { Sync } from "./types.ts";

/** One parsed SSE frame. */
export interface SseFrame {
  event: string;
  data: string;
  id: string | undefined;
  retry: number | undefined;
}

export interface LiveHandlers {
  onReady?: (info: { topics: string[] }) => void;
  onSync?: (sync: Sync) => void;
  onEvent?: (event: Record<string, unknown>) => void;
  onResync?: () => void;
  /** A connection failed; the subscription keeps retrying unless `reconnect` is false. */
  onError?: (error: unknown) => void;
}

export interface LiveOptions {
  /** Reconnect after a drop (default true). */
  reconnect?: boolean;
  /** Abort to close the subscription. */
  signal?: AbortSignal;
}

/** An open subscription. */
export interface LiveSubscription {
  /** The last `sync` per flow. */
  readonly syncs: ReadonlyMap<string, Sync>;
  /** Exact earnings of a flow now (nanominor), from its last sync, clamped at `stops_at`. */
  earnedNano(flow: string, now?: InstantLike): bigint | undefined;
  /** Resolves when the subscription ends (closed, aborted, or reconnect off and the stream ended). */
  readonly done: Promise<void>;
  close(): void;
}

/** Incremental SSE parser: feed text chunks, get whole frames. */
export class SseParser {
  #buf = "";
  #event = "";
  #data: string[] = [];
  #id: string | undefined;
  #retry: number | undefined;
  lastEventId: string | undefined;

  push(chunk: string): SseFrame[] {
    this.#buf += chunk;
    const out: SseFrame[] = [];
    for (;;) {
      const nl = this.#buf.search(/\r\n|\r|\n/);
      if (nl < 0) break;
      // a "\r" at the end of the buffer may be the first half of "\r\n": wait for the next chunk
      if (this.#buf[nl] === "\r" && nl === this.#buf.length - 1) break;
      const line = this.#buf.slice(0, nl);
      const len = this.#buf.startsWith("\r\n", nl) ? 2 : 1;
      this.#buf = this.#buf.slice(nl + len);
      if (line === "") {
        if (this.#data.length > 0 || this.#event) {
          if (this.#id !== undefined) this.lastEventId = this.#id;
          out.push({
            event: this.#event || "message",
            data: this.#data.join("\n"),
            id: this.#id,
            retry: this.#retry,
          });
        }
        this.#event = "";
        this.#data = [];
        this.#id = undefined;
        this.#retry = undefined;
        continue;
      }
      if (line.startsWith(":")) continue;
      const i = line.indexOf(":");
      const field = i < 0 ? line : line.slice(0, i);
      let value = i < 0 ? "" : line.slice(i + 1);
      if (value.startsWith(" ")) value = value.slice(1);
      if (field === "event") this.#event = value;
      else if (field === "data") this.#data.push(value);
      else if (field === "id") this.#id = value;
      else if (field === "retry" && /^\d+$/.test(value)) this.#retry = Number(value);
    }
    return out;
  }
}

/** Subscribe to `topics` (`flow:flow_…`, `payee:pye_…`, `payer:pyr_…`, `account`). */
export function subscribe(
  t: Transport,
  topics: string[],
  handlers: LiveHandlers,
  opts: LiveOptions = {},
): LiveSubscription {
  const syncs = new Map<string, Sync>();
  const skews = new Map<string, bigint>();
  const ctl = new AbortController();
  opts.signal?.addEventListener("abort", () => ctl.abort(), { once: true });
  const reconnect = opts.reconnect ?? true;
  let lastEventId: string | undefined;
  let retryMs = 1_000;

  const dispatch = (f: SseFrame) => {
    let data: unknown;
    try {
      data = f.data ? JSON.parse(f.data) : {};
    } catch {
      return;
    }
    if (f.event === "sync") {
      const s = data as Sync;
      syncs.set(s.flow, s);
      skews.set(s.flow, measureSkewNs(s));
      handlers.onSync?.(s);
    } else if (f.event === "event") handlers.onEvent?.(data as Record<string, unknown>);
    else if (f.event === "ready") handlers.onReady?.(data as { topics: string[] });
    else if (f.event === "resync") handlers.onResync?.();
  };

  const once = async () => {
    const headers: Record<string, string> = {
      accept: "text/event-stream",
      ...t.baseHeaders(),
    };
    if (lastEventId) headers["last-event-id"] = lastEventId;
    const res = await t.fetchImpl(t.url("/v1/live", { topics: topics.join(",") }), {
      headers,
      signal: ctl.signal,
    });
    if (!res.ok || !res.body) {
      const text = await res.text().catch(() => "");
      let body: unknown = text;
      try {
        body = JSON.parse(text);
      } catch {
        /* keep text */
      }
      throw errorFromResponse(res.status, body);
    }
    retryMs = 1_000;
    const parser = new SseParser();
    const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      for (const f of parser.push(value)) {
        if (f.retry !== undefined) retryMs = f.retry;
        dispatch(f);
      }
      lastEventId = parser.lastEventId ?? lastEventId;
    }
  };

  const done = (async () => {
    while (!ctl.signal.aborted) {
      try {
        await once();
      } catch (e) {
        if (ctl.signal.aborted) break;
        handlers.onError?.(e);
        const status = (e as { status?: number }).status;
        if (status === 401 || status === 403) break;
      }
      if (!reconnect || ctl.signal.aborted) break;
      await new Promise((r) => setTimeout(r, retryMs));
      retryMs = Math.min(retryMs * 2, 30_000);
    }
  })();

  return {
    syncs,
    done,
    earnedNano(flow: string, now: InstantLike = Date.now()) {
      const s = syncs.get(flow);
      return s ? earnedNano(s, now, skews.get(flow) ?? 0n) : undefined;
    },
    close() {
      ctl.abort();
    },
  };
}
