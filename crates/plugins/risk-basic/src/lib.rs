// SPDX-License-Identifier: Apache-2.0
//! `risk-basic` — velocity caps and the new-pair cap (spec 003 US8, FR-028). Gates
//! refuse or ask for confirmation; they never move money (they have no ledger capability).

use std::sync::Arc;

use ever_pay_plugin_api::{Manifest, Plugin, Registrar};
use ever_pay_policy_api::{RiskContext, RiskDecision, RiskGate};

/// ≤ 3 cards per payer per day.
pub const MAX_CARDS_PER_PAYER_PER_DAY: u32 = 3;
/// ≤ 5 new payers per IP per day.
pub const MAX_NEW_PAYERS_PER_IP_PER_DAY: u32 = 5;
/// New payer–payee pairs: $2,000 of card money per day for 7 days.
pub const NEW_PAIR_DAILY_CAP_MINOR: i64 = 200_000;

/// The basic gates.
#[derive(Debug, Default, Clone, Copy)]
pub struct Basic;

impl RiskGate for Basic {
    fn id(&self) -> &'static str {
        "risk-basic"
    }

    fn check(&self, ctx: &RiskContext) -> RiskDecision {
        let refuse = |slug: &str, detail: &str| RiskDecision::Refuse {
            slug: slug.into(),
            detail: detail.into(),
        };
        match ctx.action.as_str() {
            "save_method" => {
                if ctx.cards_saved_today > MAX_CARDS_PER_PAYER_PER_DAY {
                    return refuse(
                        "velocity_cards_per_day",
                        "a payer can add at most three cards a day",
                    );
                }
                if ctx.card_funding.as_deref() == Some("prepaid") {
                    return refuse("prepaid_card_refused", "prepaid cards cannot fund flows");
                }
            }
            "create_payer" => {
                if ctx.new_payers_from_ip_today > MAX_NEW_PAYERS_PER_IP_PER_DAY {
                    return refuse(
                        "velocity_new_payers",
                        "too many new payers from this address today",
                    );
                }
            }
            "open_flow"
                if ctx.new_pair
                    && ctx.pair_card_today_minor + ctx.pair_card_adding_minor
                        > NEW_PAIR_DAILY_CAP_MINOR =>
            {
                return refuse(
                    "new_pair_daily_cap",
                    "a new payer and payee can move at most $2,000.00 of card money a day for their first 7 days",
                );
            }
            _ => {}
        }
        RiskDecision::Allow
    }
}

/// The plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct RiskBasicPlugin;

impl Plugin for RiskBasicPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "risk-basic",
            version: env!("CARGO_PKG_VERSION"),
            description: "Velocity caps, the prepaid block and the new-pair cap",
        }
    }
    fn register(&self, r: &mut dyn Registrar) -> Result<(), String> {
        r.risk_gate(Arc::new(Basic));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_tester_refused_at_the_fourth_card() {
        let ctx = |n| RiskContext {
            action: "save_method".into(),
            cards_saved_today: n,
            ..RiskContext::default()
        };
        assert_eq!(Basic.check(&ctx(3)), RiskDecision::Allow);
        assert!(matches!(Basic.check(&ctx(4)), RiskDecision::Refuse { .. }));
    }

    #[test]
    fn new_pair_cap() {
        let ctx = RiskContext {
            action: "open_flow".into(),
            new_pair: true,
            pair_card_today_minor: 190_000,
            pair_card_adding_minor: 12_000,
            ..RiskContext::default()
        };
        assert!(matches!(Basic.check(&ctx), RiskDecision::Refuse { .. }));
    }
}
