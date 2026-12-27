// SPDX-License-Identifier: Apache-2.0
/**
 * A Server-Sent Events client over `fetch` (not `EventSource`, which cannot send an
 * `Authorization` header for a widget's publishable key, nor report why a connection failed).
 *
 * - Parses the `text/event-stream` format (`event:`, `data:`, `id:`, `retry:`, comments).
 * - Reconnects with exponential backoff and jitter, honouring the server's `retry:` as the floor,
 *   and resumes with `Last-Event-ID`.
 * - Reports `connecting` / `live` / `down` with the time of the last message, so a page can say
 *   "as of 14:32" while the stream is down. Money actions never travel over the stream.
 */

export interface SseMessage {
  event: string;
  data: string;
  id: string | null;
}

export type LiveState = "connecting" | "live" | "down";

export interface LiveStatus {
  state: LiveState;
  /** Wall-clock ms when this state began. */
  since: number;
  /** Wall-clock ms of the last message (sync, event or comment), if any. */
  lastMessageAt: number | null;
  /** Consecutive failed attempts. */
  attempt: number;
  /** Why the last attempt failed. */
  reason: string | null;
  /** True when retrying will not help (401/403): sign in again. */
  fatal: boolean;
}

/** Incremental `text/event-stream` parser (WHATWG HTML §9.2.6). */
export class SseParser {
  private buffer = "";
  private event = "";
  private data: string[] = [];
  private id: string | null = null;
  lastEventId: string | null = null;
  retry: number | null = null;

  constructor(private readonly onMessage: (message: SseMessage) => void) {}

  /** Feeds a decoded chunk; dispatches every complete message. */
  push(chunk: string): void {
    this.buffer += chunk;
    for (;;) {
      const nl = this.buffer.search(/\r\n|\r|\n/);
      if (nl < 0) break;
      // A lone `\r` at the end of the buffer may be the first half of `\r\n`: wait for more.
      if (this.buffer[nl] === "\r" && nl === this.buffer.length - 1) break;
      const width = this.buffer.startsWith("\r\n", nl) ? 2 : 1;
      const line = this.buffer.slice(0, nl);
      this.buffer = this.buffer.slice(nl + width);
      this.line(line);
    }
  }

  private line(line: string): void {
    if (line === "") {
      this.dispatch();
      return;
    }
    if (line.startsWith(":")) return; // comment
    const colon = line.indexOf(":");
    const field = colon < 0 ? line : line.slice(0, colon);
    let value = colon < 0 ? "" : line.slice(colon + 1);
    if (value.startsWith(" ")) value = value.slice(1);
    switch (field) {
      case "event":
        this.event = value;
        break;
      case "data":
        this.data.push(value);
        break;
      case "id":
        if (!value.includes("\0")) this.id = value;
        break;
      case "retry":
        if (/^\d+$/.test(value)) this.retry = Number(value);
        break;
      default:
        break;
    }
  }

  private dispatch(): void {
    if (this.id !== null) this.lastEventId = this.id;
    if (this.data.length > 0) {
      this.onMessage({
        event: this.event || "message",
        data: this.data.join("\n"),
        id: this.lastEventId,
      });
    }
    this.event = "";
    this.data = [];
    this.id = null;
  }
}

export interface SseOptions {
  /** The stream URL; a function is re-read on every (re)connect. */
  url: string | (() => string);
  headers?: Record<string, string> | (() => Record<string, string>);
  credentials?: RequestCredentials;
  fetch?: typeof fetch;
  onMessage: (message: SseMessage) => void;
  onStatus?: (status: LiveStatus) => void;
  /** First retry delay; doubled per failure up to `maxBackoffMs`. Default 1 000. */
  minBackoffMs?: number;
  /** Default 30 000. */
  maxBackoffMs?: number;
  /** Reconnect when nothing (not even a comment) arrives for this long. 0 (default) = never. */
  idleTimeoutMs?: number;
  /** Wall clock in ms (tests). */
  now?: () => number;
  /** Timer (tests). */
  setTimer?: (fn: () => void, ms: number) => unknown;
  clearTimer?: (handle: unknown) => void;
  /** Jitter source in [0, 1) (tests). */
  random?: () => number;
}

export class SseConnection {
  private abort: AbortController | null = null;
  private timer: unknown = null;
  private idleTimer: unknown = null;
  private stopped = true;
  private lastEventId: string | null = null;
  private serverRetry: number | null = null;
  private status: LiveStatus;
  private readonly now: () => number;
  private readonly setTimer: (fn: () => void, ms: number) => unknown;
  private readonly clearTimer: (handle: unknown) => void;

  constructor(private readonly options: SseOptions) {
    this.now = options.now ?? (() => Date.now());
    this.setTimer = options.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
    this.clearTimer =
      options.clearTimer ?? ((h) => clearTimeout(h as ReturnType<typeof setTimeout>));
    this.status = {
      state: "connecting",
      since: this.now(),
      lastMessageAt: null,
      attempt: 0,
      reason: null,
      fatal: false,
    };
  }

  get current(): LiveStatus {
    return this.status;
  }

  get resumeId(): string | null {
    return this.lastEventId;
  }

  start(): void {
    if (!this.stopped) return;
    this.stopped = false;
    void this.connect();
  }

  stop(): void {
    this.stopped = true;
    this.abort?.abort();
    this.abort = null;
    if (this.timer !== null) this.clearTimer(this.timer);
    if (this.idleTimer !== null) this.clearTimer(this.idleTimer);
    this.timer = null;
    this.idleTimer = null;
  }

  /** Drops the current connection and reconnects now (topics changed, or the network came back). */
  restart(): void {
    this.stop();
    this.status = { ...this.status, attempt: 0, fatal: false };
    this.start();
  }

  private setStatus(patch: Partial<LiveStatus>): void {
    const next = { ...this.status, ...patch };
    if (patch.state && patch.state !== this.status.state) next.since = this.now();
    this.status = next;
    this.options.onStatus?.(next);
  }

  private touch(): void {
    this.status = { ...this.status, lastMessageAt: this.now() };
    const idle = this.options.idleTimeoutMs ?? 0;
    if (idle > 0) {
      if (this.idleTimer !== null) this.clearTimer(this.idleTimer);
      this.idleTimer = this.setTimer(() => {
        this.idleTimer = null;
        this.abort?.abort();
      }, idle);
    }
  }

  private async connect(): Promise<void> {
    if (this.stopped) return;
    const controller = new AbortController();
    this.abort = controller;
    if (this.status.state !== "connecting") this.setStatus({ state: "connecting" });
    const url = typeof this.options.url === "function" ? this.options.url() : this.options.url;
    const extra =
      typeof this.options.headers === "function" ? this.options.headers() : this.options.headers;
    const headers: Record<string, string> = {
      accept: "text/event-stream",
      "cache-control": "no-cache",
      ...extra,
    };
    if (this.lastEventId !== null) headers["last-event-id"] = this.lastEventId;
    const doFetch = this.options.fetch ?? globalThis.fetch.bind(globalThis);
    let reason = "The live stream closed.";
    let fatal = false;
    try {
      const response = await doFetch(url, {
        method: "GET",
        headers,
        credentials: this.options.credentials ?? "include",
        signal: controller.signal,
        cache: "no-store",
      });
      const type = response.headers.get("content-type") ?? "";
      if (!response.ok || !type.includes("text/event-stream") || !response.body) {
        fatal = response.status === 401 || response.status === 403;
        reason = response.ok
          ? "The server did not answer with an event stream."
          : `The live stream answered ${response.status}.`;
        await response.body?.cancel().catch(() => undefined);
      } else {
        this.setStatus({ state: "live", attempt: 0, reason: null, fatal: false });
        this.touch();
        const parser = new SseParser((message) => {
          this.lastEventId = message.id ?? this.lastEventId;
          this.options.onMessage(message);
        });
        const reader = response.body.getReader();
        const decoder = new TextDecoder();
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          this.touch();
          parser.push(decoder.decode(value, { stream: true }));
          if (parser.retry !== null) this.serverRetry = parser.retry;
          if (parser.lastEventId !== null) this.lastEventId = parser.lastEventId;
        }
      }
    } catch (error) {
      if (this.stopped) return;
      reason = error instanceof Error ? error.message : String(error);
    }
    if (this.stopped || this.abort !== controller) return;
    this.abort = null;
    const attempt = this.status.attempt + 1;
    this.setStatus({ state: "down", attempt, reason, fatal });
    if (fatal) return;
    this.timer = this.setTimer(() => {
      this.timer = null;
      void this.connect();
    }, this.backoff(attempt));
  }

  /** `min(max, floor × 2^(attempt−1))` with ±20 % jitter; never below the server's `retry:`. */
  backoff(attempt: number): number {
    const floor = Math.max(this.options.minBackoffMs ?? 1000, this.serverRetry ?? 0);
    const max = Math.max(this.options.maxBackoffMs ?? 30_000, floor);
    const base = Math.min(max, floor * 2 ** Math.max(0, attempt - 1));
    const jitter = 0.8 + 0.4 * (this.options.random ?? Math.random)();
    return Math.max(floor, Math.round(base * jitter));
  }
}
