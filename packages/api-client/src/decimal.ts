// SPDX-License-Identifier: Apache-2.0
/**
 * Exact conversions between decimal amount strings and integer minor units. No float ever holds
 * money here: a string is split at the point and the digits become a `bigint`.
 */

const EXPONENTS: Record<string, number> = {
  USD: 2,
  EUR: 2,
  GBP: 2,
  CAD: 2,
  AUD: 2,
  CHF: 2,
  JPY: 0,
  KRW: 0,
  KWD: 3,
  BHD: 3,
  JOD: 3,
  OMR: 3,
  TND: 3,
};

/** Digits after the point in a currency's minor unit (USD 2, JPY 0, KWD 3). */
export function currencyExponent(currency: string): number {
  const code = currency.toUpperCase();
  const known = EXPONENTS[code];
  if (known !== undefined) return known;
  try {
    return (
      new Intl.NumberFormat("en", { style: "currency", currency: code }).resolvedOptions()
        .maximumFractionDigits ?? 2
    );
  } catch {
    return 2;
  }
}

const DECIMAL = /^(-)?(\d+)(?:\.(\d+))?$/;

/**
 * `"29.06"` in USD → `2906n`. Extra fraction digits beyond the currency's exponent are refused
 * unless `truncate` is set (then they are dropped toward zero — the ticker's "round down").
 */
export function decimalToMinor(amount: string, currency: string, truncate = false): bigint {
  const m = DECIMAL.exec(amount.trim());
  if (!m) throw new RangeError(`not a decimal amount: ${amount}`);
  const [, sign, whole = "0", frac = ""] = m;
  const exp = currencyExponent(currency);
  if (frac.length > exp && !truncate && /[^0]/.test(frac.slice(exp))) {
    throw new RangeError(`${amount} has more precision than ${currency} minor units`);
  }
  const digits = whole + frac.slice(0, exp).padEnd(exp, "0");
  const value = BigInt(digits);
  return sign ? -value : value;
}

/** `2906n` in USD → `"29.06"`. */
export function minorToDecimal(minor: bigint, currency: string): string {
  const exp = currencyExponent(currency);
  const negative = minor < 0n;
  const digits = (negative ? -minor : minor).toString().padStart(exp + 1, "0");
  const whole = digits.slice(0, digits.length - exp);
  const frac = exp > 0 ? `.${digits.slice(digits.length - exp)}` : "";
  return `${negative ? "-" : ""}${whole}${frac}`;
}

/** A `Money`'s minor units as a `bigint`, from `minor` when present, else from `amount`. */
export function moneyMinor(money: {
  amount: string;
  currency: string;
  minor?: number | string;
}): bigint {
  if (typeof money.minor === "string" && /^-?\d+$/.test(money.minor)) return BigInt(money.minor);
  if (typeof money.minor === "number" && Number.isSafeInteger(money.minor)) {
    return BigInt(money.minor);
  }
  return decimalToMinor(money.amount, money.currency, true);
}
