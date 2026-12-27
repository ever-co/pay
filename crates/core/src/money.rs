// SPDX-License-Identifier: Apache-2.0
//! `Money` — signed minor units with checked arithmetic and no float constructor (doc 04 §2.2).
//! On the wire money is a decimal **string** in major units (`"29.06"`), exact (doc 08 §1).

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::currency::Currency;
use crate::error::{EverPayError, Result};

/// One minor unit (a cent) is 10⁹ nanominor (doc 04 §2.3).
pub const NANO_PER_MINOR: i128 = 1_000_000_000;

/// An amount of one currency in minor units. Not `Ord` across currencies; adding two currencies
/// is an error, as is any overflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Money {
    /// Signed minor units (cents for USD).
    pub minor: i64,
    /// The currency.
    pub currency: Currency,
}

impl Money {
    /// Money from minor units — the only constructor besides [`Money::parse`].
    #[must_use]
    pub const fn from_minor(minor: i64, currency: Currency) -> Self {
        Self { minor, currency }
    }

    /// Zero of a currency.
    #[must_use]
    pub const fn zero(currency: Currency) -> Self {
        Self { minor: 0, currency }
    }

    /// Checked addition; mixing currencies or overflowing is an error.
    pub fn checked_add(self, other: Self) -> Result<Self> {
        if self.currency != other.currency {
            return Err(EverPayError::Arithmetic("currency mismatch"));
        }
        self.minor
            .checked_add(other.minor)
            .map(|minor| Self {
                minor,
                currency: self.currency,
            })
            .ok_or(EverPayError::Arithmetic("money overflow"))
    }

    /// Checked subtraction; mixing currencies or overflowing is an error.
    pub fn checked_sub(self, other: Self) -> Result<Self> {
        if self.currency != other.currency {
            return Err(EverPayError::Arithmetic("currency mismatch"));
        }
        self.minor
            .checked_sub(other.minor)
            .map(|minor| Self {
                minor,
                currency: self.currency,
            })
            .ok_or(EverPayError::Arithmetic("money overflow"))
    }

    /// Parse a decimal string in major units (`"29.06"`). More fractional digits than the
    /// currency's exponent are refused, never rounded.
    pub fn parse(amount: &str, currency: Currency) -> Result<Self> {
        let minor = parse_decimal_scaled(amount, currency.exponent(), currency.exponent())
            .map_err(|d| EverPayError::invalid("amount", d))?;
        let minor = i64::try_from(minor)
            .map_err(|_| EverPayError::invalid("amount", "amount too large"))?;
        Ok(Self { minor, currency })
    }

    /// The decimal string in major units, exact (`"29.06"`, `"-0.15"`, `"1200"` for JPY).
    #[must_use]
    pub fn to_decimal_string(self) -> String {
        format_scaled(i128::from(self.minor), self.currency.exponent())
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.to_decimal_string(), self.currency)
    }
}

/// Parse a non-negative-or-negative decimal string into an integer scaled by `10^scale`, refusing
/// more than `max_frac` fractional digits. Used for money (`scale = exponent`) and for rate
/// amounts (`scale = exponent + 9`, `max_frac = exponent + 7`).
pub fn parse_decimal_scaled(
    s: &str,
    max_frac: u32,
    scale: u32,
) -> std::result::Result<i128, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty amount".into());
    }
    let (neg, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (int_part, frac_part) = match body.split_once('.') {
        Some((i, f)) => (i, f),
        None => (body, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(format!("`{s}` is not a decimal amount"));
    }
    if !int_part.chars().all(|c| c.is_ascii_digit())
        || !frac_part.chars().all(|c| c.is_ascii_digit())
    {
        return Err(format!("`{s}` is not a decimal amount"));
    }
    let frac_len = u32::try_from(frac_part.len()).map_err(|_| "too many digits".to_string())?;
    if frac_len > max_frac {
        return Err(format!("`{s}` has more than {max_frac} decimal places"));
    }
    if int_part.len() > 24 {
        return Err("amount too large".into());
    }
    let int_val: i128 = if int_part.is_empty() {
        0
    } else {
        int_part
            .parse()
            .map_err(|_| "amount too large".to_string())?
    };
    let frac_val: i128 = if frac_part.is_empty() {
        0
    } else {
        frac_part.parse().map_err(|_| "bad fraction".to_string())?
    };
    let scale_pow = 10_i128.checked_pow(scale).ok_or("scale too large")?;
    let frac_scale = 10_i128
        .checked_pow(scale - frac_len)
        .ok_or("scale too large")?;
    let v = int_val
        .checked_mul(scale_pow)
        .and_then(|x| x.checked_add(frac_val.checked_mul(frac_scale)?))
        .ok_or("amount too large")?;
    Ok(if neg { -v } else { v })
}

/// Format an integer scaled by `10^scale` as a decimal string with exactly `scale` places.
#[must_use]
pub fn format_scaled(v: i128, scale: u32) -> String {
    let neg = v < 0;
    let abs = v.unsigned_abs();
    if scale == 0 {
        return if neg {
            format!("-{abs}")
        } else {
            abs.to_string()
        };
    }
    let p = 10_u128.pow(scale);
    let int = abs / p;
    let frac = abs % p;
    let s = format!("{int}.{frac:0width$}", width = scale as usize);
    if neg { format!("-{s}") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_print_round_trip() -> Result<()> {
        let m = Money::parse("29.06", Currency::Usd)?;
        assert_eq!(m.minor, 2906);
        assert_eq!(m.to_decimal_string(), "29.06");
        assert_eq!(
            Money::parse("1200", Currency::Jpy)?.to_decimal_string(),
            "1200"
        );
        assert_eq!(Money::parse("1.234", Currency::Kwd)?.minor, 1234);
        assert_eq!(
            Money::from_minor(-15, Currency::Usd).to_decimal_string(),
            "-0.15"
        );
        Ok(())
    }

    #[test]
    fn refuses_extra_digits_and_mixed_currencies() {
        assert!(Money::parse("29.061", Currency::Usd).is_err());
        assert!(Money::parse("1.5", Currency::Jpy).is_err());
        let a = Money::from_minor(1, Currency::Usd);
        let b = Money::from_minor(1, Currency::Eur);
        assert!(a.checked_add(b).is_err());
        assert!(
            Money::from_minor(i64::MAX, Currency::Usd)
                .checked_add(a)
                .is_err()
        );
    }
}
