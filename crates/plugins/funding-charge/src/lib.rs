// SPDX-License-Identifier: Apache-2.0
//! `funding-charge` — bank debits on a direct pipe (spec 003 US3): one direct charge per payer–payee
//! pair per window (default one day) for what accrued, on the payee's own account. A window below
//! the rail's minimum rolls forward to the next charge.

use ever_pay_core::{Duration, EverPayError, Result};
use ever_pay_pipe_api::FundingMode;
use ever_pay_policy_api::{Cadence, DEFAULT_WINDOW_NS, FundingPolicy, PlanContext};

/// Shortest window: one hour (a bank debit per minute would be all fixed cost).
pub const MIN_WINDOW_NS: i64 = 3_600_000_000_000;
/// Longest window: one week.
pub const MAX_WINDOW_NS: i64 = 7 * 86_400_000_000_000;

/// The `charge` policy.
#[derive(Debug, Default, Clone, Copy)]
pub struct Charge;

impl FundingPolicy for Charge {
    fn mode(&self) -> FundingMode {
        FundingMode::Charge
    }

    fn plan(&self, ctx: &PlanContext) -> Result<Cadence> {
        let length_ns = ctx.requested.map_or(DEFAULT_WINDOW_NS, Duration::ns);
        if !(MIN_WINDOW_NS..=MAX_WINDOW_NS).contains(&length_ns) {
            return Err(EverPayError::invalid(
                "funding.window",
                "a bank-debit window is between one hour and one week",
            ));
        }
        Ok(Cadence::Window { length_ns })
    }
}

/// The plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct ChargePlugin;

impl ever_pay_plugin_api::Plugin for ChargePlugin {
    fn manifest(&self) -> ever_pay_plugin_api::Manifest {
        ever_pay_plugin_api::Manifest {
            id: "funding-charge",
            version: env!("CARGO_PKG_VERSION"),
            description: "Funding policy `charge` for direct pipes",
        }
    }
    fn register(
        &self,
        r: &mut dyn ever_pay_plugin_api::Registrar,
    ) -> std::result::Result<(), String> {
        r.funding_policy(std::sync::Arc::new(Charge));
        Ok(())
    }
}
