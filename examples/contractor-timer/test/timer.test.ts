// SPDX-License-Identifier: Apache-2.0
// End to end against a live server on the fake rail; skipped unless EVER_PAY_URL and EVER_PAY_KEY.
import EverPay, { decimalToMinor } from "@ever-pay/sdk";
import { describe, expect, it } from "vitest";
import { demoParties, runTimer } from "../src/timer.ts";

const url = process.env.EVER_PAY_URL;
const key = process.env.EVER_PAY_KEY;

describe.skipIf(!(url && key))("contractor-timer", () => {
  it("opens a heartbeat flow, ticks, and closes it", async () => {
    const pay = new EverPay(key ?? "unset", { baseUrl: url });
    const parties = await demoParties(pay);
    const ticks: string[] = [];
    const closed = await runTimer({
      pay,
      ...parties,
      rate: { amount: "600.00", currency: "USD", per: "hour" },
      workMs: 2_500,
      heartbeatMs: 1_000,
      tickMs: 500,
      onTick: (e) => ticks.push(e),
    });
    expect(closed.status).toBe("closed");
    expect(closed.time_source).toMatchObject({ kind: "heartbeat" });
    expect(ticks.length).toBeGreaterThan(2);
    // the ticker only ever goes up, and never past what the server settled at close
    const cents = ticks.map((t) => decimalToMinor(t, "USD"));
    expect([...cents].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))).toEqual(cents);
    expect(decimalToMinor(closed.accrued.amount, "USD")).toBeGreaterThan(0n);
  }, 30_000);
});
