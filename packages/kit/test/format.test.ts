// SPDX-License-Identifier: Apache-2.0
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import {
  containsPercent,
  flowStateLine,
  formatDecimal,
  formatDurationSeconds,
  formatFee,
  formatFeeParts,
  formatIsoDuration,
  formatMinor,
  formatMoney,
  formatRailCost,
  formatRate,
  methodLabel,
  PAYEE_PROMISE,
  payeeModeSentence,
  payerCadenceSentence,
  setLocale,
} from "../src/index";

beforeAll(() => setLocale("en-US"));
afterAll(() => setLocale(undefined));

describe("money", () => {
  it("formats exact decimals and minor units", () => {
    expect(formatDecimal("29.06", "USD")).toBe("$29.06");
    expect(formatMinor(24536n, "USD")).toBe("$245.36");
    expect(formatMinor(123456789n, "USD")).toBe("$1,234,567.89");
    expect(formatMoney({ amount: "1200", currency: "JPY" })).toBe("¥1,200");
    expect(formatMoney(null)).toBe("—");
    // Never rounds up: a long per-second string keeps every digit it has.
    expect(formatDecimal("0.000166", "USD")).toBe("$0.000166");
    expect(formatDecimal("0.999999", "USD")).toBe("$0.999999");
  });

  it("formats rates in words", () => {
    expect(formatRate({ amount: "120.00", currency: "USD", per: "hour" })).toBe("$120.00 per hour");
    expect(formatRate({ amount: "0.05", currency: "USD", per: "second" })).toBe("$0.05 per second");
  });
});

describe("fees are never a percentage", () => {
  const fees = [
    { per_second: "0.000166", per_hour: "0.60", currency: "USD" },
    { per_second: "0.003333", per_hour: "12.00", currency: "USD" },
    { per_second: "0.000001", per_hour: "0.00", currency: "EUR" },
    { per_second: "5", per_hour: "18000", currency: "JPY" },
  ];

  it("shows money per second and per hour", () => {
    expect(formatFee(fees[0])).toBe("$0.000166 per second · $0.60 per hour");
    expect(formatFeeParts({ per_second: "0.003333", per_hour: "12.00", currency: "USD" })).toEqual({
      perSecond: "$0.003333 per second",
      perHour: "$12.00 per hour",
    });
  });

  it("prints no % sign, in any locale", () => {
    for (const locale of ["en-US", "de-DE", "fr-FR", "ar-EG", "ja-JP", "tr-TR"]) {
      setLocale(locale);
      for (const fee of fees) {
        const text = formatFee(fee);
        expect(containsPercent(text), `${locale}: ${text}`).toBe(false);
        expect(text).not.toMatch(/[%٪﹪％]/);
      }
      const rail = formatRailCost({
        event: "card_block_capture",
        amount: "3.78",
        currency: "USD",
        paid_by: "payee",
      });
      expect(containsPercent(rail)).toBe(false);
    }
    setLocale("en-US");
  });

  it("the helper catches a percentage when one sneaks in", () => {
    expect(containsPercent("0.5%")).toBe(true);
    expect(containsPercent("half a percent")).toBe(true);
    expect(containsPercent("$0.60 per hour")).toBe(false);
  });

  it("states the rail cost and who pays it", () => {
    expect(
      formatRailCost({
        event: "card_block_capture",
        amount: "3.78",
        currency: "USD",
        paid_by: "payee",
      }),
    ).toBe("$3.78 per card block capture, paid by the payee");
  });
});

describe("durations", () => {
  it("speaks in hours, minutes and seconds", () => {
    expect(formatDurationSeconds(6489)).toBe("1 h 48 m");
    expect(formatDurationSeconds(872)).toBe("14 m 32 s");
    expect(formatDurationSeconds(45)).toBe("45 s");
    expect(formatIsoDuration("PT60S")).toBe("1 m");
    expect(formatIsoDuration("PT1H30M")).toBe("1 h 30 m");
  });
});

describe("copy", () => {
  it("says the promise exactly and never an unqualified guarantee", () => {
    expect(PAYEE_PROMISE).toBe(
      "Every second is billed to the payer and lands in your own Stripe account.",
    );
    expect(PAYEE_PROMISE.toLowerCase()).not.toContain("what you see");
  });

  it("puts the cadence and the state into words", () => {
    expect(payeeModeSentence("Acme", "card")).toBe(
      "Charged hourly to Acme's card; lands in your Stripe account.",
    );
    expect(payerCadenceSentence("us_bank_account")).toContain("returned for 60 days");
    expect(
      flowStateLine(
        { status: "paused", paused_reason: "charge_failed", closed_at: null },
        { payerName: "Acme", methodKind: "card" },
      ),
    ).toBe(
      "Paused — Acme's card was declined. Resumes when Acme updates the card and presses resume.",
    );
    expect(methodLabel({ kind: "card", brand: "visa", last4: "4242" })).toBe("Visa ending 4242");
  });
});
