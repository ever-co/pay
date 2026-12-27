// SPDX-License-Identifier: Apache-2.0
//! What each Stripe method costs and promises, read from the **dated pricing fixture**
//! (`fixtures/stripe-pricing-2026-10-31.json`, spec 005 FR-050).
//!
//! The fixture is compiled into the crate, so the numbers a deployment runs on are exactly the
//! numbers in the repository at that commit. It is refreshed by a person once a month — the file and
//! its date change together — and never by a test that scrapes Stripe's pricing page.

use std::str::FromStr;

use serde::Deserialize;

use ever_pay_core::{Currency, Duration};
use ever_pay_rail_api::{MethodKind, RailEconomics};

use crate::config::KeyMode;

/// The fixture's file name, recorded in every [`RailEconomics::source`].
pub(crate) const FIXTURE_NAME: &str = "stripe-pricing-2026-10-31.json";

/// The fixture itself.
pub(crate) const FIXTURE: &str = include_str!("../fixtures/stripe-pricing-2026-10-31.json");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    schema: String,
    rail: String,
    checked_on: String,
    #[expect(
        dead_code,
        reason = "read by people, kept typed so a typo in it fails the parse"
    )]
    next_check_due: String,
    #[expect(
        dead_code,
        reason = "read by people, kept typed so a typo in it fails the parse"
    )]
    how_checked: String,
    methods: Methods,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Methods {
    card: MethodPricing,
    us_bank_account: MethodPricing,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MethodPricing {
    currency: String,
    min_amount_minor: i64,
    fixed_fee_minor: i64,
    proportional_ppm: u32,
    fee_cap_minor: Option<i64>,
    target_fee_share_ppm: u32,
    authorization_horizon: Option<String>,
    reversal_window: String,
    request_budget_per_second: Budget,
    #[expect(
        dead_code,
        reason = "read by people, kept typed so a typo in it fails the parse"
    )]
    notes: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Budget {
    test: u32,
    live: u32,
}

/// The economics of both methods, for one key mode (the request budget differs: 25/s in TEST,
/// 100/s live).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pricing {
    pub(crate) card: RailEconomics,
    pub(crate) us_bank_account: RailEconomics,
    pub(crate) checked_on: String,
}

impl Pricing {
    /// The economics of one method.
    pub(crate) fn of(&self, method: MethodKind) -> &RailEconomics {
        match method {
            MethodKind::Card => &self.card,
            MethodKind::UsBankAccount => &self.us_bank_account,
        }
    }
}

/// Parse the compiled-in fixture.
pub(crate) fn pricing(mode: KeyMode) -> Result<Pricing, String> {
    parse(FIXTURE, mode)
}

/// Parse a pricing fixture. Every malformed field is an error, never a default: a wrong price is
/// worse than a refusal to boot.
pub(crate) fn parse(text: &str, mode: KeyMode) -> Result<Pricing, String> {
    let fixture: Fixture =
        serde_json::from_str(text).map_err(|e| format!("{FIXTURE_NAME}: {e}"))?;
    if fixture.schema != "ever-pay/rail-pricing/1" {
        return Err(format!(
            "{FIXTURE_NAME}: unknown schema `{}`",
            fixture.schema
        ));
    }
    if fixture.rail != "stripe" {
        return Err(format!(
            "{FIXTURE_NAME}: fixture is for rail `{}`, not `stripe`",
            fixture.rail
        ));
    }
    let source = format!(
        "{FIXTURE_NAME} (Stripe's published US pricing, checked by hand on {})",
        fixture.checked_on
    );
    let card = method(MethodKind::Card, &fixture.methods.card, mode, &source)?;
    let us_bank_account = method(
        MethodKind::UsBankAccount,
        &fixture.methods.us_bank_account,
        mode,
        &source,
    )?;
    if card.authorization_horizon_ns.is_none() {
        return Err(format!(
            "{FIXTURE_NAME}: a card must declare its authorization horizon"
        ));
    }
    Ok(Pricing {
        card,
        us_bank_account,
        checked_on: fixture.checked_on,
    })
}

fn method(
    kind: MethodKind,
    p: &MethodPricing,
    mode: KeyMode,
    source: &str,
) -> Result<RailEconomics, String> {
    let name = kind.as_str();
    let currency = Currency::from_str(&p.currency)
        .map_err(|_| format!("{FIXTURE_NAME}: {name}: unknown currency `{}`", p.currency))?;
    let iso = |what: &str, s: &str| -> Result<i64, String> {
        Duration::parse_iso(s).map(|d| d.ns()).map_err(|_| {
            format!("{FIXTURE_NAME}: {name}: {what} `{s}` is not an ISO-8601 duration")
        })
    };
    if p.min_amount_minor <= 0 || p.fixed_fee_minor < 0 || p.fee_cap_minor.is_some_and(|c| c <= 0) {
        return Err(format!("{FIXTURE_NAME}: {name}: amounts must be positive"));
    }
    if p.proportional_ppm >= 1_000_000 || p.target_fee_share_ppm >= 1_000_000 {
        return Err(format!(
            "{FIXTURE_NAME}: {name}: a fee share is below one million ppm"
        ));
    }
    let authorization_horizon_ns = p
        .authorization_horizon
        .as_deref()
        .map(|s| iso("authorization_horizon", s))
        .transpose()?;
    Ok(RailEconomics {
        method: kind,
        currency,
        min_amount_minor: p.min_amount_minor,
        fixed_fee_minor: p.fixed_fee_minor,
        proportional_ppm: p.proportional_ppm,
        fee_cap_minor: p.fee_cap_minor,
        target_fee_share_ppm: p.target_fee_share_ppm,
        authorization_horizon_ns,
        reversal_window_ns: iso("reversal_window", &p.reversal_window)?,
        request_budget_per_second: match mode {
            KeyMode::Test => p.request_budget_per_second.test,
            KeyMode::Live => p.request_budget_per_second.live,
        },
        source: source.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;
    const DAY: i64 = 86_400 * S;

    #[test]
    fn the_fixture_parses_into_the_corpus_numbers() -> Result<(), String> {
        let p = pricing(KeyMode::Test)?;
        let card = p.of(MethodKind::Card);
        assert_eq!(card.method, MethodKind::Card);
        assert_eq!(card.currency, Currency::Usd);
        assert_eq!((card.proportional_ppm, card.fixed_fee_minor), (29_000, 30));
        assert_eq!(card.min_amount_minor, 50);
        assert_eq!(card.fee_cap_minor, None);
        assert_eq!(card.target_fee_share_ppm, 31_500);
        assert_eq!(
            card.authorization_horizon_ns,
            Some(4 * DAY + 18 * 3_600 * S)
        );
        assert_eq!(card.reversal_window_ns, 120 * DAY);
        assert_eq!(card.request_budget_per_second, 25);
        assert!(
            card.source.contains("2026-10-31"),
            "the source carries the date: {}",
            card.source
        );

        let bank = p.of(MethodKind::UsBankAccount);
        assert_eq!((bank.proportional_ppm, bank.fixed_fee_minor), (8_000, 0));
        assert_eq!(bank.fee_cap_minor, Some(500));
        assert_eq!(bank.min_amount_minor, 50);
        assert_eq!(
            bank.authorization_horizon_ns, None,
            "a bank debit cannot reserve"
        );
        assert_eq!(bank.reversal_window_ns, 60 * DAY);
        assert_eq!(p.checked_on, "2026-10-31");
        Ok(())
    }

    #[test]
    fn the_live_budget_is_one_hundred() -> Result<(), String> {
        let p = pricing(KeyMode::Live)?;
        assert_eq!(p.of(MethodKind::Card).request_budget_per_second, 100);
        assert_eq!(
            p.of(MethodKind::UsBankAccount).request_budget_per_second,
            100
        );
        Ok(())
    }

    /// Doc 06 §3: the card block floor is the block that produces $120.00, and the fee numbers of
    /// the corpus's worked examples come out of the fixture, not out of constants.
    #[test]
    fn fee_and_floor_numbers() -> Result<(), String> {
        let p = pricing(KeyMode::Test)?;
        let card = p.of(MethodKind::Card);
        assert_eq!(card.min_block_minor(), 12_000, "the $120 block floor");
        assert_eq!(card.fee_on(2_906), 114, "$29.06 capture → $1.14");
        assert_eq!(card.fee_on(12_000), 378, "$120.00 block → $3.78");
        assert_eq!(card.fee_on(50), 31, "the $0.50 minimum → $0.31");

        let bank = p.of(MethodKind::UsBankAccount);
        assert_eq!(bank.fee_on(96_000), 500, "a $960 day is capped at $5.00");
        assert_eq!(bank.fee_on(10_000), 80, "$100 → $0.80");
        assert_eq!(
            bank.min_block_minor(),
            50,
            "a capped fee has no block floor above the minimum"
        );
        Ok(())
    }

    #[test]
    fn a_malformed_fixture_refuses() {
        let broken = FIXTURE.replace("\"P120D\"", "\"120 days\"");
        assert!(
            parse(&broken, KeyMode::Test).is_err(),
            "a bad duration is refused"
        );
        let unknown = FIXTURE.replace(
            "\"min_amount_minor\": 50,",
            "\"min_amount_minor\": 50, \"surprise\": 1,",
        );
        assert!(
            parse(&unknown, KeyMode::Test).is_err(),
            "an unknown field is refused, not ignored"
        );
        let other = FIXTURE.replace("\"rail\": \"stripe\"", "\"rail\": \"polar\"");
        assert!(parse(&other, KeyMode::Test).is_err());
        let no_horizon = FIXTURE.replace("\"P4DT18H\"", "null");
        assert!(
            parse(&no_horizon, KeyMode::Test).is_err(),
            "a card must declare its horizon"
        );
    }
}
