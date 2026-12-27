// SPDX-License-Identifier: Apache-2.0
import { describe, expect, it } from "vitest";
import { createClient } from "../src/index";
import { createMockBackend, rateExactOf } from "../src/mock";

const START = Date.UTC(2026, 10, 6, 15, 0, 0);

function setup() {
  let now = START;
  const backend = createMockBackend({ clock: () => now, signedIn: true });
  const client = createClient({ fetch: backend.fetch });
  return { client, backend, advance: (ms: number) => (now += ms) };
}

describe("dev mock", () => {
  it("reduces rates exactly ($120/h is 10/3 nanominor per nanosecond)", () => {
    expect(rateExactOf({ amount: "120.00", currency: "USD", per: "hour" })).toEqual({
      num: 10n,
      den: 3n,
    });
    expect(rateExactOf({ amount: "45.00", currency: "USD", per: "hour" })).toEqual({
      num: 5n,
      den: 4n,
    });
  });

  it("seeds a $120/h flow that is ticking, with syncs the ticker can use", async () => {
    const { client } = setup();
    const flows = await client.flows.list();
    const ticking = flows.data.find((f) => f.rate.amount === "120.00" && f.status === "active");
    expect(ticking).toBeDefined();
    expect(ticking?.sync.state).toBe("accruing");
    expect(ticking?.sync.rate).toEqual({ num: "10", den: "3" });
    expect(ticking?.fees.ever.per_hour).toBe("0.60");
    expect(JSON.stringify(ticking?.fees)).not.toContain("%");
    // Two hours captured, the third block running: settled is past $240.
    expect(Number(ticking?.sync.settled)).toBeGreaterThanOrEqual(240);
    expect(ticking?.sync.stops_at).not.toBeNull();
  });

  it("pauses and resumes with segments, events and an idempotent replay", async () => {
    const { client, advance } = setup();
    const flow = (await client.flows.list({ status: "active" })).data[0];
    if (!flow) throw new Error("no active flow");
    advance(60_000);
    const paused = await client.flows.pause(flow.id, { reason: "lunch" }, { idempotencyKey: "k1" });
    expect(paused.status).toBe("paused");
    expect(paused.sync.state).toBe("paused");
    const again = await client.flows.pause(flow.id, { reason: "lunch" }, { idempotencyKey: "k1" });
    expect(again.id).toBe(paused.id);
    const resumed = await client.flows.resume(flow.id);
    expect(resumed.status).toBe("active");
    const segments = await client.flows.segments(flow.id);
    expect(segments.data.some((s) => s.state === "paused")).toBe(true);
    const events = await client.events.list({ related_object: flow.id });
    expect(events.data.map((e) => e.type)).toEqual(
      expect.arrayContaining(["flow.paused", "flow.resumed"]),
    );
  });

  it("refuses with problems the client parses", async () => {
    const { client } = setup();
    const payees = await client.payees.list();
    const bo = payees.data.find((p) => p.connect.status === "needs_connect");
    const payer = (await client.payers.list()).data[0];
    const error = await client.flows
      .open({
        payer: payer?.id ?? "",
        payee: bo?.id ?? "",
        rate: { amount: "50.00", currency: "USD", per: "hour" },
      })
      .catch((e: unknown) => e as { slug: string; status: number });
    expect(error).toMatchObject({ status: 409, slug: "payee_not_connected" });
  });

  it("streams syncs over SSE and closes on abort", async () => {
    const { client, backend } = setup();
    const flow = (await client.flows.list({ status: "active" })).data[0];
    const abort = new AbortController();
    const response = await backend.fetch(`/v1/live?topics=flow:${flow?.id}`, {
      signal: abort.signal,
    });
    expect(response.headers.get("content-type")).toBe("text/event-stream");
    const reader = response.body?.getReader();
    let text = "";
    while (!text.includes("event: sync")) {
      const chunk = await reader?.read();
      if (!chunk || chunk.done) break;
      text += new TextDecoder().decode(chunk.value);
    }
    expect(text).toContain("retry: 3000");
    expect(text).toContain(`"flow":"${flow?.id}"`);
    abort.abort();
  });

  it("offers the dev login only by default, and the sign-in providers it is given in order", async () => {
    const { client } = setup();
    const meta = await client.meta.retrieve();
    expect(meta.sign_in).toBe("dev");
    expect(meta.sign_in_providers).toEqual([]);
    const providers = [
      { id: "ever_id", label: "Ever ID", login_url: "/auth/login/ever-id" },
      { id: "rauthy", label: "Rauthy", login_url: "/auth/login/rauthy" },
    ] as const;
    const backend = createMockBackend({ signInProviders: [...providers] });
    const both = await createClient({ fetch: backend.fetch }).meta.retrieve();
    expect(both.sign_in).toBe("ever_id");
    expect(both.sign_in_providers?.map((p) => p.id)).toEqual(["ever_id", "rauthy"]);
  });

  it("connects a payee through a hosted session", async () => {
    const { client } = setup();
    const bo = (await client.payees.list()).data.find((p) => p.connect.status === "needs_connect");
    const session = await client.payees.connectSession(bo?.id ?? "");
    expect(session.url).toBe(`/p/connect/${session.id}`);
    const before = await client.sessions.retrieve(session.id);
    expect(before.kind).toBe("connect");
    const after = await client.sessions.complete(session.id, {});
    expect(after.status).toBe("complete");
    expect((await client.payees.retrieve(bo?.id ?? "")).connect.status).toBe("connected");
  });
});
