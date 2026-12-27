// SPDX-License-Identifier: Apache-2.0
import { describe, expect, it, vi } from "vitest";
import { LiveHub, type LiveStatus, SseConnection, type SseMessage, SseParser } from "../src/index";

describe("SSE parser", () => {
  it("parses events, ids, retry, comments and multi-line data across chunk boundaries", () => {
    const seen: SseMessage[] = [];
    const p = new SseParser((m) => seen.push(m));
    p.push("retry: 3000\n\n: ping\n\nevent: sync\nid: 7\nda");
    p.push('ta: {"a":1}\r\n\r\ndata: line one\ndata: line two\n');
    p.push("\nevent: event\r");
    p.push("\ndata: x\n\n");
    expect(p.retry).toBe(3000);
    expect(seen).toEqual([
      { event: "sync", data: '{"a":1}', id: "7" },
      { event: "message", data: "line one\nline two", id: "7" },
      { event: "event", data: "x", id: "7" },
    ]);
  });
});

/** A fetch that serves scripted streams; each call takes the next script. */
function scriptedFetch(scripts: (string[] | number)[]) {
  const calls: { headers: Headers }[] = [];
  const fetchFn = (async (_url: RequestInfo | URL, init?: RequestInit) => {
    calls.push({ headers: new Headers(init?.headers) });
    const script = scripts.shift();
    if (script === undefined) return new Promise<Response>(() => {});
    if (typeof script === "number") return new Response("no", { status: script });
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        for (const chunk of script) c.enqueue(new TextEncoder().encode(chunk));
        c.close();
      },
    });
    return new Response(body, { headers: { "content-type": "text/event-stream" } });
  }) as typeof fetch;
  return { calls, fetchFn };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("SSE connection", () => {
  it("reconnects with Last-Event-ID and backs off exponentially", async () => {
    const { calls, fetchFn } = scriptedFetch([
      ["event: sync\nid: 41\ndata: {}\n\n"],
      503,
      ["id: 42\ndata: {}\n\n"],
    ]);
    const timers: { fn: () => void; ms: number }[] = [];
    const statuses: LiveStatus[] = [];
    const messages: SseMessage[] = [];
    const conn = new SseConnection({
      url: "/v1/live?topics=account",
      fetch: fetchFn,
      onMessage: (m) => messages.push(m),
      onStatus: (s) => statuses.push(s),
      setTimer: (fn, ms) => timers.push({ fn, ms }),
      clearTimer: () => {},
      random: () => 0.5,
    });
    conn.start();
    await flush();
    await flush();
    expect(messages[0]?.id).toBe("41");
    expect(statuses.map((s) => s.state)).toEqual(["live", "down"]);
    expect(timers[0]?.ms).toBe(1000);

    timers.shift()?.fn();
    await flush();
    await flush();
    expect(calls[1]?.headers.get("last-event-id")).toBe("41");
    expect(conn.current.state).toBe("down");
    expect(conn.current.attempt).toBe(2);
    expect(timers[0]?.ms).toBe(2000);

    timers.shift()?.fn();
    await flush();
    await flush();
    expect(calls[2]?.headers.get("last-event-id")).toBe("41");
    expect(messages[1]?.id).toBe("42");
    conn.stop();
  });

  it("stops retrying on 401", async () => {
    const { fetchFn } = scriptedFetch([401]);
    const timers: unknown[] = [];
    const conn = new SseConnection({
      url: "/v1/live",
      fetch: fetchFn,
      onMessage: () => {},
      setTimer: (fn) => timers.push(fn),
      clearTimer: () => {},
    });
    conn.start();
    await flush();
    await flush();
    expect(conn.current).toMatchObject({ state: "down", fatal: true });
    expect(timers).toHaveLength(0);
  });

  it("caps backoff and honours the server's retry floor", () => {
    const conn = new SseConnection({ url: "/", onMessage: () => {}, random: () => 0.5 });
    expect(conn.backoff(1)).toBe(1000);
    expect(conn.backoff(4)).toBe(8000);
    expect(conn.backoff(20)).toBe(30_000);
  });
});

describe("live hub", () => {
  it("keeps the newest sync per flow and dispatches events", async () => {
    vi.useFakeTimers();
    const sync = (serverNow: string, settled: string) =>
      JSON.stringify({
        flow: "flow_1",
        settled,
        residue_nano: "0",
        rate: { num: "10", den: "3" },
        currency: "USD",
        state: "accruing",
        settled_through: serverNow,
        stops_at: null,
        server_now: serverNow,
      });
    const { fetchFn } = scriptedFetch([
      [
        `event: sync\nid: 1\ndata: ${sync("2026-11-06T15:01:00.000000000Z", "2.00")}\n\n`,
        `event: event\nid: 2\ndata: {"id":"evt_1","type":"flow.paused"}\n\n`,
      ],
    ]);
    const hub = new LiveHub({
      url: (t) => `/v1/live?topics=${t.join(",")}`,
      fetch: fetchFn,
      debounceMs: 1,
    });
    const events: string[] = [];
    hub.onEvent((e) => events.push(e.type));
    // A REST read older than the stream's sync must not replace it, and vice versa.
    hub.ingest(JSON.parse(sync("2026-11-06T15:00:00.000000000Z", "0.00")));
    const off = hub.subscribe(["flow:flow_1"]);
    await vi.advanceTimersByTimeAsync(5);
    vi.useRealTimers();
    await flush();
    await flush();
    expect(hub.sync("flow_1")?.sync.settled).toBe("2.00");
    hub.ingest(JSON.parse(sync("2026-11-06T14:00:00.000000000Z", "9.99")));
    expect(hub.sync("flow_1")?.sync.settled).toBe("2.00");
    expect(events).toEqual(["flow.paused"]);
    off();
    hub.close();
  });
});
