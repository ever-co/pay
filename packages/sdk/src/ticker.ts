// SPDX-License-Identifier: Apache-2.0
// The ticker (doc 04 §9, doc 09 §3): the engine's arithmetic ported to BigInt, exact.
//
//   earned = settled × 10⁹ + residue + floor(num × max(0, min(now + skew, stops_at) − settled_through) / den)
//
// in nanominor (10⁻⁹ of a cent for USD). The display rounds DOWN to the minor unit and the time is
// clamped at `stops_at`, so a ticker whose stream is down never shows money that was not earned.
// Tested against the shared vectors the Rust engine writes (`contracts/vectors/ticker.json`).

import type { Sync } from "./types.ts";

/** Nanominor per minor unit. */
export const NANO_PER_MINOR = 1_000_000_000n;

const EXPONENTS: Record<string, number> = {
  BIF: 0,
  CLP: 0,
  DJF: 0,
  GNF: 0,
  ISK: 0,
  JPY: 0,
  KMF: 0,
  KRW: 0,
  PYG: 0,
  RWF: 0,
  UGX: 0,
  VND: 0,
  VUV: 0,
  XAF: 0,
  XOF: 0,
  XPF: 0,
  BHD: 3,
  IQD: 3,
  JOD: 3,
  KWD: 3,
  LYD: 3,
  OMR: 3,
  TND: 3,
};

/** Decimal places of a currency's minor unit (ISO 4217; 2 unless listed). */
export function currencyExponent(currency: string): number {
  return EXPONENTS[currency.toUpperCase()] ?? 2;
}

/** `"29.06"` in USD → `2906n`. Exact; refuses more decimals than the currency has. */
export function decimalToMinor(amount: string, currency: string): bigint {
  const exp = currencyExponent(currency);
  const m = /^(-)?(\d+)(?:\.(\d+))?$/.exec(amount.trim());
  if (!m) throw new RangeError(`not a decimal amount: ${amount}`);
  const frac = m[3] ?? "";
  if (frac.length > exp)
    throw new RangeError(`${amount} has more decimals than ${currency} allows`);
  const v = BigInt((m[2] ?? "0") + frac.padEnd(exp, "0"));
  return m[1] ? -v : v;
}

/** `2906n` in USD → `"29.06"`. */
export function minorToDecimal(minor: bigint, currency: string): string {
  const exp = currencyExponent(currency);
  const neg = minor < 0n;
  const s = (neg ? -minor : minor).toString().padStart(exp + 1, "0");
  const whole = exp === 0 ? s : s.slice(0, -exp);
  const frac = exp === 0 ? "" : `.${s.slice(-exp)}`;
  return `${neg ? "-" : ""}${whole}${frac}`;
}

const RFC3339 =
  /^(\d{4})-(\d{2})-(\d{2})[Tt ](\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,9}))?([Zz]|[+-]\d{2}:\d{2})$/;

/** An RFC 3339 instant → nanoseconds since the Unix epoch, exact to the nanosecond. */
export function parseInstantNs(s: string): bigint {
  const m = RFC3339.exec(s);
  if (!m) throw new RangeError(`not an RFC 3339 instant: ${s}`);
  const [, y, mo, d, h, mi, sec, frac = "", zone = "Z"] = m;
  const ms = Date.UTC(Number(y), Number(mo) - 1, Number(d), Number(h), Number(mi), Number(sec));
  let ns = BigInt(ms) * 1_000_000n + BigInt(frac.padEnd(9, "0"));
  if (zone !== "Z" && zone !== "z") {
    const sign = zone.startsWith("-") ? -1n : 1n;
    const [oh, om] = zone.slice(1).split(":");
    ns -= sign * (BigInt(Number(oh)) * 3600n + BigInt(Number(om))) * 1_000_000_000n;
  }
  return ns;
}

/** Anything that names an instant: nanoseconds, a `Date`, milliseconds or an RFC 3339 string. */
export type InstantLike = bigint | Date | number | string;

/** An instant as nanoseconds. A `number` is milliseconds (like `Date.now()`). */
export function toNs(t: InstantLike): bigint {
  if (typeof t === "bigint") return t;
  if (typeof t === "string") return parseInstantNs(t);
  if (typeof t === "number") return BigInt(Math.trunc(t)) * 1_000_000n;
  return BigInt(t.getTime()) * 1_000_000n;
}

/**
 * Exact earnings in nanominor at `now` (plus `skewNs`, the client's measured offset to the server).
 * A sync that is not accruing returns what it settled. Never exceeds what accrues by `stops_at`.
 */
export function earnedNano(sync: Sync, now: InstantLike, skewNs: bigint | number = 0n): bigint {
  const base =
    decimalToMinor(sync.settled, sync.currency) * NANO_PER_MINOR + BigInt(sync.residue_nano);
  if (sync.state !== "accruing") return base;
  let t = toNs(now) + BigInt(skewNs);
  if (sync.stops_at) {
    const stop = parseInstantNs(sync.stops_at);
    if (stop < t) t = stop;
  }
  const dt = t - parseInstantNs(sync.settled_through);
  if (dt <= 0n) return base;
  const num = BigInt(sync.rate.num);
  const den = BigInt(sync.rate.den);
  if (den <= 0n) throw new RangeError("rate denominator must be positive");
  return base + floorDiv(num * dt, den);
}

/** Earnings in minor units, rounded down (what a ticker displays). */
export function earnedMinor(sync: Sync, now: InstantLike, skewNs: bigint | number = 0n): bigint {
  return floorDiv(earnedNano(sync, now, skewNs), NANO_PER_MINOR);
}

/** Earnings as a decimal string in major units, rounded down: `"29.06"`. */
export function earnedAmount(sync: Sync, now: InstantLike, skewNs: bigint | number = 0n): string {
  return minorToDecimal(earnedMinor(sync, now, skewNs), sync.currency);
}

/** The skew to pass to `earnedNano`: the server's clock minus the client's, at receipt. */
export function measureSkewNs(sync: Sync, receivedAt: InstantLike = Date.now()): bigint {
  return parseInstantNs(sync.server_now) - toNs(receivedAt);
}

/**
 * Format earnings for display with `Intl.NumberFormat` from an exact decimal string. The number is
 * built from the rounded-down minor units, so no float rounding can show a cent that was not earned.
 */
export function formatEarned(
  sync: Sync,
  now: InstantLike,
  locale?: string,
  skewNs: bigint | number = 0n,
): string {
  const amount = earnedAmount(sync, now, skewNs);
  const exp = currencyExponent(sync.currency);
  const fmt = new Intl.NumberFormat(locale, {
    style: "currency",
    currency: sync.currency,
    minimumFractionDigits: exp,
    maximumFractionDigits: exp,
  });
  // `format` accepts a decimal string exactly (ES2023 Intl.NumberFormat v3).
  return fmt.format(amount as unknown as number);
}

function floorDiv(a: bigint, b: bigint): bigint {
  const q = a / b;
  return a % b !== 0n && a < 0n !== b < 0n ? q - 1n : q;
}
