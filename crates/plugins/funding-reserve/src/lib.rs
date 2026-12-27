// SPDX-License-Identifier: Apache-2.0
//! `funding-reserve` — cards on a direct pipe (doc 07 §1, spec 003 US2): authorize the next block
//! on the payee's own account, capture exactly what accrued at its end, authorize the next. One
//! authorization per block, never stacked. The block is never shorter than one hour, never shorter
//! than the rail-derived floor (the block that produces $120 at the payer's outflow — 1 h at
//! $120/h, 4 h at $30/h), and never longer than the authorization lives.

use ever_pay_core::{Duration, EverPayError, Money, NANO_PER_MINOR, Result};
use ever_pay_pipe_api::FundingMode;
use ever_pay_policy_api::{
    Cadence, FundingPolicy, MIN_BLOCK_NS, PlanContext, check_block_against_horizon,
};

/// The `reserve` policy.
#[derive(Debug, Default, Clone, Copy)]
pub struct Reserve;

const S: i64 = 1_000_000_000;

impl FundingPolicy for Reserve {
    fn mode(&self) -> FundingMode {
        FundingMode::Reserve
    }

    fn plan(&self, ctx: &PlanContext) -> Result<Cadence> {
        let floor_amount = ctx.economics.min_block_minor();
        let floor_ns = ctx
            .outflow
            .ns_to_accrue(i128::from(floor_amount) * NANO_PER_MINOR)?;
        let floor_ns = (floor_ns + S - 1) / S * S; // whole seconds, rounded up
        let derived = floor_ns.max(MIN_BLOCK_NS);
        let length_ns = match ctx.requested {
            Some(d) if d.ns() < MIN_BLOCK_NS => {
                return Err(EverPayError::invalid(
                    "funding.block",
                    "a card block is never shorter than one hour (doc 07 §1)",
                ));
            }
            Some(d) if d.ns() < floor_ns => {
                return Err(EverPayError::invalid(
                    "funding.block",
                    format!(
                        "at this rate a block of {} captures less than the card fee floor of {}; the shortest block is {}",
                        d.to_iso(),
                        Money::from_minor(floor_amount, ctx.economics.currency).to_decimal_string(),
                        Duration(derived).to_iso()
                    ),
                ));
            }
            Some(d) => d.ns(),
            None => derived,
        };
        check_block_against_horizon(length_ns, &ctx.economics)?;
        Ok(Cadence::Block { length_ns })
    }
}

/// The plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReservePlugin;

impl ever_pay_plugin_api::Plugin for ReservePlugin {
    fn manifest(&self) -> ever_pay_plugin_api::Manifest {
        ever_pay_plugin_api::Manifest {
            id: "funding-reserve",
            version: env!("CARGO_PKG_VERSION"),
            description: "Funding policy `reserve` for direct pipes",
        }
    }
    fn register(
        &self,
        r: &mut dyn ever_pay_plugin_api::Registrar,
    ) -> std::result::Result<(), String> {
        r.funding_policy(std::sync::Arc::new(Reserve));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ever_pay_core::Currency;
    use ever_pay_rail_api::{MethodKind, RailEconomics};
    use ever_pay_test_utils::usd_rate;

    fn card() -> RailEconomics {
        RailEconomics {
            method: MethodKind::Card,
            currency: Currency::Usd,
            min_amount_minor: 50,
            fixed_fee_minor: 30,
            proportional_ppm: 29_000,
            fee_cap_minor: None,
            target_fee_share_ppm: 31_500,
            authorization_horizon_ns: Some((4 * 86_400 + 18 * 3_600) * S),
            reversal_window_ns: 0,
            request_budget_per_second: 25,
            source: "test".into(),
        }
    }

    #[test]
    fn hour_at_120_and_four_hours_at_30() -> Result<()> {
        let at = |r: &str| {
            Reserve.plan(&PlanContext {
                outflow: usd_rate(r, "hour")?,
                economics: card(),
                requested: None,
            })
        };
        assert_eq!(
            at("120.00")?,
            Cadence::Block {
                length_ns: 3_600 * S
            }
        );
        assert_eq!(
            at("30.00")?,
            Cadence::Block {
                length_ns: 4 * 3_600 * S
            }
        );
        assert_eq!(
            at("600.00")?,
            Cadence::Block {
                length_ns: 3_600 * S
            }
        );
        Ok(())
    }

    #[test]
    fn refuses_a_week_and_ten_minutes() -> Result<()> {
        let r = usd_rate("120.00", "hour")?;
        let week = Reserve.plan(&PlanContext {
            outflow: r,
            economics: card(),
            requested: Some(Duration::parse_iso("P7D")?),
        });
        assert!(week.is_err());
        let ten = Reserve.plan(&PlanContext {
            outflow: r,
            economics: card(),
            requested: Some(Duration::parse_iso("PT10M")?),
        });
        assert!(ten.is_err());
        Ok(())
    }
}
