// SPDX-License-Identifier: Apache-2.0
//! `rail-stripe` — the Tier 1 rail: Stripe Connect **Standard** accounts, **direct charges** on the
//! payee's own account (`Stripe-Account` header) and Ever's fee as the **application fee**
//! (spec 005, doc 06 §5.0). It carries the `stripe_direct` pipe.
//!
//! # What the pipe is
//!
//! The payee is the merchant on their own Stripe account (connected by OAuth; Stripe holds the
//! KYC, the losses and the payouts). The payer saves a card or a US bank account **once**, on a
//! customer on Ever's platform account, which holds no money. For every block or window the saved
//! method is **cloned** onto the payee's account and charged there; Ever's per-second fee travels
//! as `application_fee_amount`. Ever instructs charges and possesses no funds.
//!
//! # Rail-neutral by construction
//!
//! No Stripe type appears in any public signature: requests and answers are the contract's types
//! (`ever-pay-rail-api`), references are opaque strings, failures are [`RailError`]s. The
//! `async-stripe` release candidate (pinned exact, as in ever-co/now) stays inside this crate.
//!
//! # Configuration
//!
//! See [`config`]. A **live key refuses to start** without `EVER_PAY_STRIPE_LIVE_MODE_ACK=1` and a
//! named `EVER_PAY_OPERATOR_ENTITY`.
//!
//! # Rate limits and retries
//!
//! A token bucket paces calls to `economics(method).request_budget_per_second` (25/s on TEST, 100/s
//! live). 429s, 5xx and transport failures are retried with backoff and **the same idempotency
//! key**, so a retry is the same request to Stripe, never a second charge.
//!
//! [`RailError`]: ever_pay_rail_api::RailError

mod account;
mod client;
pub mod config;
mod economics;
mod oauth;
mod rail;
pub mod webhook;

use std::sync::Arc;

use ever_pay_plugin_api::{Manifest, Plugin, Registrar};

pub use config::{ConfigError, KeyMode, StripeConfig};
pub use rail::StripeRail;

/// The plugin id.
pub const PLUGIN_ID: &str = "rail-stripe";

/// The plugin: registers the Stripe rail and every funding shape whose rail is `stripe`
/// (`stripe_direct`, implemented; the balance shapes with their notes, refusing flows until built).
#[derive(Debug, Clone)]
pub struct RailStripePlugin {
    config: Result<StripeConfig, ConfigError>,
}

impl RailStripePlugin {
    /// Configured from the process environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            config: StripeConfig::from_env(),
        }
    }

    /// Configured explicitly.
    #[must_use]
    pub fn with_config(config: StripeConfig) -> Self {
        Self { config: Ok(config) }
    }
}

impl Plugin for RailStripePlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: PLUGIN_ID,
            version: env!("CARGO_PKG_VERSION"),
            description: "Stripe Connect Standard accounts, direct charges and application fees (the stripe_direct pipe)",
        }
    }

    fn register(&self, r: &mut dyn Registrar) -> Result<(), String> {
        let config = self.config.clone().map_err(|e| e.to_string())?;
        let rail = StripeRail::new(config).map_err(|e| e.to_string())?;
        r.rail(Arc::new(rail));
        for shape in ever_pay_pipe_api::builtin_shapes()
            .into_iter()
            .filter(|s| s.rail == "stripe")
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
    use ever_pay_rail_api::MethodKind;

    use super::*;

    #[derive(Default)]
    struct Collect {
        rails: Vec<Arc<dyn MerchantPayeeRail>>,
        shapes: Vec<FundingShape>,
    }

    impl Registrar for Collect {
        fn rail(&mut self, rail: Arc<dyn MerchantPayeeRail>) {
            self.rails.push(rail);
        }
        fn usage_rail(&mut self, _: Arc<dyn UsageMeterRail>) {}
        fn funding_policy(&mut self, _: Arc<dyn FundingPolicy>) {}
        fn risk_gate(&mut self, _: Arc<dyn RiskGate>) {}
        fn rate_model(&mut self, _: Arc<dyn RateModel>) {}
        fn shape(&mut self, shape: FundingShape) {
            self.shapes.push(shape);
        }
        fn notifier(&mut self, _: Arc<dyn Notifier>) {}
    }

    fn test_config() -> Result<StripeConfig, ConfigError> {
        StripeConfig::from_lookup(|k| {
            (k == config::env::SECRET_KEY).then(|| "sk_test_unit".to_owned())
        })
    }

    #[test]
    fn the_plugin_registers_the_rail_and_the_stripe_shapes() -> Result<(), String> {
        let plugin = RailStripePlugin::with_config(test_config().map_err(|e| e.0)?);
        assert_eq!(plugin.manifest().id, "rail-stripe");
        let mut r = Collect::default();
        plugin.register(&mut r)?;
        assert_eq!(r.rails.len(), 1);
        let rail = &r.rails[0];
        assert_eq!(rail.id(), "stripe");
        assert_eq!(
            rail.methods(),
            vec![MethodKind::Card, MethodKind::UsBankAccount]
        );
        assert_eq!(rail.economics(MethodKind::Card).min_block_minor(), 12_000);
        let direct = r
            .shapes
            .iter()
            .find(|s| s.id == "stripe_direct")
            .ok_or("stripe_direct not registered")?;
        assert!(direct.implemented && direct.flags_required.is_empty());
        assert!(r.shapes.iter().all(|s| s.rail == "stripe"));
        assert!(
            r.shapes
                .iter()
                .filter(|s| s.id != "stripe_direct")
                .all(|s| !s.implemented),
            "balance shapes refuse flows"
        );
        assert!(
            !r.shapes.iter().any(|s| s.id == "polar_usage"),
            "polar_usage is rail-polar's"
        );
        Ok(())
    }

    #[test]
    fn a_plugin_without_configuration_names_what_is_missing() {
        let plugin = RailStripePlugin {
            config: StripeConfig::from_lookup(|_| None),
        };
        let mut r = Collect::default();
        let err = plugin.register(&mut r).expect_err("no key, no rail");
        assert!(err.contains(config::env::SECRET_KEY), "{err}");
        assert!(r.rails.is_empty() && r.shapes.is_empty());
    }
}
