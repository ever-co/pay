// SPDX-License-Identifier: Apache-2.0
//! Instants are UTC nanoseconds since the Unix epoch as `i64` (good until 2262), stored as
//! `BIGINT` (doc 04 §2.1). Durations are ISO-8601 without months or years.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::{EverPayError, Result};

/// Nanoseconds per second.
pub const NS_PER_S: i64 = 1_000_000_000;

/// A UTC instant in nanoseconds since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Instant(pub i64);

impl Instant {
    /// From nanoseconds.
    #[must_use]
    pub const fn from_ns(ns: i64) -> Self {
        Self(ns)
    }

    /// Nanoseconds since the epoch.
    #[must_use]
    pub const fn ns(self) -> i64 {
        self.0
    }

    /// Checked addition of a duration.
    pub fn plus(self, d: Duration) -> Result<Self> {
        self.0
            .checked_add(d.0)
            .map(Self)
            .ok_or(EverPayError::Arithmetic("instant overflow"))
    }

    /// From an `OffsetDateTime`.
    pub fn from_datetime(dt: OffsetDateTime) -> Result<Self> {
        i64::try_from(dt.unix_timestamp_nanos())
            .map(Self)
            .map_err(|_| EverPayError::Arithmetic("instant out of range"))
    }

    /// To an `OffsetDateTime` (UTC).
    pub fn to_datetime(self) -> Result<OffsetDateTime> {
        OffsetDateTime::from_unix_timestamp_nanos(i128::from(self.0))
            .map_err(|_| EverPayError::Arithmetic("instant out of range"))
    }

    /// RFC 3339 with nine fractional digits: `2026-10-31T14:14:32.000000000Z`.
    #[must_use]
    pub fn to_rfc3339(self) -> String {
        let secs = self.0.div_euclid(NS_PER_S);
        let nanos = self.0.rem_euclid(NS_PER_S);
        match OffsetDateTime::from_unix_timestamp(secs) {
            Ok(dt) => format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:09}Z",
                dt.year(),
                u8::from(dt.month()),
                dt.day(),
                dt.hour(),
                dt.minute(),
                dt.second(),
                nanos
            ),
            Err(_) => self.0.to_string(),
        }
    }

    /// Parse RFC 3339 (any offset; nanosecond precision kept).
    pub fn parse_rfc3339(s: &str) -> Result<Self> {
        let dt = OffsetDateTime::parse(s, &Rfc3339)
            .map_err(|e| EverPayError::invalid("instant", format!("`{s}` is not RFC 3339: {e}")))?;
        Self::from_datetime(dt)
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

impl Serialize for Instant {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_rfc3339())
    }
}

impl<'de> Deserialize<'de> for Instant {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse_rfc3339(&s).map_err(serde::de::Error::custom)
    }
}

/// A duration in nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Duration(pub i64);

impl Duration {
    /// From whole seconds.
    #[must_use]
    pub const fn seconds(s: i64) -> Self {
        Self(s * NS_PER_S)
    }

    /// Nanoseconds.
    #[must_use]
    pub const fn ns(self) -> i64 {
        self.0
    }

    /// Parse an ISO-8601 duration: `PnW`, `PnD`, `PTnHnMnS`, `PnDTnHnMnS`. Months and years are
    /// refused (a calendar quantity is never a physical one).
    pub fn parse_iso(s: &str) -> Result<Self> {
        let bad = || {
            EverPayError::invalid(
                "duration",
                format!("`{s}` is not an ISO-8601 duration without months or years"),
            )
        };
        let rest = s.strip_prefix('P').ok_or_else(bad)?;
        if rest.is_empty() {
            return Err(bad());
        }
        let (date, time_part) = match rest.split_once('T') {
            Some((d, t)) => (d, Some(t)),
            None => (rest, None),
        };
        let mut total: i64 = 0;
        let mut num = String::new();
        for c in date.chars() {
            if c.is_ascii_digit() {
                num.push(c);
                continue;
            }
            let n: i64 = num.parse().map_err(|_| bad())?;
            num.clear();
            let unit = match c {
                'W' => 7 * 86_400,
                'D' => 86_400,
                _ => return Err(bad()),
            };
            total = n
                .checked_mul(unit)
                .and_then(|v| total.checked_add(v))
                .ok_or_else(bad)?;
        }
        if !num.is_empty() {
            return Err(bad());
        }
        let mut total_ns = total.checked_mul(NS_PER_S).ok_or_else(bad)?;
        if let Some(t) = time_part {
            if t.is_empty() {
                return Err(bad());
            }
            for c in t.chars() {
                if c.is_ascii_digit() {
                    num.push(c);
                    continue;
                }
                let n: i64 = num.parse().map_err(|_| bad())?;
                num.clear();
                let unit = match c {
                    'H' => 3_600,
                    'M' => 60,
                    'S' => 1,
                    _ => return Err(bad()),
                };
                total_ns = n
                    .checked_mul(unit)
                    .and_then(|v| v.checked_mul(NS_PER_S))
                    .and_then(|v| total_ns.checked_add(v))
                    .ok_or_else(bad)?;
            }
            if !num.is_empty() {
                return Err(bad());
            }
        }
        Ok(Self(total_ns))
    }

    /// The ISO-8601 form in seconds (`PT3600S` → `PT1H`), whole seconds only.
    #[must_use]
    pub fn to_iso(self) -> String {
        let mut s = self.0 / NS_PER_S;
        let days = s / 86_400;
        s %= 86_400;
        let (h, m, sec) = (s / 3_600, (s % 3_600) / 60, s % 60);
        let mut out = String::from("P");
        if days > 0 {
            out.push_str(&format!("{days}D"));
        }
        if h > 0 || m > 0 || sec > 0 || days == 0 {
            out.push('T');
            if h > 0 {
                out.push_str(&format!("{h}H"));
            }
            if m > 0 {
                out.push_str(&format!("{m}M"));
            }
            if sec > 0 || (h == 0 && m == 0) {
                out.push_str(&format!("{sec}S"));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_durations() -> Result<()> {
        assert_eq!(Duration::parse_iso("PT60S")?.0, 60 * NS_PER_S);
        assert_eq!(Duration::parse_iso("PT1H")?.0, 3_600 * NS_PER_S);
        assert_eq!(Duration::parse_iso("P1D")?.0, 86_400 * NS_PER_S);
        assert_eq!(
            Duration::parse_iso("P1DT2H30M")?.0,
            (86_400 + 9_000) * NS_PER_S
        );
        assert_eq!(Duration::parse_iso("P1W")?.0, 7 * 86_400 * NS_PER_S);
        assert!(Duration::parse_iso("P1M").is_err());
        assert!(Duration::parse_iso("P1Y").is_err());
        assert_eq!(Duration::seconds(3_600).to_iso(), "PT1H");
        assert_eq!(Duration::seconds(86_400).to_iso(), "P1D");
        Ok(())
    }

    #[test]
    fn rfc3339_round_trip_keeps_nanoseconds() -> Result<()> {
        let t = Instant::parse_rfc3339("2026-10-31T14:14:32.000000007Z")?;
        assert_eq!(t.to_rfc3339(), "2026-10-31T14:14:32.000000007Z");
        Ok(())
    }
}
