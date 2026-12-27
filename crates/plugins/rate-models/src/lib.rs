// SPDX-License-Identifier: Apache-2.0
//! `rate-models` — `flat` (the identity) and `scheduled` (a rate that steps at stated instants,
//! applied as future-dated rate changes by jobs; spec 002 FR-014).

use std::sync::Arc;

use ever_pay_core::{Instant, Rate, RateSpec, Result};
use ever_pay_plugin_api::{Manifest, Plugin, Registrar};
use ever_pay_policy_api::RateModel;

/// The flat model.
#[derive(Debug, Default, Clone, Copy)]
pub struct Flat;

impl RateModel for Flat {
    fn id(&self) -> &'static str {
        "flat"
    }
    fn rate_at(&self, base: &Rate, _params: &serde_json::Value, _t: Instant) -> Result<Rate> {
        Ok(*base)
    }
}

/// The scheduled model: `params.steps = [{at, rate}]`; the latest step at or before `t` wins.
#[derive(Debug, Default, Clone, Copy)]
pub struct Scheduled;

impl RateModel for Scheduled {
    fn id(&self) -> &'static str {
        "scheduled"
    }
    fn rate_at(&self, base: &Rate, params: &serde_json::Value, t: Instant) -> Result<Rate> {
        let mut best: Option<(i64, Rate)> = None;
        for step in params
            .get("steps")
            .and_then(|s| s.as_array())
            .cloned()
            .unwrap_or_default()
        {
            let at = step
                .get("at")
                .and_then(|v| v.as_str())
                .map(Instant::parse_rfc3339)
                .transpose()?;
            let spec: Option<RateSpec> = step
                .get("rate")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok());
            if let (Some(at), Some(spec)) = (at, spec)
                && at <= t
                && best.is_none_or(|(b, _)| at.ns() >= b)
            {
                best = Some((at.ns(), Rate::parse(&spec)?));
            }
        }
        Ok(best.map_or(*base, |(_, r)| r))
    }
}

/// The plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct RateModelsPlugin;

impl Plugin for RateModelsPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "rate-models",
            version: env!("CARGO_PKG_VERSION"),
            description: "Rate models: flat, scheduled",
        }
    }
    fn register(&self, r: &mut dyn Registrar) -> std::result::Result<(), String> {
        r.rate_model(Arc::new(Flat));
        r.rate_model(Arc::new(Scheduled));
        Ok(())
    }
}
