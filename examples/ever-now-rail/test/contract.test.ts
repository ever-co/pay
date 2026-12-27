// SPDX-License-Identifier: Apache-2.0
// Spec 008 FR-081 — the contract Ever Now's payments-ever-pay plugin relies on, as tests. Each
// runs against a live Ever Pay in test mode (the fake rail, or Stripe TEST once the hosted pages
// are completed by a person); skipped unless EVER_PAY_URL and EVER_PAY_KEY are set.
//
// The slot of US1: a 1-hour slot at $120/h, cap $120, starts at the slot's start on a test clock.
// Ever Now's seller fee is $12.00/h (an application-fee rate) and its buyer fee $6.00/h (a
// payer-surcharge rate): rates, never percentages.

import EverPay, { decimalToMinor, minorToDecimal, PayeeNotConnectedError } from "@ever-pay/sdk";
import { beforeAll, describe, expect, it } from "vitest";
import {
  connectSeller,
  endSlot,
  openSlotFlow,
  refundSlot,
  type Slot,
  saveBuyerCard,
} from "../src/rail.ts";

const url = process.env.EVER_PAY_URL;
const key = process.env.EVER_PAY_KEY;
const usd = (amount: string) => ({ amount, currency: "USD" });
const hourly = (amount: string) => ({ amount, currency: "USD", per: "hour" as const });
const minor = (m: { amount: string }) => decimalToMinor(m.amount, "USD");

describe.skipIf(!(url && key))("Ever Now on Ever Pay (spec 008)", () => {
  const pay = new EverPay(key ?? "unset", { baseUrl: url });
  const run = Date.now().toString(36);
  let clock = "";
  let buyer = "";
  let seller = "";
  const slot = (id: string, startsAt: string, endsAt: string): Slot => ({
    id: `${run}-${id}`,
    buyer,
    seller,
    rate: hourly("120.00"),
    cap: usd("120.00"),
    startsAt,
    endsAt,
    fees: { sellerFee: hourly("12.00"), buyerFee: hourly("6.00"), to: "ever_now" },
  });

  beforeAll(async () => {
    const tc = await pay.testClocks.create({
      frozen_time: "2026-11-02T10:00:00Z",
      name: `ever-now ${run}`,
    });
    clock = tc.id;
    const s = await pay.payees.create({
      name: "Seller",
      email: `seller-${run}@example.com`,
      country: "US",
      external_id: `now-seller-${run}`,
    });
    seller = s.id;
    const b = await pay.payers.create({
      name: "Buyer",
      email: `buyer-${run}@example.com`,
      external_id: `now-buyer-${run}`,
      test_clock: clock,
    });
    buyer = b.id;
  }, 30_000);

  it("connects the seller's own account (connect session → connected)", async () => {
    const cs = await connectSeller(pay, seller, "https://now.ever.co/seller/connected");
    expect(cs.object).toBe("connect_session");
    expect(cs.url).toMatch(/^https?:\/\//);
    if (cs.rail === "fake") await pay.sessions.complete(cs.id, {});
    const p = await pay.payees.retrieve(seller);
    expect(p.connect.status).toBe("connected");
    expect(p.standing).toBe("can_receive");
  });

  it("saves the buyer's card once (setup session → an active method with the mandate text)", async () => {
    const ss = await saveBuyerCard(pay, buyer);
    expect(ss.object).toBe("setup_session");
    if (ss.rail === "fake") {
      await pay.sessions.complete(ss.id, {
        card: { number: "4242424242424242", exp_month: 12, exp_year: 2030, cvc: "123" },
      });
    }
    const pms = await pay.payers.paymentMethods(buyer);
    expect(pms.data.some((m) => m.status === "active" && m.kind === "card")).toBe(true);
  });

  it("quotes the slot's fees as rates per second and per hour — no percentage anywhere", async () => {
    const q = await pay.flows.quote({
      payer: buyer,
      payee: seller,
      rate: hourly("120.00"),
      fees: {
        application: { ...hourly("12.00"), to: "ever_now" },
        surcharge: { ...hourly("6.00"), to: "ever_now" },
      },
    });
    expect(q.fees.application?.per_hour).toBe("12.00");
    expect(q.fees.surcharge?.per_hour).toBe("6.00");
    expect(q.fees.application?.per_second).toBe("0.003333");
    expect(JSON.stringify(q)).not.toMatch(/percent|"pct|bps|%/i);
  });

  it("streams a won slot: scheduled → active at the start → captured at the end with both fee legs → refunded", async () => {
    const s = slot("won", "2026-11-02T11:00:00Z", "2026-11-02T12:00:00Z");
    const flow = await openSlotFlow(pay, s);
    expect(flow.status).toBe("scheduled");
    expect(flow.cap?.amount).toBe("120.00");
    expect(flow.ends_at).toMatch(/^2026-11-02T12:00:00/);
    expect(flow.fees.application?.per_hour).toBe("12.00");
    expect(flow.fees.surcharge?.per_hour).toBe("6.00");
    // same call again (a retried command in Ever Now) answers the same flow
    const again = await openSlotFlow(pay, s);
    expect(again.id).toBe(flow.id);

    // half the slot passes
    await pay.testClocks.advance(clock, "2026-11-02T11:30:00Z");
    const mid = await pay.flows.retrieve(flow.id);
    expect(mid.status).toBe("active");
    expect(mid.accrued.amount).toBe("60.00");

    // the seller ends the slot early: one capture for the time worked plus the buyer's surcharge
    const { flow: closed, capture } = await endSlot(pay, flow.id);
    expect(closed.status).toBe("closed");
    expect(capture).toBeTruthy();
    const accrued = minor(closed.accrued);
    const surcharge = (accrued * 6n) / 120n;
    expect(minor(capture!.amount)).toBe(accrued + surcharge);

    // the checkpoint books the seller fee as the application leg and the buyer fee as the surcharge leg
    const cps = await pay.flows.checkpoints(flow.id);
    const fees = cps.data.reduce(
      (t, c) => ({
        app: t.app + minor(c.fees.application),
        sur: t.sur + minor(c.fees.surcharge),
        gross: t.gross + minor(c.gross),
      }),
      { app: 0n, sur: 0n, gross: 0n },
    );
    expect(minorToDecimal(fees.gross, "USD")).toBe("60.00");
    expect(minorToDecimal(fees.app, "USD")).toBe("6.00");
    expect(minorToDecimal(fees.sur, "USD")).toBe("3.00");
    // the application fee on the capture carries both of Ever Now's legs (plus Ever's own fee, if any)
    expect(minor(capture!.application_fee)).toBeGreaterThanOrEqual(fees.app + fees.sur);

    // Refund* → a refund of the capture on the seller's account
    const rf = await refundSlot(pay, capture!.id);
    expect(rf.status).toBe("succeeded");
    expect(rf.amount.amount).toBe(capture!.amount.amount);
  }, 30_000);

  it("a slot cancelled before it starts closes at zero and charges nothing", async () => {
    const s = slot("cancelled", "2026-11-02T15:00:00Z", "2026-11-02T16:00:00Z");
    const flow = await openSlotFlow(pay, s);
    expect(flow.status).toBe("scheduled");
    const { flow: closed, capture } = await endSlot(pay, flow.id);
    expect(closed.status).toBe("closed");
    expect(closed.accrued.amount).toBe("0.00");
    expect(capture).toBeUndefined();
  });

  it("the seller's payouts are their own at the provider: the route answers what to do instead", async () => {
    const err = await pay.http.post(`/v1/payees/${seller}/payouts`, {}).catch((e: unknown) => e);
    expect((err as { slug?: string }).slug).toBe("payouts_are_the_payees_own");
  });

  it("a seller who disconnects cannot be sold to: the open is refused with what fixes it", async () => {
    await pay.payees.disconnect(seller);
    const err = await openSlotFlow(
      pay,
      slot("after-disconnect", "2026-11-02T18:00:00Z", "2026-11-02T19:00:00Z"),
    ).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(PayeeNotConnectedError);
    expect((err as PayeeNotConnectedError).connectSessionUrl).toContain(seller);
  });
});
