// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-plugin-api` — the plugin contract (constitution I, spec 001 FR-005).
//!
//! A plugin declares a manifest and **contributes** through a [`Registrar`]: rails, funding
//! policies, risk gates, rate models, funding shapes, notifiers. It never receives a database or a
//! ledger handle — a plugin cannot obtain a ledger connection (compile-time: nothing here exposes
//! one). Plugins never depend on each other; they meet through the contracts.

use std::sync::Arc;

pub use ever_pay_notify_api::Notifier;
pub use ever_pay_pipe_api::FundingShape;
pub use ever_pay_policy_api::{FundingPolicy, RateModel, RiskGate};
pub use ever_pay_rail_api::{MerchantPayeeRail, UsageMeterRail};

/// What a plugin is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Manifest {
    /// Stable id (`rail-stripe`).
    pub id: &'static str,
    /// Version.
    pub version: &'static str,
    /// One line.
    pub description: &'static str,
}

/// Where a plugin puts its contributions.
pub trait Registrar {
    /// A direct-pipe rail.
    fn rail(&mut self, rail: Arc<dyn MerchantPayeeRail>);
    /// A usage-meter rail (Polar).
    fn usage_rail(&mut self, rail: Arc<dyn UsageMeterRail>);
    /// A funding policy.
    fn funding_policy(&mut self, policy: Arc<dyn FundingPolicy>);
    /// A risk gate.
    fn risk_gate(&mut self, gate: Arc<dyn RiskGate>);
    /// A rate model.
    fn rate_model(&mut self, model: Arc<dyn RateModel>);
    /// A funding shape (rails register the shapes they carry).
    fn shape(&mut self, shape: FundingShape);
    /// A notifier.
    fn notifier(&mut self, notifier: Arc<dyn Notifier>);
}

/// A plugin.
pub trait Plugin: Send + Sync {
    /// Its manifest.
    fn manifest(&self) -> Manifest;
    /// Register its contributions. A plugin that cannot start (missing configuration) returns an
    /// error naming what is missing; a disabled plugin is simply not constructed.
    fn register(&self, r: &mut dyn Registrar) -> Result<(), String>;
}
