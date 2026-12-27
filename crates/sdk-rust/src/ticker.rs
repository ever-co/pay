// SPDX-License-Identifier: Apache-2.0
//! The ticker (doc 04 §9) for Rust consumers — Ever Now's meter ticks from the same sync:
//! `earned = settled × 10⁹ + residue + floor(num × max(0, min(t, stops_at) − settled_through) / den)`
//! in nanominor; display rounds down; `t` is clamped at `stops_at`. Integer-only.

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::{Error, Result};
use crate::types::Sync;

/// Nanominor per minor unit.
pub const NANO_PER_MINOR: i128 = 1_000_000_000;

/// Decimal places of a currency's minor unit (ISO 4217; 2 unless listed).
#[must_use]
pub fn currency_exponent(currency: &str) -> u32 {
    match currency.to_ascii_uppercase().as_str() {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX"
        | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// `"29.06"` in USD → `2906`.
pub fn decimal_to_minor(amount: &str, currency: &str) -> Result<i128> {
    let exp = usize::try_from(currency_exponent(currency)).unwrap_or(2);
    let (neg, body) = amount
        .trim()
        .strip_prefix('-')
        .map_or((false, amount.trim()), |b| (true, b));
    let (whole, frac) = body.split_once('.').unwrap_or((body, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > exp
    {
        return Err(Error::Decode(format!("not a {currency} amount: {amount}")));
    }
    let digits = format!("{whole}{frac:0<exp$}");
    let v: i128 = digits
        .parse()
        .map_err(|_| Error::Decode(format!("amount out of range: {amount}")))?;
    Ok(if neg { -v } else { v })
}

/// An RFC 3339 instant → nanoseconds since the Unix epoch.
pub fn instant_ns(s: &str) -> Result<i128> {
    let t = OffsetDateTime::parse(s, &Rfc3339)
        .map_err(|e| Error::Decode(format!("not an RFC 3339 instant `{s}`: {e}")))?;
    Ok(t.unix_timestamp_nanos())
}

fn parse_i128(s: &str, what: &str) -> Result<i128> {
    s.trim()
        .parse()
        .map_err(|_| Error::Decode(format!("{what} is not an integer: {s}")))
}

/// Exact earnings in nanominor at `now_ns` (plus the client's measured `skew_ns`).
pub fn earned_nano(sync: &Sync, now_ns: i128, skew_ns: i128) -> Result<i128> {
    let base = decimal_to_minor(&sync.settled, &sync.currency)?
        .checked_mul(NANO_PER_MINOR)
        .and_then(|b| b.checked_add(parse_i128(&sync.residue_nano, "residue_nano").ok()?))
        .ok_or_else(|| Error::Decode("settled amount overflows".into()))?;
    if sync.state != "accruing" {
        return Ok(base);
    }
    let mut t = now_ns
        .checked_add(skew_ns)
        .ok_or_else(|| Error::Decode("instant overflows".into()))?;
    if let Some(stop) = &sync.stops_at {
        t = t.min(instant_ns(stop)?);
    }
    let dt = (t - instant_ns(&sync.settled_through)?).max(0);
    let num = parse_i128(&sync.rate.num, "rate.num")?;
    let den = parse_i128(&sync.rate.den, "rate.den")?;
    if den <= 0 {
        return Err(Error::Decode("rate denominator must be positive".into()));
    }
    let more = num
        .checked_mul(dt)
        .ok_or_else(|| Error::Decode("accrual overflows".into()))?
        .div_euclid(den);
    Ok(base + more)
}

/// Earnings in minor units, rounded down.
pub fn earned_minor(sync: &Sync, now_ns: i128, skew_ns: i128) -> Result<i128> {
    Ok(earned_nano(sync, now_ns, skew_ns)?.div_euclid(NANO_PER_MINOR))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Vector {
        client_now: String,
        skew_ns: String,
        sync: Sync,
        expected_earned_nano: String,
        expected_display_minor: String,
    }

    #[test]
    fn matches_every_shared_vector() -> Result<()> {
        let raw = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/vectors/ticker.json"
        ))
        .map_err(|e| Error::Decode(e.to_string()))?;
        let vectors: Vec<Vector> =
            serde_json::from_str(&raw).map_err(|e| Error::Decode(e.to_string()))?;
        assert_eq!(vectors.len(), 1000);
        for (i, v) in vectors.iter().enumerate() {
            let now = instant_ns(&v.client_now)?;
            let skew = parse_i128(&v.skew_ns, "skew")?;
            assert_eq!(
                earned_nano(&v.sync, now, skew)?.to_string(),
                v.expected_earned_nano,
                "vector {i}"
            );
            assert_eq!(
                earned_minor(&v.sync, now, skew)?.to_string(),
                v.expected_display_minor,
                "vector {i}"
            );
        }
        Ok(())
    }

    #[test]
    fn decimals_are_exact() -> Result<()> {
        assert_eq!(decimal_to_minor("29.06", "USD")?, 2906);
        assert_eq!(decimal_to_minor("29", "USD")?, 2900);
        assert_eq!(decimal_to_minor("1500", "JPY")?, 1500);
        assert!(decimal_to_minor("1.234", "USD").is_err());
        assert!(decimal_to_minor("1e3", "USD").is_err());
        Ok(())
    }
}
