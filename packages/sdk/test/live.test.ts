// SPDX-License-Identifier: Apache-2.0
import { describe, expect, it } from "vitest";
import EverPay, { SseParser, type Sync } from "../src/index.ts";

const sync: Sync = {
  flow: "flow_1",
  settled: "29.06",
  residue_nano: "666666666",
  rate: { num: "10", den: "3" },
  currency: "USD",
  state: "accruing",
  settled_through: "2026-10-31T14:00:00.000000000Z",
  stops_at: "2026-10-31T15:48:09.000000000Z",
  server_now: "2026-10-31T14:00:00.000000000Z",
};

describe("SseParser", () => {
  it("parses frames split across chunks, comments, ids and CRLF", () => {
    const p = new SseParser();
    expect(p.push('event: ready\ndata: {"topics":["account"]}\n')).toEqual([]);
    const a = p.push('\n:keep-alive\n\nevent: sync\nid: 7\r\ndata: {"a":1}\r\n\r');
    expect(a).toEqual([
      { event: "ready", data: '{"topics":["account"]}', id: undefined, retry: undefined },
    ]);
    const b = p.push("\nevent: event\nid: 8\ndata: line1\ndata: line2\n\n");
    expect(b.map((f) => [f.event, f.id, f.data])).toEqual([
      ["sync", "7", '{"a":1}'],
      ["event", "8", "line1\nline2"],
    ]);
    expect(p.lastEventId).toBe("8");
  });
});

describe("pay.live.subscribe", () => {
  it("dispatches ready, sync, event and resync and ticks from the last sync", async () => {
    const frames = [
      `event: ready\ndata: ${JSON.stringify({ topics: ["flow:flow_1"] })}\n\n`,
      `event: sync\ndata: ${JSON.stringify(sync)}\n\n`,
      `event: event\nid: 3\ndata: ${JSON.stringify({ type: "flow.paused", id: "evt_1" })}\n\n`,
      "event: resync\ndata: {}\n\n",
    ];
    let seenUrl = "";
    let seenAccept = "";
    const f = (async (url: string, init?: RequestInit) => {
      seenUrl = String(url);
      seenAccept = new Headers(init?.headers).get("accept") ?? "";
      const enc = new TextEncoder();
      const stream = new ReadableStream<Uint8Array>({
        start(c) {
          for (const fr of frames) c.enqueue(enc.encode(fr));
          c.close();
        },
      });
      return new Response(stream, {
        status: 200,
        headers: { "content-type": "text/event-stream" },
      });
    }) as unknown as typeof fetch;
    const pay = new EverPay("pk_test_x", { baseUrl: "http://api.test", fetch: f });
    const got: string[] = [];
    const sub = pay.live.subscribe(
      ["flow:flow_1"],
      {
        onReady: (r) => got.push(`ready:${r.topics.join(",")}`),
        onSync: (s) => got.push(`sync:${s.flow}`),
        onEvent: (e) => got.push(`event:${String(e.type)}`),
        onResync: () => got.push("resync"),
      },
      { reconnect: false },
    );
    await sub.done;
    expect(seenUrl).toBe("http://api.test/v1/live?topics=flow%3Aflow_1");
    expect(seenAccept).toBe("text/event-stream");
    expect(got).toEqual(["ready:flow:flow_1", "sync:flow_1", "event:flow.paused", "resync"]);
    expect(sub.syncs.get("flow_1")?.settled).toBe("29.06");
    // far in the future: clamped at stops_at, whatever the local skew
    expect(sub.earnedNano("flow_1", "2030-01-01T00:00:00Z")).toBe(24_536_666_666_666n);
  });

  it("stops on 401 and reports the error", async () => {
    const f = (async () =>
      new Response(
        JSON.stringify({
          type: "x",
          title: "unauthenticated",
          status: 401,
          detail: "bad key",
          slug: "unauthenticated",
        }),
        { status: 401 },
      )) as unknown as typeof fetch;
    const pay = new EverPay("sk_test_bad", { baseUrl: "http://api.test", fetch: f });
    const errors: unknown[] = [];
    const sub = pay.live.subscribe(["account"], { onError: (e) => errors.push(e) });
    await sub.done;
    expect((errors[0] as { slug: string }).slug).toBe("unauthenticated");
  });
});
