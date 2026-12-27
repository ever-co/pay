// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-plugin-host` — the registry: collects every plugin's contributions in activation
//! order, refuses duplicates, and answers `/v1/meta`. A zero-plugin build boots; a disabled plugin
//! is simply absent (constitution I).

use std::collections::BTreeMap;
use std::sync::Arc;

use ever_pay_pipe_api::{FundingMode, FundingShape, builtin_shapes};
use ever_pay_plugin_api::{
    FundingPolicy, Manifest, MerchantPayeeRail, Notifier, Plugin, RateModel, Registrar, RiskGate,
    UsageMeterRail,
};

/// Everything the plugins contributed.
#[derive(Default)]
pub struct Registry {
    /// Manifests in activation order.
    pub manifests: Vec<Manifest>,
    /// Direct-pipe rails by id.
    pub rails: BTreeMap<String, Arc<dyn MerchantPayeeRail>>,
    /// Usage-meter rails by id.
    pub usage_rails: BTreeMap<String, Arc<dyn UsageMeterRail>>,
    /// Funding policies by mode.
    pub funding_policies: BTreeMap<FundingMode, Arc<dyn FundingPolicy>>,
    /// Risk gates in order.
    pub risk_gates: Vec<Arc<dyn RiskGate>>,
    /// Rate models by id.
    pub rate_models: BTreeMap<String, Arc<dyn RateModel>>,
    /// Funding shapes by id (rails register theirs; the rest are notes-only).
    pub shapes: BTreeMap<String, FundingShape>,
    /// Notifiers.
    pub notifiers: Vec<Arc<dyn Notifier>>,
    errors: Vec<String>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field(
                "plugins",
                &self.manifests.iter().map(|m| m.id).collect::<Vec<_>>(),
            )
            .field("rails", &self.rails.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Registrar for Registry {
    fn rail(&mut self, rail: Arc<dyn MerchantPayeeRail>) {
        let id = rail.id().to_string();
        if self.rails.insert(id.clone(), rail).is_some() {
            self.errors
                .push(format!("two plugins register the rail `{id}`"));
        }
    }
    fn usage_rail(&mut self, rail: Arc<dyn UsageMeterRail>) {
        self.usage_rails.insert(rail.id().to_string(), rail);
    }
    fn funding_policy(&mut self, policy: Arc<dyn FundingPolicy>) {
        let m = policy.mode();
        if self.funding_policies.insert(m, policy).is_some() {
            self.errors.push(format!(
                "two plugins register the funding mode `{}`",
                m.as_str()
            ));
        }
    }
    fn risk_gate(&mut self, gate: Arc<dyn RiskGate>) {
        self.risk_gates.push(gate);
    }
    fn rate_model(&mut self, model: Arc<dyn RateModel>) {
        self.rate_models.insert(model.id().to_string(), model);
    }
    fn shape(&mut self, shape: FundingShape) {
        self.shapes.insert(shape.id.clone(), shape);
    }
    fn notifier(&mut self, notifier: Arc<dyn Notifier>) {
        self.notifiers.push(notifier);
    }
}

impl Registry {
    /// Activate plugins in order. Every documented shape is present (notes-only until a rail
    /// implements it), so a pipe can always explain itself.
    pub fn build(plugins: Vec<Box<dyn Plugin>>) -> Result<Self, String> {
        let mut r = Self::default();
        for s in builtin_shapes() {
            let notes_only = FundingShape {
                implemented: false,
                ..s
            };
            r.shapes.insert(notes_only.id.clone(), notes_only);
        }
        for p in plugins {
            let m = p.manifest();
            p.register(&mut r)
                .map_err(|e| format!("plugin `{}` failed to start: {e}", m.id))?;
            r.manifests.push(m);
        }
        if r.errors.is_empty() {
            Ok(r)
        } else {
            Err(r.errors.join("; "))
        }
    }

    /// The shapes as a list for the pipe checker.
    #[must_use]
    pub fn shape_list(&self) -> Vec<FundingShape> {
        self.shapes.values().cloned().collect()
    }

    /// A rail by id.
    #[must_use]
    pub fn rail(&self, id: &str) -> Option<Arc<dyn MerchantPayeeRail>> {
        self.rails.get(id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_plugins_boot_and_every_shape_explains_itself() -> Result<(), String> {
        let r = Registry::build(vec![])?;
        assert!(r.rails.is_empty());
        assert!(r.shapes.contains_key("stripe_cash_balance"));
        assert!(r.shapes.values().all(|s| !s.implemented));
        Ok(())
    }
}
