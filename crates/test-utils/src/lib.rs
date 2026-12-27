// SPDX-License-Identifier: Apache-2.0
//! Test helpers shared across crates: a deterministic provider and rate builders.

pub use ever_pay_core::provider::FixedProvider;
use ever_pay_core::{Currency, Rate, RateSpec, Result};

/// `$amount` per `per` in USD.
pub fn usd_rate(amount: &str, per: &str) -> Result<Rate> {
    Rate::parse(&RateSpec {
        amount: amount.into(),
        currency: Currency::Usd,
        per: per.into(),
    })
}

/// 2026-10-31T14:00:00Z in nanoseconds — the corpus's worked-example instant.
pub const T0_NS: i64 = 1_793_455_200_000_000_000;

/// Seconds to nanoseconds.
#[must_use]
pub const fn s(secs: i64) -> i64 {
    secs * 1_000_000_000
}
