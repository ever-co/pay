// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-policy-api` — funding policies, risk gates and rate models (spec 003 FR-020).
//!
//! A policy **decides**; it never moves money. It has no ledger or rail capability: the engine and
//! the jobs act on its decision (constitution III: a plugin may request a money command and can
//! never perform one).

use serde::{Deserialize, Serialize};

use ever_pay_core::{Currency, Duration, EverPayError, Instant, Rate, Result};
use ever_pay_pipe_api::FundingMode;
use ever_pay_rail_api::RailEconomics;

/// One hour — a card block is never shorter (doc 07 §1).
pub const MIN_BLOCK_NS: i64 = 3_600_000_000_000;
/// Grace before an authorization lapses: the block must end at least this long before it.
pub const AUTH_GRACE_NS: i64 = 6 * 3_600_000_000_000;
/// Default bank-debit window (doc 07 §1).
pub const DEFAULT_WINDOW_NS: i64 = 86_400_000_000_000;

/// What a funding policy is asked to plan.
#[derive(Debug, Clone)]
pub struct PlanContext {
    /// The payer's total outflow on this flow (rate + surcharge).
    pub outflow: Rate,
    /// The method's economics.
    pub economics: RailEconomics,
    /// A block or window length the integrator asked for, if any.
    pub requested: Option<Duration>,
}

/// The cadence a policy chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cadence {
    /// Cards: authorize `length_ns` of time ahead, capture what accrued at its end.
    Block {
        /// Block length.
        length_ns: i64,
    },
    /// Bank debits: one charge per window for what accrued.
    Window {
        /// Window length.
        length_ns: i64,
    },
}

impl Cadence {
    /// The length in nanoseconds.
    #[must_use]
    pub const fn length_ns(&self) -> i64 {
        match self {
            Self::Block { length_ns } | Self::Window { length_ns } => *length_ns,
        }
    }
}

/// A funding policy (one per funding mode).
pub trait FundingPolicy: Send + Sync {
    /// The mode it implements.
    fn mode(&self) -> FundingMode;
    /// Choose and validate the cadence. Refusals are `422` with the arithmetic in words.
    fn plan(&self, ctx: &PlanContext) -> Result<Cadence>;
}

/// What a risk gate sees. Counts are computed by the action layer from Ever Pay's own rows.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RiskContext {
    /// `open_flow`, `save_method`, `create_payer`.
    pub action: String,
    /// Cards this payer saved today (including the one being saved).
    pub cards_saved_today: u32,
    /// New payers created from this IP today.
    pub new_payers_from_ip_today: u32,
    /// Whether the payer–payee pair is new (first seen within 7 days).
    pub new_pair: bool,
    /// Card money already authorized or charged for this pair today, minor units.
    pub pair_card_today_minor: i64,
    /// What this action would add for the pair today (the first block), minor units.
    pub pair_card_adding_minor: i64,
    /// The card's funding (`prepaid` never funds).
    pub card_funding: Option<String>,
    /// The currency.
    pub currency: Option<Currency>,
}

/// A gate's decision. A gate has no ledger capability (compile-time: it only returns this).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum RiskDecision {
    /// Let it through.
    Allow,
    /// Refuse with a stable slug and a reason.
    Refuse {
        /// Slug.
        slug: String,
        /// Reason.
        detail: String,
    },
    /// A human must confirm first.
    Confirm {
        /// Reason.
        detail: String,
    },
}

/// A risk gate (spec 003 US8).
pub trait RiskGate: Send + Sync {
    /// Its id.
    fn id(&self) -> &'static str;
    /// Decide.
    fn check(&self, ctx: &RiskContext) -> RiskDecision;
}

/// A rate model: the rate in force at an instant (spec 002 FR-014). `flat` is the identity.
pub trait RateModel: Send + Sync {
    /// Its id.
    fn id(&self) -> &'static str;
    /// The rate at `t` given the flow's base rate and the model's parameters.
    fn rate_at(&self, base: &Rate, params: &serde_json::Value, t: Instant) -> Result<Rate>;
}

/// Shared validation: a block may not outlive the method's authorization.
pub fn check_block_against_horizon(length_ns: i64, economics: &RailEconomics) -> Result<()> {
    let Some(horizon) = economics.authorization_horizon_ns else {
        return Err(EverPayError::invalid(
            "funding.block",
            "this payment method cannot authorize blocks",
        ));
    };
    if length_ns > horizon - AUTH_GRACE_NS {
        return Err(EverPayError::invalid(
            "funding.block",
            format!(
                "a block of {} is longer than this card's authorization lives ({} less a {} grace)",
                Duration(length_ns).to_iso(),
                Duration(horizon).to_iso(),
                Duration(AUTH_GRACE_NS).to_iso()
            ),
        ));
    }
    Ok(())
}
