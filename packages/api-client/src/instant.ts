// SPDX-License-Identifier: Apache-2.0
/**
 * Instants as exact nanoseconds since the Unix epoch (`bigint`), parsed from and printed as
 * RFC 3339 with nanoseconds. `Date` keeps only milliseconds, so it is never the source of truth
 * for an instant the ticker or the engine compares.
 */

const RFC3339 =
  /^(\d{4})-(\d{2})-(\d{2})[Tt ](\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,9}))?(Z|z|[+-]\d{2}:?\d{2})$/;

const NS_PER_MS = 1_000_000n;
const NS_PER_S = 1_000_000_000n;

/** Parses an RFC 3339 instant to nanoseconds since the epoch. Throws on a malformed string. */
export function instantToNs(instant: string): bigint {
  const m = RFC3339.exec(instant.trim());
  if (!m) throw new RangeError(`not an RFC 3339 instant: ${instant}`);
  const [, y, mo, d, h, mi, s, frac = "", zone = "Z"] = m;
  const wholeMs = Date.UTC(Number(y), Number(mo) - 1, Number(d), Number(h), Number(mi), Number(s));
  if (Number.isNaN(wholeMs)) throw new RangeError(`not an RFC 3339 instant: ${instant}`);
  let ns = BigInt(wholeMs) * NS_PER_MS + BigInt(frac.padEnd(9, "0") || "0");
  if (zone !== "Z" && zone !== "z") {
    const sign = zone.startsWith("-") ? -1n : 1n;
    const digits = zone.slice(1).replace(":", "");
    const offsetMin = BigInt(Number(digits.slice(0, 2)) * 60 + Number(digits.slice(2, 4)));
    ns -= sign * offsetMin * 60n * NS_PER_S;
  }
  return ns;
}

/** Prints nanoseconds since the epoch as `YYYY-MM-DDTHH:MM:SS.nnnnnnnnnZ` (UTC). */
export function nsToInstant(ns: bigint): string {
  let seconds = ns / NS_PER_S;
  let frac = ns % NS_PER_S;
  if (frac < 0n) {
    frac += NS_PER_S;
    seconds -= 1n;
  }
  const iso = new Date(Number(seconds) * 1000).toISOString(); // …T14:14:32.000Z
  return `${iso.slice(0, 19)}.${frac.toString().padStart(9, "0")}Z`;
}

/** Milliseconds (a `Date.now()` value, possibly fractional) to nanoseconds. */
export function msToNs(ms: number): bigint {
  const whole = Math.floor(ms);
  const fracNs = Math.round((ms - whole) * 1_000_000);
  return BigInt(whole) * NS_PER_MS + BigInt(fracNs);
}

/** Nanoseconds to milliseconds, for handing an instant to `Date` or `Intl`. */
export function nsToMs(ns: bigint): number {
  return Number(ns / NS_PER_MS);
}

/** Milliseconds since the epoch for an instant string (display only; precision is ms). */
export function instantToMs(instant: string): number {
  return nsToMs(instantToNs(instant));
}

/** The current wall-clock time in nanoseconds. */
export function nowNs(): bigint {
  return msToNs(Date.now());
}
