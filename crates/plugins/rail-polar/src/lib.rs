// SPDX-License-Identifier: Apache-2.0
//! `rail-polar` — the usage-meter rail: the `polar_usage` pipe (spec 013).
//!
//! The payee is a Polar seller and Polar is the **merchant of record**: Ever reports the seconds
//! each flow accrues to Polar's usage meter; Polar bills the payer on Polar's own billing cycle,
//! handles sales tax, refunds and chargebacks as seller of record, and pays the payee when the
//! payee withdraws. Ever holds nothing and takes no fee from the money that moves through Polar.
//!
//! # Human payees are refused
//!
//! Polar's Acceptable Use Policy (effective 2026-10-01) prohibits "Human services", and its Terms
//! define the product as software or digital content (spec 013 research R2). This pipe is for
//! software, API and agent payees — **never a person's time**.
//! The action layer enforces it from `payee.kind` before a flow opens on `polar_usage`;
//! [`payee_kind_allowed`] is the rule it applies (fail closed: anything but `software` or
//! `agent_operator` is refused).
//!
//! # What is here
//!
//! - [`PolarRail`]: [`UsageMeterRail::report_usage`](ever_pay_rail_api::UsageMeterRail) over
//!   `POST /v1/events/ingest`, idempotent by `external_id`, retried on 429/5xx with the same key;
//! - [`PolarRail::connect_url`]: the organisation OAuth connect URL;
//! - [`webhook::verify`]: Standard Webhooks verification with `EVER_PAY_POLAR_WEBHOOK_SECRET`;
//! - [`RailPolarPlugin`]: registers the rail and the `polar_usage` shape.
//!
//! Configuration: see [`config`]. No Polar type leaves this crate.

pub mod config;
mod rail;
pub mod webhook;

use std::sync::Arc;

use ever_pay_plugin_api::{Manifest, Plugin, Registrar};

pub use config::{ConfigError, PolarConfig};
pub use rail::PolarRail;

/// The plugin id.
pub const PLUGIN_ID: &str = "rail-polar";

/// Whether a payee of this kind may receive on `polar_usage` (spec 013 research R2): software and
/// agent operators only. `human` — and any kind this build does not know — is refused.
#[must_use]
pub fn payee_kind_allowed(kind: &str) -> bool {
    matches!(kind, "software" | "agent_operator")
}

/// The plugin: registers the Polar usage rail and the `polar_usage` funding shape.
#[derive(Debug, Clone)]
pub struct RailPolarPlugin {
    config: Result<PolarConfig, ConfigError>,
}

impl RailPolarPlugin {
    /// Configured from the process environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            config: PolarConfig::from_env(),
        }
    }

    /// Configured explicitly.
    #[must_use]
    pub fn with_config(config: PolarConfig) -> Self {
        Self { config: Ok(config) }
    }
}

impl Plugin for RailPolarPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: PLUGIN_ID,
            version: env!("CARGO_PKG_VERSION"),
            description: "Polar's usage meter, Polar as merchant of record (the polar_usage pipe; software payees only)",
        }
    }

    fn register(&self, r: &mut dyn Registrar) -> Result<(), String> {
        let config = self.config.clone().map_err(|e| e.to_string())?;
        let rail = PolarRail::new(config).map_err(|e| e.to_string())?;
        r.usage_rail(Arc::new(rail));
        for shape in ever_pay_pipe_api::builtin_shapes()
            .into_iter()
            .filter(|s| s.id == "polar_usage")
        {
            r.shape(shape);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ever_pay_plugin_api::{
        FundingPolicy, FundingShape, MerchantPayeeRail, Notifier, RateModel, RiskGate,
        UsageMeterRail,
    };

    use super::*;

    #[derive(Default)]
    struct Collect {
        usage: Vec<Arc<dyn UsageMeterRail>>,
        direct: usize,
        shapes: Vec<FundingShape>,
    }

    impl Registrar for Collect {
        fn rail(&mut self, _: Arc<dyn MerchantPayeeRail>) {
            self.direct += 1;
        }
        fn usage_rail(&mut self, rail: Arc<dyn UsageMeterRail>) {
            self.usage.push(rail);
        }
        fn funding_policy(&mut self, _: Arc<dyn FundingPolicy>) {}
        fn risk_gate(&mut self, _: Arc<dyn RiskGate>) {}
        fn rate_model(&mut self, _: Arc<dyn RateModel>) {}
        fn shape(&mut self, shape: FundingShape) {
            self.shapes.push(shape);
        }
        fn notifier(&mut self, _: Arc<dyn Notifier>) {}
    }

    #[test]
    fn the_plugin_registers_the_usage_rail_and_polar_usage() -> Result<(), String> {
        let config = PolarConfig::from_lookup(|k| match k {
            k if k == config::env::ACCESS_TOKEN => Some("polar_oat_x".into()),
            k if k == config::env::SANDBOX => Some("1".into()),
            _ => None,
        })
        .map_err(|e| e.0)?;
        let plugin = RailPolarPlugin::with_config(config);
        assert_eq!(plugin.manifest().id, "rail-polar");
        let mut r = Collect::default();
        plugin.register(&mut r)?;
        assert_eq!(r.usage.len(), 1);
        assert_eq!(r.usage[0].id(), "polar");
        assert_eq!(r.direct, 0, "Polar is not a direct-charge rail");
        assert_eq!(r.shapes.len(), 1);
        assert_eq!(r.shapes[0].id, "polar_usage");
        assert!(
            r.shapes[0].note.contains("excludes human services"),
            "{}",
            r.shapes[0].note
        );
        Ok(())
    }

    #[test]
    fn a_plugin_without_a_token_names_it() {
        let plugin = RailPolarPlugin {
            config: PolarConfig::from_lookup(|_| None),
        };
        let err = plugin
            .register(&mut Collect::default())
            .expect_err("no token, no rail");
        assert!(err.contains(config::env::ACCESS_TOKEN), "{err}");
    }

    /// Known-dirty control: a human payee is refused; software and agent operators pass; an
    /// unknown kind fails closed.
    #[test]
    fn human_payees_are_refused() {
        assert!(!payee_kind_allowed("human"));
        assert!(payee_kind_allowed("software"));
        assert!(payee_kind_allowed("agent_operator"));
        assert!(!payee_kind_allowed("Human"));
        assert!(!payee_kind_allowed(""));
        assert!(!payee_kind_allowed("contractor"));
    }
}
