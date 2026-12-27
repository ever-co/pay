// SPDX-License-Identifier: Apache-2.0
// The quickstart (docs: /docs/quickstart) as a test. It runs against a live server on the fake rail
// only when EVER_PAY_URL and EVER_PAY_KEY are set (a sk_test_ key, e.g. from `ever-pay-server dev-key`);
// otherwise it is skipped.
import { describe, expect, it } from "vitest";
import EverPay, { earnedAmount, PayeeNotConnectedError } from "../src/index.ts";

const url = process.env.EVER_PAY_URL;
const key = process.env.EVER_PAY_KEY;
const live = Boolean(url && key);

describe.skipIf(!live)("quickstart against a live server (fake rail)", () => {
  const pay = new EverPay(key ?? "unset", { baseUrl: url });
  const rate = { amount: "120.00", currency: "USD", per: "hour" } as const;

  it("connects a payee, saves a card, runs a flow and closes it", async () => {
    const payee = await pay.payees.create({
      name: "Alice",
      email: "alice@example.com",
      country: "US",
    });
    expect(payee.standing).toBe("needs_connect");

    const payer = await pay.payers.create({ name: "Acme", email: "ap@acme.example" });
    // a flow before the payee connects is refused with what fixes it
    const refused = await pay.flows
      .open({ payer: payer.id, payee: payee.id, rate })
      .catch((e: unknown) => e);
    expect(refused).toBeInstanceOf(PayeeNotConnectedError);

    const connect = await pay.payees.connectSession(payee.id);
    await pay.sessions.complete(connect.id, {}); // the fake rail's hosted page, completed
    const setup = await pay.payers.setupPaymentMethod(payer.id, { kind: "card" });
    await pay.sessions.complete(setup.id, {
      card: { number: "4242424242424242", exp_month: 12, exp_year: 2030, cvc: "123" },
    });

    const quote = await pay.flows.quote({ payer: payer.id, payee: payee.id, rate });
    expect(quote.fees.ever.per_hour).toMatch(/^\d+\.\d{2}$/);
    expect(JSON.stringify(quote)).not.toMatch(/percent/i);

    const flow = await pay.flows.open(
      { payer: payer.id, payee: payee.id, rate },
      { idempotencyKey: `quickstart-${Date.now()}` },
    );
    expect(flow.status).toBe("active");
    expect(flow.fees.ever.per_second).toBeTruthy();

    const paused = await pay.flows.pause(flow.id);
    expect(paused.status).toBe("paused");
    await pay.flows.setRate(flow.id, { amount: "130.00", currency: "USD", per: "hour" });
    const resumed = await pay.flows.resume(flow.id);
    expect(resumed.status).toBe("active");

    const balance = await pay.payees.balance(payee.id);
    expect(balance.object).toBe("payee_balance");
    const tick = balance.live.find((s) => s.flow === flow.id);
    expect(tick).toBeTruthy();
    expect(earnedAmount(tick!, Date.now())).toMatch(/^\d+\.\d{2}$/);

    const closed = await pay.flows.close(flow.id);
    expect(closed.status).toBe("closed");

    const seen: string[] = [];
    for await (const ev of pay.events.list({ limit: 10, related: flow.id })) {
      seen.push(ev.type);
      if (seen.length > 30) break;
    }
    expect(seen).toContain("flow.opened");
  }, 30_000);
});
