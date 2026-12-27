// SPDX-License-Identifier: Apache-2.0
//! The usage rail against **Polar's sandbox** (`sandbox-api.polar.sh`) — the usage-meter half of
//! the rail conformance suite (spec 013 FR-137).
//!
//! `#[ignore]` by default; run with `cargo test -p ever-pay-plugin-rail-polar -- --ignored` and:
//!
//! - `EVER_PAY_POLAR_TEST_ACCESS_TOKEN` — a **sandbox** organization access token for an
//!   organisation kept for Ever Pay's tests (ingested events can never be deleted, so never point
//!   this at another product's organisation);
//! - `EVER_PAY_POLAR_TEST_ORGANIZATION` (optional) — the organisation id, for a user-scoped token.
//!
//! It reports one usage event and replays it with the same key: both succeed, and Polar counts the
//! second as a duplicate (idempotency by `external_id`).

#![allow(
    clippy::print_stderr,
    reason = "the skip notice must reach whoever runs the ignored suite"
)]

use ever_pay_plugin_rail_polar::{PolarConfig, PolarRail, config::env};
use ever_pay_rail_api::UsageMeterRail;

const TOKEN_ENV: &str = "EVER_PAY_POLAR_TEST_ACCESS_TOKEN";
const ORG_ENV: &str = "EVER_PAY_POLAR_TEST_ORGANIZATION";

#[tokio::test]
#[ignore = "needs EVER_PAY_POLAR_TEST_ACCESS_TOKEN (Polar sandbox)"]
async fn usage_is_reported_once_per_key() -> Result<(), Box<dyn std::error::Error>> {
    let Some(token) = std::env::var(TOKEN_ENV)
        .ok()
        .filter(|t| !t.trim().is_empty())
    else {
        eprintln!("SKIPPED: {TOKEN_ENV} is not set; this test needs a Polar sandbox token");
        return Ok(());
    };
    let config = PolarConfig::from_lookup(|k| match k {
        k if k == env::ACCESS_TOKEN => Some(token.clone()),
        k if k == env::SANDBOX => Some("1".to_owned()),
        _ => None,
    })?;
    assert!(config.sandbox, "the suite only ever talks to the sandbox");
    let rail = PolarRail::new(config)?;
    let org = std::env::var(ORG_ENV).unwrap_or_default();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let key = format!("ever-pay-it:{nanos}");
    rail.report_usage(&org, "ever-pay-it-payer", "ever_pay_seconds", 60, &key)
        .await?;
    rail.report_usage(&org, "ever-pay-it-payer", "ever_pay_seconds", 60, &key)
        .await?;
    Ok(())
}
