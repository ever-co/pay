// SPDX-License-Identifier: Apache-2.0
/**
 * Money, rates, fees and instants in the viewer's locale (`Intl`), from exact strings — a float
 * never holds money. Fees are always **money per second and per hour**; nothing here can print a
 * percentage for a fee (doc 08 §1, doc 10 §3.1), and `format.test.ts` holds that line.
 *
 * Framework-free and small, so the widgets import it too (`@ever-pay/kit/format`).
 */

import { currencyExponent, instantToMs, minorToDecimal } from "@ever-pay/api-client";

let viewerLocale: string | undefined;

/** Overrides the viewer's locale (tests; a `lang` attribute on a widget). */
export function setLocale(locale: string | undefined): void {
  viewerLocale = locale;
  cache.clear();
}

const cache = new Map<string, Intl.NumberFormat>();

type NumberOptions = Intl.NumberFormatOptions & { roundingMode?: "trunc" | "floor" };

function currencyFormat(currency: string, minDigits: number, maxDigits: number): Intl.NumberFormat {
  const key = `${viewerLocale ?? ""}|${currency}|${minDigits}|${maxDigits}`;
  let f = cache.get(key);
  if (!f) {
    const options: NumberOptions = {
      style: "currency",
      currency,
      minimumFractionDigits: minDigits,
      maximumFractionDigits: maxDigits,
      // Never round a shown amount up (the ticker and fee strings are already floored).
      roundingMode: "trunc",
    };
    f = new Intl.NumberFormat(viewerLocale, options);
    cache.set(key, f);
  }
  return f;
}

/** Intl formats a decimal string exactly (ES2023); older engines coerce it to a number. */
function formatString(f: Intl.NumberFormat, amount: string): string {
  return (f.format as (value: string | number) => string)(amount);
}

/** `"29.06"` USD → `$29.06`; extra fraction digits are kept (`"0.000166"` → `$0.000166`). */
export function formatDecimal(amount: string, currency: string): string {
  const exp = currencyExponent(currency);
  const decimals = amount.includes(".") ? (amount.split(".")[1]?.length ?? 0) : 0;
  return formatString(currencyFormat(currency, exp, Math.max(exp, decimals)), amount);
}

/** Minor units → `$29.06`. */
export function formatMinor(minor: bigint, currency: string): string {
  return formatDecimal(minorToDecimal(minor, currency), currency);
}

/** A `Money` or `{amount, currency}`. */
export function formatMoney(
  money: { amount: string; currency: string } | null | undefined,
): string {
  return money ? formatDecimal(money.amount, money.currency) : "—";
}

const PER: Record<string, string> = {
  second: "per second",
  minute: "per minute",
  hour: "per hour",
  day: "per day",
  week: "per week",
  month: "per month",
};

/** `$120.00 per hour`. */
export function formatRate(rate: { amount: string; currency: string; per: string } | null): string {
  if (!rate) return "—";
  return `${formatDecimal(rate.amount, rate.currency)} ${PER[rate.per] ?? `per ${rate.per}`}`;
}

export interface FeeLike {
  per_second: string;
  per_hour: string;
  currency: string;
}

/** `{perSecond: "$0.000166 per second", perHour: "$0.60 per hour"}`. */
export function formatFeeParts(fee: FeeLike): { perSecond: string; perHour: string } {
  return {
    perSecond: `${formatDecimal(fee.per_second, fee.currency)} per second`,
    perHour: `${formatDecimal(fee.per_hour, fee.currency)} per hour`,
  };
}

/** `$0.000166 per second · $0.60 per hour` — never a percentage. */
export function formatFee(fee: FeeLike | null | undefined): string {
  if (!fee) return "None";
  const parts = formatFeeParts(fee);
  return `${parts.perSecond} · ${parts.perHour}`;
}

const PAYERS: Record<string, string> = {
  payee: "paid by the payee",
  payer: "paid by the payer",
  platform: "paid by the platform",
};

/** `$3.78 per card block capture, paid by the payee`. */
export function formatRailCost(cost: {
  event: string;
  amount: string;
  currency: string;
  paid_by: string;
}): string {
  const event = cost.event.replace(/_/g, " ");
  return `${formatDecimal(cost.amount, cost.currency)} per ${event}, ${PAYERS[cost.paid_by] ?? `paid by the ${cost.paid_by}`}`;
}

/** True when a string shows a percentage: a test helper for the fee rule. */
export function containsPercent(text: string): boolean {
  return /%|\bper ?cent\b|\bpercent(age)?\b/i.test(text);
}

// ── Instants ──────────────────────────────────────────────────────────────────

function toMs(value: string | number | Date): number {
  if (typeof value === "number") return value;
  if (value instanceof Date) return value.getTime();
  return instantToMs(value);
}

function sameDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/** `14:32` (with seconds when asked). */
export function formatTime(value: string | number | Date, seconds = false): string {
  return new Intl.DateTimeFormat(viewerLocale, {
    hour: "2-digit",
    minute: "2-digit",
    ...(seconds ? { second: "2-digit" } : {}),
  }).format(toMs(value));
}

/** `14:32` today, `3 Nov, 14:32` this year, `3 Nov 2025, 14:32` otherwise. */
export function formatInstant(
  value: string | number | Date | null | undefined,
  now: number = Date.now(),
): string {
  if (value === null || value === undefined || value === "") return "—";
  const ms = toMs(value);
  const d = new Date(ms);
  const today = new Date(now);
  if (sameDay(d, today)) return formatTime(ms);
  return new Intl.DateTimeFormat(viewerLocale, {
    day: "numeric",
    month: "short",
    ...(d.getFullYear() === today.getFullYear() ? {} : { year: "numeric" }),
    hour: "2-digit",
    minute: "2-digit",
  }).format(ms);
}

/** `3 Nov 2026`. */
export function formatDate(value: string | number | Date | null | undefined): string {
  if (value === null || value === undefined || value === "") return "—";
  return new Intl.DateTimeFormat(viewerLocale, {
    day: "numeric",
    month: "short",
    year: "numeric",
  }).format(toMs(value));
}

/** `as of 14:32` — the label on every figure while the stream is down. */
export function formatAsOf(value: string | number | Date, now: number = Date.now()): string {
  return `as of ${formatInstant(value, now)}`;
}

/** Seconds → `1 h 48 m`, `14 m 32 s`, `45 s`. */
export function formatDurationSeconds(totalSeconds: number): string {
  const s = Math.max(0, Math.floor(totalSeconds));
  const d = Math.floor(s / 86_400);
  const h = Math.floor((s % 86_400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  if (d > 0) return h > 0 ? `${d} d ${h} h` : `${d} d`;
  if (h > 0) return m > 0 ? `${h} h ${m} m` : `${h} h`;
  if (m > 0) return sec > 0 ? `${m} m ${sec} s` : `${m} m`;
  return `${sec} s`;
}

/** ISO 8601 duration (`PT60S`, `PT1H30M`, `P1D`) → words. */
export function formatIsoDuration(iso: string): string {
  const m = /^P(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d+)?)S)?)?$/.exec(iso);
  if (!m) return iso;
  const [, d = "0", h = "0", min = "0", s = "0"] = m;
  return formatDurationSeconds(
    Number(d) * 86_400 + Number(h) * 3600 + Number(min) * 60 + Number(s),
  );
}

/** The milliseconds between two instants, for durations on screen (display only). */
export function spanMs(from: string, through: string | null, now: number = Date.now()): number {
  return (through ? instantToMs(through) : now) - instantToMs(from);
}
