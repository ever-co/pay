// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-rail-api` — the rail contracts (doc 06 §1).
//!
//! **Rail-neutral by construction** (constitution IV): nothing here names a provider's type, status
//! or hold window. References a rail hands back are opaque strings; idempotency keys are namespaced
//! by the caller. Two implementations exist from day one: `rail-fake` and `rail-stripe`.
//!
//! The MVP pipe `stripe_direct` runs through [`MerchantPayeeRail`]: the payee is the merchant on their
//! own provider account; Ever saves the payer's method on its platform customer (which holds no
//! money), clones it to the payee's account and creates **direct charges** there with Ever's fee as
//! the application fee. Rails are never called inside a database transaction.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use ever_pay_core::{Currency, Instant, Money};

/// A rail failure, in neutral terms.
#[derive(Debug, Clone, Error, Serialize, Deserialize)]
pub enum RailError {
    /// The payer must act (authenticate a card, accept a mandate) at `url`.
    #[error("the payer must act: {code}")]
    NeedsPayer {
        /// Neutral code.
        code: String,
        /// Where the payer acts.
        url: Option<String>,
        /// The payment left waiting at the rail, if any (the caller cancels it rather than
        /// leaving a second authorization open on the card).
        #[serde(default)]
        rail_ref: Option<String>,
    },
    /// The instrument was declined.
    #[error("declined: {code}")]
    Declined {
        /// Neutral decline code (`card_declined`, `insufficient_funds`, `expired_card`, …).
        code: String,
    },
    /// The payee's account cannot take charges now.
    #[error("payee account unavailable: {0}")]
    PayeeUnavailable(String),
    /// A request the rail refused as invalid (a bug on our side).
    #[error("invalid request to rail: {0}")]
    Invalid(String),
    /// A transient failure; the job retries with the same idempotency key.
    #[error("rail temporarily unavailable: {0}")]
    Transient(String),
    /// The rail is not configured on this deployment.
    #[error("rail not configured: {0}")]
    NotConfigured(String),
}

/// A payment-method kind that can be saved once and cloned to payee accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodKind {
    /// A card (reserve: authorize a block, capture what accrued).
    Card,
    /// A US bank account under a debit mandate (charge per window).
    UsBankAccount,
}

impl MethodKind {
    /// Wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::UsBankAccount => "us_bank_account",
        }
    }
    /// Parse.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "card" => Some(Self::Card),
            "us_bank_account" => Some(Self::UsBankAccount),
            _ => None,
        }
    }
}

/// What one rail method costs and promises (doc 06 §1). Declared per method, read by policies,
/// never hard-coded anywhere else. The processing fee fraction is internal arithmetic only and is
/// never displayed as a percentage; surfaces show the resulting amount per event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RailEconomics {
    /// The method.
    pub method: MethodKind,
    /// Currency.
    pub currency: Currency,
    /// Smallest movement the rail accepts.
    pub min_amount_minor: i64,
    /// Fixed fee per crossing, minor units.
    pub fixed_fee_minor: i64,
    /// Proportional fee in parts per million of the amount (internal; never shown as a percentage).
    pub proportional_ppm: u32,
    /// Fee cap per crossing, minor units.
    pub fee_cap_minor: Option<i64>,
    /// The fee share a block should not exceed, in ppm — decides the block floor (doc 06 §3:
    /// the block that produces $120 on a card).
    pub target_fee_share_ppm: u32,
    /// How long an authorization lives, ns (Visa MIT 4 d 18 h). `None` if the method cannot reserve.
    pub authorization_horizon_ns: Option<i64>,
    /// How long the rail can take money back, ns (card disputes 120 d; ACH returns 60 d).
    pub reversal_window_ns: i64,
    /// Requests per second the rail allows.
    pub request_budget_per_second: u32,
    /// Where the prices come from and when they were checked.
    pub source: String,
}

impl RailEconomics {
    /// The provider's processing fee on an amount, minor units, rounded half-up like providers do.
    #[must_use]
    pub fn fee_on(&self, amount_minor: i64) -> i64 {
        let prop =
            (i128::from(amount_minor) * i128::from(self.proportional_ppm) + 500_000) / 1_000_000;
        let fee = i64::try_from(prop)
            .unwrap_or(i64::MAX)
            .saturating_add(self.fixed_fee_minor);
        self.fee_cap_minor.map_or(fee, |cap| fee.min(cap))
    }

    /// The smallest block amount whose fee share stays at or under the target: `fixed / (target −
    /// proportional)`, rounded up to a whole major unit (doc 06 §3; $120.00 on a card).
    #[must_use]
    pub fn min_block_minor(&self) -> i64 {
        if self.target_fee_share_ppm <= self.proportional_ppm {
            return self.min_amount_minor;
        }
        let gap = i128::from(self.target_fee_share_ppm - self.proportional_ppm);
        let a = (i128::from(self.fixed_fee_minor) * 1_000_000 + gap - 1) / gap;
        let unit = i128::from(self.currency.minor_per_major());
        let a = (a + unit - 1) / unit * unit;
        i64::try_from(a)
            .unwrap_or(i64::MAX)
            .max(self.min_amount_minor)
    }
}

/// The payee's account as the provider reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedAccount {
    /// The provider's account id (opaque).
    pub account_ref: String,
    /// Where the payee manages it.
    pub dashboard_url: Option<String>,
    /// Whether charges can be created on it now.
    pub charges_enabled: bool,
    /// Requirements the provider says are due (neutral strings).
    pub requirements_due: Vec<String>,
    /// Where the payee resolves them.
    pub requirements_url: Option<String>,
    /// Country.
    pub country: Option<String>,
    /// Default currency.
    pub default_currency: Option<Currency>,
    /// True when another platform controls this account (refused at connect).
    pub controlled_elsewhere: bool,
}

/// A started connect session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectStart {
    /// Where to send the payee (the provider's OAuth page, or our fake page).
    pub url: String,
}

/// A started payment-method setup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupStart {
    /// The payer as a customer on Ever's platform account (created when absent).
    pub platform_customer_ref: String,
    /// Opaque setup reference (a SetupIntent id on Stripe).
    pub setup_ref: String,
    /// Secret the hosted page hands to the provider's script (never stored by us).
    pub client_secret: Option<String>,
    /// The provider's publishable key for the hosted page.
    pub publishable_key: Option<String>,
}

/// A payment method saved on Ever's platform customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMethod {
    /// Opaque method reference on the platform customer.
    pub method_ref: String,
    /// Kind.
    pub kind: MethodKind,
    /// Card brand or bank name.
    pub brand: Option<String>,
    /// Last four digits.
    pub last4: Option<String>,
    /// Card expiry month.
    pub exp_month: Option<u8>,
    /// Card expiry year.
    pub exp_year: Option<u16>,
    /// `credit | debit | prepaid | unknown`.
    pub funding: Option<String>,
    /// Issuer country.
    pub country: Option<String>,
}

/// An authorization of a block on the payee's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authorization {
    /// Opaque reference (a PaymentIntent on Stripe).
    pub rail_ref: String,
    /// Amount authorized, minor units.
    pub amount_minor: i64,
    /// When the authorization lapses.
    pub expires_at: Instant,
}

/// The outcome of a capture or a charge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChargeOutcome {
    /// Opaque reference.
    pub rail_ref: String,
    /// Amount taken.
    pub amount_minor: i64,
    /// Application fee collected to Ever's platform balance.
    pub application_fee_minor: i64,
    /// The provider's processing fee, when it reports it synchronously.
    pub rail_cost_minor: Option<i64>,
    /// `succeeded` now, or `pending` (bank debits settle later and report by event).
    pub settled: bool,
}

/// A refund on the payee's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefundOutcome {
    /// Opaque reference.
    pub rail_ref: String,
    /// Amount refunded.
    pub amount_minor: i64,
}

/// The payee's own balance at the provider, as the provider reports it (the mirror).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderBalance {
    /// Available.
    pub available: Money,
    /// Pending.
    pub pending: Money,
}

/// Request to authorize a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizeRequest {
    /// The payee's account.
    pub account_ref: String,
    /// The payer as a customer on the payee's account.
    pub customer_ref: String,
    /// The method cloned onto the payee's account for this block.
    pub method_ref: String,
    /// Amount to authorize.
    pub amount: Money,
    /// The application fee the capture will carry at most.
    pub application_fee_minor: i64,
    /// Namespaced idempotency key (`blk:{flow}:{block}:auth`).
    pub idempotency_key: String,
    /// Statement descriptor / description.
    pub description: String,
    /// Force a 3DS challenge (the first authorization of every new card).
    pub first_use: bool,
}

/// Request to capture an authorization for what accrued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRequest {
    /// The payee's account.
    pub account_ref: String,
    /// The authorization.
    pub rail_ref: String,
    /// Amount to capture (≤ authorized); the remainder is released.
    pub amount_minor: i64,
    /// Application fee for the seconds actually accrued.
    pub application_fee_minor: i64,
    /// Namespaced idempotency key (`blk:{flow}:{block}`).
    pub idempotency_key: String,
}

/// Request for a direct charge (bank debit per window).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChargeRequest {
    /// The payee's account.
    pub account_ref: String,
    /// The payer as a customer on the payee's account.
    pub customer_ref: String,
    /// The cloned method.
    pub method_ref: String,
    /// Amount.
    pub amount: Money,
    /// Application fee.
    pub application_fee_minor: i64,
    /// Namespaced idempotency key (`win:{pair}:{window}`).
    pub idempotency_key: String,
    /// Description.
    pub description: String,
}

/// Request to refund a captured charge on the payee's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefundRequest {
    /// The payee's account.
    pub account_ref: String,
    /// The charge.
    pub rail_ref: String,
    /// Amount.
    pub amount_minor: i64,
    /// Reverse Ever's application fee proportionally (always true on direct pipes).
    pub refund_application_fee: bool,
    /// Idempotency key.
    pub idempotency_key: String,
}

/// Which inbound endpoint a notification arrived on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Endpoint {
    /// Events about Ever's platform account.
    Platform,
    /// Events about connected (payee) accounts.
    Connect,
}

/// A fact a rail reports, mapped to neutral terms (doc 06 §1 `RailEvents`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RailEvent {
    /// A capture or charge succeeded (bank debits: when the debit cleared).
    ChargeSucceeded {
        /// The payee's account.
        account_ref: String,
        /// The charge.
        rail_ref: String,
        /// Amount.
        amount_minor: i64,
        /// Application fee.
        application_fee_minor: i64,
        /// Processing fee borne by the account, when known.
        rail_cost_minor: Option<i64>,
    },
    /// A charge failed or a bank debit was returned.
    ChargeFailed {
        /// The payee's account.
        account_ref: String,
        /// The charge.
        rail_ref: String,
        /// Neutral code.
        code: String,
    },
    /// A refund completed.
    ChargeRefunded {
        /// The payee's account.
        account_ref: String,
        /// The charge.
        rail_ref: String,
        /// Amount refunded.
        amount_minor: i64,
    },
    /// A dispute opened on a direct charge (the payee is merchant of record).
    DisputeOpened {
        /// The payee's account.
        account_ref: String,
        /// The disputed charge.
        charge_rail_ref: String,
        /// The dispute.
        dispute_ref: String,
        /// Amount.
        amount_minor: i64,
        /// Evidence deadline.
        evidence_due: Option<Instant>,
    },
    /// A dispute closed.
    DisputeClosed {
        /// The payee's account.
        account_ref: String,
        /// The dispute.
        dispute_ref: String,
        /// `won | lost | withdrawn`.
        outcome: String,
    },
    /// The payee's account changed standing.
    AccountUpdated {
        /// The account.
        account: ConnectedAccount,
    },
    /// The payee revoked Ever's access to their account.
    AccountDeauthorized {
        /// The account.
        account_ref: String,
    },
    /// The payee's balance changed (refresh the mirror).
    BalanceChanged {
        /// The account.
        account_ref: String,
    },
    /// The payee's own payout was paid by the provider (mirrored read-only).
    PayoutPaid {
        /// The account.
        account_ref: String,
        /// The payout.
        payout_ref: String,
        /// Amount.
        amount_minor: i64,
        /// Currency.
        currency: Currency,
        /// When it arrives.
        arrival: Option<Instant>,
    },
    /// A notification we do not act on.
    Ignored,
}

/// A verified inbound notification: the provider's event id (for dedup) and its neutral facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    /// The provider's event id — deliveries are deduplicated on it.
    pub event_id: String,
    /// Whether it came from live mode.
    pub livemode: bool,
    /// The facts.
    pub events: Vec<RailEvent>,
}

/// The direct-pipe rail: the payee is the merchant on their own provider account.
#[async_trait]
pub trait MerchantPayeeRail: Send + Sync {
    /// The rail id (`stripe`, `fake`).
    fn id(&self) -> &'static str;

    /// Economics per method.
    fn economics(&self, method: MethodKind) -> RailEconomics;

    /// The methods this rail can save and clone.
    fn methods(&self) -> Vec<MethodKind>;

    /// Start the payee's connect flow (OAuth on Stripe). `state` is echoed to the callback.
    async fn connect_start(
        &self,
        state: &str,
        return_url: &str,
        email: Option<&str>,
    ) -> Result<ConnectStart, RailError>;

    /// Finish it: exchange the code; store only the account id and dashboard link.
    async fn connect_finish(&self, code: &str) -> Result<ConnectedAccount, RailError>;

    /// Read the account's standing.
    async fn account(&self, account_ref: &str) -> Result<ConnectedAccount, RailError>;

    /// Revoke Ever's access to the account.
    async fn disconnect(&self, account_ref: &str) -> Result<(), RailError>;

    /// Start saving a payment method on Ever's platform customer (created when `customer_ref` is
    /// `None`). `mandate_text` is recorded verbatim with the method.
    async fn setup_start(
        &self,
        customer_ref: Option<&str>,
        kind: MethodKind,
        email: Option<&str>,
        mandate_text: &str,
        idempotency_key: &str,
    ) -> Result<SetupStart, RailError>;

    /// Finish the setup from what the hosted page returned (`payload` is rail-specific JSON: a
    /// SetupIntent id on Stripe, a test card on the fake rail).
    async fn setup_finish(
        &self,
        setup: &SetupStart,
        payload: &serde_json::Value,
    ) -> Result<SavedMethod, RailError>;

    /// Create (idempotently) the payer as a customer on the payee's account.
    async fn ensure_customer_on_account(
        &self,
        account_ref: &str,
        platform_customer_ref: &str,
        idempotency_key: &str,
    ) -> Result<String, RailError>;

    /// Clone the saved method onto the payee's account (a clone is consumed by one charge).
    async fn clone_method(
        &self,
        account_ref: &str,
        platform_customer_ref: &str,
        method_ref: &str,
        account_customer_ref: &str,
        idempotency_key: &str,
    ) -> Result<String, RailError>;

    /// Authorize a block (cards).
    async fn authorize(&self, req: AuthorizeRequest) -> Result<Authorization, RailError>;

    /// Capture what accrued; the remainder is released.
    async fn capture(&self, req: CaptureRequest) -> Result<ChargeOutcome, RailError>;

    /// Release an authorization unused.
    async fn release(&self, account_ref: &str, rail_ref: &str) -> Result<(), RailError>;

    /// A direct charge (bank debits per window).
    async fn charge(&self, req: ChargeRequest) -> Result<ChargeOutcome, RailError>;

    /// Refund on the payee's account, reversing Ever's application fee.
    async fn refund(&self, req: RefundRequest) -> Result<RefundOutcome, RailError>;

    /// The payee's own balance (the mirror; labelled as the provider's figures).
    async fn balance(
        &self,
        account_ref: &str,
        currency: Currency,
    ) -> Result<ProviderBalance, RailError>;

    /// Verify and map an inbound notification. Synchronous and side-effect free.
    fn verify_notification(
        &self,
        endpoint: Endpoint,
        headers: &[(String, String)],
        body: &[u8],
        now: Instant,
    ) -> Result<Notification, RailError>;
}

/// The usage-meter extension (`rail-polar`): Ever reports seconds; the merchant of record
/// bills and pays on its own cycle.
#[async_trait]
pub trait UsageMeterRail: Send + Sync {
    /// The rail id.
    fn id(&self) -> &'static str;
    /// Report `seconds` of usage for a payer on the payee's organisation, idempotently.
    async fn report_usage(
        &self,
        organisation_ref: &str,
        customer_external_id: &str,
        meter: &str,
        seconds: i64,
        idempotency_key: &str,
    ) -> Result<(), RailError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> RailEconomics {
        RailEconomics {
            method: MethodKind::Card,
            currency: Currency::Usd,
            min_amount_minor: 50,
            fixed_fee_minor: 30,
            proportional_ppm: 29_000,
            fee_cap_minor: None,
            target_fee_share_ppm: 31_500,
            authorization_horizon_ns: Some((4 * 86_400 + 18 * 3_600) * 1_000_000_000),
            reversal_window_ns: 120 * 86_400 * 1_000_000_000,
            request_budget_per_second: 25,
            source: "test".into(),
        }
    }

    #[test]
    fn card_block_floor_is_120_dollars() {
        assert_eq!(card().min_block_minor(), 12_000);
    }

    #[test]
    fn fee_on_a_capture() {
        // $29.06 → 2.9 % + 30¢ = 84.274 + 30 → $1.14 (doc 05 §4.1 example)
        assert_eq!(card().fee_on(2_906), 114);
        // $120.00 → 348 + 30 = $3.78 (doc 08 §3.1 example)
        assert_eq!(card().fee_on(12_000), 378);
    }
}
