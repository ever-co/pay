// SPDX-License-Identifier: Apache-2.0
//! The wire types of the MVP surface (`specs/004-api-and-developer-surface/contracts/mvp-surface.md`;
//! the committed OpenAPI document wins where they disagree). Amounts are decimal strings in major
//! units, never floats; fees are rates (`per_second`, `per_hour`) and no type has a percentage.
//! Every object keeps the members this crate does not name in `extra`, so a newer server never
//! breaks an older client.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// Members of an object this version of the client does not name.
pub type Extra = Map<String, Value>;

/// `{"amount":"29.06","currency":"USD","minor":2906}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Money {
    /// Decimal string in major units.
    pub amount: String,
    /// ISO 4217 code.
    pub currency: String,
    /// The same amount in minor units, when the API includes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minor: Option<i64>,
}

impl Money {
    /// An amount for a request.
    #[must_use]
    pub fn new(amount: impl Into<String>, currency: impl Into<String>) -> Self {
        Self {
            amount: amount.into(),
            currency: currency.into(),
            minor: None,
        }
    }
}

/// An amount with an instant (`accrued`, `charged`, `settled` on a flow).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AmountAsOf {
    /// Decimal string in major units.
    pub amount: String,
    /// ISO 4217 code.
    pub currency: String,
    /// `accrued.as_of`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    /// `charged.through` / `settled.through`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<String>,
}

/// A rate in a request: `{"amount":"120.00","currency":"USD","per":"hour"}`. `per` is `second`,
/// `minute`, `hour`, `day` or `week` — never `month`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateInput {
    /// Decimal string in major units.
    pub amount: String,
    /// ISO 4217 code.
    pub currency: String,
    /// The unit.
    pub per: String,
}

impl RateInput {
    /// `RateInput::per_hour("120.00", "USD")`.
    #[must_use]
    pub fn per_hour(amount: impl Into<String>, currency: impl Into<String>) -> Self {
        Self {
            amount: amount.into(),
            currency: currency.into(),
            per: "hour".into(),
        }
    }
}

/// The exact rational in nanominor per nanosecond.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RateExact {
    /// Numerator (a decimal string).
    #[serde(deserialize_with = "string_or_number")]
    pub num: String,
    /// Denominator (a decimal string).
    #[serde(deserialize_with = "string_or_number")]
    pub den: String,
}

/// A rate in a response: the request echo plus `rate_exact`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    /// Decimal string in major units.
    pub amount: String,
    /// ISO 4217 code.
    pub currency: String,
    /// The unit.
    pub per: String,
    /// The exact rational.
    pub rate_exact: RateExact,
}

/// A fee that is a rate. Never a percentage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FeeRate {
    /// The amount per second, e.g. `"0.000167"`.
    pub per_second: String,
    /// The amount per hour, e.g. `"0.60"`.
    pub per_hour: String,
    /// ISO 4217 code.
    pub currency: String,
    /// The exact rational.
    pub rate_exact: RateExact,
    /// Who receives it (application fees and surcharges).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// A fee rate in a request: a rate, plus who receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeeRateInput {
    /// Decimal string in major units.
    pub amount: String,
    /// ISO 4217 code.
    pub currency: String,
    /// The unit.
    pub per: String,
    /// Who receives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// The provider's processing cost, quoted per event and paid by one party.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RailFee {
    /// `card_block_capture`, `bank_debit_window`.
    pub event: String,
    /// Decimal string.
    pub amount: String,
    /// ISO 4217 code.
    pub currency: String,
    /// `payee`, `payer` or `platform`.
    pub paid_by: String,
    /// What the number is.
    #[serde(default)]
    pub note: String,
}

/// Every fee of a flow or a quote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Fees {
    /// Ever's per-second fee.
    pub ever: FeeRate,
    /// The integrator's application fee, a rate.
    #[serde(default)]
    pub application: Option<FeeRate>,
    /// The payer-side surcharge, a rate.
    #[serde(default)]
    pub surcharge: Option<FeeRate>,
    /// The provider's processing cost lines.
    #[serde(default)]
    pub rail: Vec<RailFee>,
}

/// A cursor list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct List<T> {
    /// The items.
    pub data: Vec<T>,
    /// Whether another page exists.
    #[serde(default)]
    pub has_more: bool,
    /// The cursor of the next page.
    #[serde(default)]
    pub next_cursor: Option<String>,
    /// Everything else (`object`).
    #[serde(flatten)]
    pub extra: Extra,
}

/// One plain-English note about one pipe setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ComplianceNote {
    /// The setting.
    pub setting: String,
    /// Its value.
    pub value: String,
    /// The note.
    pub text: String,
    /// The flags the value needs.
    #[serde(default)]
    pub flags_required: Vec<String>,
}

/// A pipe: the configured path a flow's money runs through.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pipe {
    /// `pipe_…`.
    pub id: String,
    /// Name.
    #[serde(default)]
    pub name: String,
    /// `party`, `platform` or `own`.
    #[serde(default)]
    pub holding_level: String,
    /// `stripe_direct`, `polar_usage`, …
    #[serde(default)]
    pub funding_shape: String,
    /// Funding rail id.
    #[serde(default)]
    pub funding_rail: String,
    /// Payout rail id.
    #[serde(default)]
    pub payout_rail: String,
    /// `reserve`, `charge`, …
    #[serde(default)]
    pub funding_modes: Vec<String>,
    /// Who pays the provider's processing cost.
    #[serde(default)]
    pub rail_cost_payer: String,
    /// Who releases payouts.
    #[serde(default)]
    pub payout_control: String,
    /// Currency.
    #[serde(default)]
    pub currency: String,
    /// Deployment flags this pipe needs.
    #[serde(default)]
    pub flags_required: Vec<String>,
    /// Whether flows may use it now.
    #[serde(default)]
    pub usable: bool,
    /// Whether it is the account's default.
    #[serde(default)]
    pub default: bool,
    /// One note per setting.
    #[serde(default)]
    pub compliance_notes: Vec<ComplianceNote>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// The payee's own provider account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PayeeConnect {
    /// `stripe`, `fake`, …
    #[serde(default)]
    pub provider: Option<String>,
    /// The connected account id.
    #[serde(default)]
    pub account_id: Option<String>,
    /// `needs_connect`, `connected`, `needs_attention`, `disconnected`.
    #[serde(default)]
    pub status: String,
    /// The payee's own dashboard at the provider.
    #[serde(default)]
    pub dashboard_url: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A payee: the party paid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Payee {
    /// `pye_…`.
    pub id: String,
    /// Name.
    pub name: String,
    /// Email.
    #[serde(default)]
    pub email: Option<String>,
    /// Your id for them.
    #[serde(default)]
    pub external_id: Option<String>,
    /// Country.
    #[serde(default)]
    pub country: Option<String>,
    /// `human`, `software`, `agent_operator`.
    #[serde(default)]
    pub kind: Option<String>,
    /// Their provider account.
    #[serde(default)]
    pub connect: PayeeConnect,
    /// `can_receive`, `needs_connect`, `needs_attention`, `restricted`.
    #[serde(default)]
    pub standing: String,
    /// Test or live.
    #[serde(default)]
    pub livemode: bool,
    /// Metadata.
    #[serde(default)]
    pub metadata: Value,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A saved card or US bank account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaymentMethod {
    /// `pm_…`.
    pub id: String,
    /// `card` or `us_bank_account`.
    pub kind: String,
    /// Card brand or bank name.
    #[serde(default)]
    pub brand: Option<String>,
    /// Last four digits.
    #[serde(default)]
    pub last4: Option<String>,
    /// `active` or `removed`.
    #[serde(default)]
    pub status: String,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// The next charge a payer or a flow will see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NextCharge {
    /// When.
    pub at: String,
    /// Up to how much.
    pub amount: Money,
    /// `capture` or `charge`.
    pub kind: String,
    /// The flow (payer summaries).
    #[serde(default)]
    pub flow: Option<String>,
    /// The reservation a capture draws on.
    #[serde(default)]
    pub reservation: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A payer's charge summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PayerCharges {
    /// The next charge.
    #[serde(default)]
    pub next: Option<NextCharge>,
    /// Charged today.
    #[serde(default)]
    pub today: Money,
    /// Charged this week.
    #[serde(default)]
    pub this_week: Money,
}

/// A payer: the party paying.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Payer {
    /// `pyr_…`.
    pub id: String,
    /// Name.
    pub name: String,
    /// Email.
    #[serde(default)]
    pub email: Option<String>,
    /// Your id for them.
    #[serde(default)]
    pub external_id: Option<String>,
    /// The pipe their flows use by default.
    #[serde(default)]
    pub default_pipe: Option<String>,
    /// Saved methods.
    #[serde(default)]
    pub payment_methods: Vec<PaymentMethod>,
    /// Charge summary.
    #[serde(default)]
    pub charges: PayerCharges,
    /// The test clock they live on.
    #[serde(default)]
    pub test_clock: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// The sync (doc 04 §9): the ticker's only input, and the SSE `sync` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sync {
    /// `flow_…`.
    pub flow: String,
    /// Major units booked through `settled_through`.
    pub settled: String,
    /// Nanominor residue (a decimal string; a number is accepted).
    #[serde(deserialize_with = "string_or_number")]
    pub residue_nano: String,
    /// The open segment's rate.
    pub rate: RateExact,
    /// ISO 4217 code.
    pub currency: String,
    /// `accruing`, `paused`, `closed`.
    pub state: String,
    /// The last checkpoint's instant.
    pub settled_through: String,
    /// The earliest instant the flow stops accruing if nothing else happens.
    #[serde(default)]
    pub stops_at: Option<String>,
    /// The server's clock when the sync was made.
    pub server_now: String,
    /// Why it is paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_reason: Option<String>,
}

/// A flow: money moving from a payer to a payee at a rate while time passes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    /// `flow_…`.
    pub id: String,
    /// The payer.
    pub payer: String,
    /// The payee.
    pub payee: String,
    /// The pipe.
    pub pipe: String,
    /// The mandate it runs under.
    #[serde(default)]
    pub mandate: Option<String>,
    /// `scheduled`, `active`, `paused`, `frozen`, `closed`.
    pub status: String,
    /// Why it is paused.
    #[serde(default)]
    pub paused_reason: Option<String>,
    /// The rate.
    pub rate: Rate,
    /// `{"kind":"clock"}` or `{"kind":"heartbeat","lease":"PT60S"}`.
    #[serde(default)]
    pub time_source: Value,
    /// When it starts accruing.
    #[serde(default)]
    pub starts_at: Option<String>,
    /// When it stops.
    #[serde(default)]
    pub ends_at: Option<String>,
    /// The most it can ever accrue.
    #[serde(default)]
    pub cap: Option<Money>,
    /// Accrued so far (as of the read).
    pub accrued: AmountAsOf,
    /// Charged so far.
    pub charged: AmountAsOf,
    /// The next charge.
    #[serde(default)]
    pub next_charge: Option<NextCharge>,
    /// Fees.
    pub fees: Fees,
    /// The ticker input.
    pub sync: Sync,
    /// Your reference.
    #[serde(default)]
    pub reference: Option<String>,
    /// When it closed.
    #[serde(default)]
    pub closed_at: Option<String>,
    /// Test or live.
    #[serde(default)]
    pub livemode: bool,
    /// Echoed on create.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// The block of time a charge covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Block {
    /// From.
    #[serde(default)]
    pub from: Option<String>,
    /// Through.
    #[serde(default)]
    pub through: Option<String>,
}

/// Why a charge failed and what fixes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChargeFailure {
    /// Rail-neutral code.
    pub code: String,
    /// Where the payer fixes it.
    #[serde(default)]
    pub next_action_url: Option<String>,
}

/// An authorize, capture, charge or refund Ever instructed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Charge {
    /// `chg_…`.
    pub id: String,
    /// The flow.
    #[serde(default)]
    pub flow: Option<String>,
    /// The payer.
    pub payer: String,
    /// The payee.
    pub payee: String,
    /// `authorize`, `capture`, `charge`, `refund`.
    pub kind: String,
    /// Amount.
    pub amount: Money,
    /// The application fee collected on it (Ever's fee plus any integrator fee).
    pub application_fee: Money,
    /// The provider's processing cost, when reported.
    #[serde(default)]
    pub rail_cost: Option<Money>,
    /// `pending`, `succeeded`, `failed`, `canceled`.
    pub status: String,
    /// The provider's reference.
    #[serde(default)]
    pub provider_ref: Option<String>,
    /// The block it covers.
    #[serde(default)]
    pub block: Block,
    /// Why it failed.
    #[serde(default)]
    pub failure: Option<ChargeFailure>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A refund.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Refund {
    /// `rf_…`.
    pub id: String,
    /// The charge refunded.
    pub charge: String,
    /// Amount.
    pub amount: Money,
    /// Status.
    pub status: String,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// The fee legs of a checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CheckpointFees {
    /// Ever's fee.
    pub ever: Money,
    /// The application fee.
    pub application: Money,
    /// The payer-side surcharge.
    pub surcharge: Money,
}

/// A checkpoint: what a flow accrued between two instants, booked to the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// `chk_…`.
    pub id: String,
    /// The flow.
    pub flow: String,
    /// Through.
    pub through: String,
    /// Gross.
    pub gross: Money,
    /// Fee legs.
    pub fees: CheckpointFees,
    /// Net to the payee.
    pub net: Money,
    /// The charge it rode on.
    #[serde(default)]
    pub charge: Option<String>,
    /// `close`, `block_end`, …
    #[serde(default)]
    pub reason: String,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `POST /v1/flows/quote`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowQuote {
    /// The rate.
    pub rate: Rate,
    /// The pipe.
    pub pipe: String,
    /// Fees per second and per hour.
    pub fees: Fees,
    /// The pipe's notes.
    #[serde(default)]
    pub compliance_notes: Vec<ComplianceNote>,
    /// Everything else (`first_charge`, `funding`).
    #[serde(flatten)]
    pub extra: Extra,
}

/// A connect or setup session (the response of the create calls).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostedSessionLink {
    /// `cs_…`.
    pub id: String,
    /// `connect_session` or `setup_session`.
    pub object: String,
    /// Where to send the party.
    pub url: String,
    /// `stripe` or `fake`.
    pub rail: String,
    /// Expiry.
    pub expires_at: String,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A hosted session as its public page reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostedSession {
    /// `cs_…`.
    pub id: String,
    /// `connect` or `save_method`.
    pub kind: String,
    /// `open`, `complete`, `expired`.
    pub status: String,
    /// The rail.
    pub rail: String,
    /// The ACH or card mandate text shown verbatim.
    #[serde(default)]
    pub mandate_text: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `GET /v1/payees/{id}/balance` on a direct pipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PayeeBalance {
    /// Earned through now.
    pub earned: Money,
    /// Billed to payers so far.
    pub charged: Money,
    /// The payee's own provider balance, mirrored.
    #[serde(default)]
    pub provider_balance: Option<Value>,
    /// The current total earning rate.
    #[serde(default)]
    pub earning_rate: Option<FeeRate>,
    /// One sync per running flow, for the ticker.
    #[serde(default)]
    pub live: Vec<Sync>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A mandate: bounded standing permission over a payer's money.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mandate {
    /// `mnd_…`.
    pub id: String,
    /// The payer.
    pub payer: String,
    /// Everything else (caps, expiry, grantee).
    #[serde(flatten)]
    pub extra: Extra,
}

/// An approval a person grants when a call is above a mandate's threshold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Approval {
    /// `apr_…`.
    pub id: String,
    /// The mandate.
    #[serde(default)]
    pub mandate: Option<String>,
    /// The one-time value, returned once by `approve`.
    #[serde(default)]
    pub approval_token: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// An API key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiKey {
    /// `key_…`.
    pub id: String,
    /// `secret`, `restricted`, `publishable`.
    pub kind: String,
    /// Whether it is an agent key (restricted, bound to a mandate).
    #[serde(default)]
    pub agent: bool,
    /// The mandate an agent key is bound to.
    #[serde(default)]
    pub mandate: Option<String>,
    /// Shown once, on create and roll.
    #[serde(default)]
    pub secret: Option<String>,
    /// `rk_test_…abcd`.
    #[serde(default)]
    pub redacted: String,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A thin event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// `evt_…`.
    pub id: String,
    /// `flow.paused`, …
    #[serde(rename = "type")]
    pub event_type: String,
    /// When.
    #[serde(default)]
    pub created: Option<String>,
    /// Test or live.
    #[serde(default)]
    pub livemode: bool,
    /// The object the event is about.
    #[serde(default)]
    pub related_object: Option<Value>,
    /// The snapshot, when present.
    #[serde(default)]
    pub data: Option<Value>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A webhook endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebhookEndpoint {
    /// `we_…`.
    pub id: String,
    /// Where deliveries go.
    pub url: String,
    /// `enabled` or `disabled`.
    #[serde(default)]
    pub status: String,
    /// `["*"]` or a list of types.
    #[serde(default)]
    pub enabled_events: Vec<String>,
    /// Shown once, on create and rotate.
    #[serde(default)]
    pub secret: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A test clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestClock {
    /// `tc_…`.
    pub id: String,
    /// The clock's time.
    pub frozen_time: String,
    /// `ready`, `advancing`, …
    #[serde(default)]
    pub status: String,
    /// Name.
    #[serde(default)]
    pub name: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Extra,
}

// ── requests ──────────────────────────────────────────────────────────────────────────────────

/// `POST /v1/payees`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CreatePayee {
    /// Name (required).
    pub name: String,
    /// Email.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Your id for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    /// Country (ISO 3166 alpha-2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// `human` (default), `software`, `agent_operator`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

/// `POST /v1/payers`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CreatePayer {
    /// Name (required).
    pub name: String,
    /// Email.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Your id for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    /// Country.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// The pipe their flows use by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_pipe: Option<String>,
    /// Test mode: the clock they live on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test_clock: Option<String>,
    /// Metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

/// The time source of a flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TimeSource {
    /// Wall-clock time (the default).
    Clock,
    /// A lease the caller keeps alive with heartbeats.
    Heartbeat {
        /// ISO 8601 duration, 15 s to 1 h (default `PT60S`).
        #[serde(skip_serializing_if = "Option::is_none")]
        lease: Option<String>,
        /// The longest one session may run (1 h to 7 d).
        #[serde(skip_serializing_if = "Option::is_none")]
        max_session: Option<String>,
    },
}

/// Application fee and payer-side surcharge, both rates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeesInput {
    /// The integrator's application fee, a rate taken from the payee's side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub application: Option<FeeRateInput>,
    /// A rate charged to the payer on top of the flow's rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surcharge: Option<FeeRateInput>,
}

/// `POST /v1/flows` and `POST /v1/flows/quote`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenFlow {
    /// The payer.
    pub payer: String,
    /// The payee.
    pub payee: String,
    /// The rate.
    pub rate: RateInput,
    /// The pipe (default: the payer's, else the account's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pipe: Option<String>,
    /// The most it can ever accrue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cap: Option<Money>,
    /// A scheduled start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<String>,
    /// The end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<String>,
    /// The time source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_source: Option<TimeSource>,
    /// Fee rates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fees: Option<FeesInput>,
    /// Funding preferences (`payment_method`, `reservation`, `block`, `window`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub funding: Option<Value>,
    /// The mandate to run under.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mandate: Option<String>,
    /// Your reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Refuse the open while another unclosed flow has the same `reference`
    /// (`409 flow_reference_in_use`, naming that flow).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_reference: Option<bool>,
    /// Metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

impl OpenFlow {
    /// A flow from `payer` to `payee` at `rate`, every other field defaulted.
    #[must_use]
    pub fn new(payer: impl Into<String>, payee: impl Into<String>, rate: RateInput) -> Self {
        Self {
            payer: payer.into(),
            payee: payee.into(),
            rate,
            pipe: None,
            cap: None,
            starts_at: None,
            ends_at: None,
            time_source: None,
            fees: None,
            funding: None,
            mandate: None,
            reference: None,
            unique_reference: None,
            metadata: None,
        }
    }
}

fn string_or_number<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    match Value::deserialize(d)? {
        Value::String(s) => Ok(s),
        Value::Number(n) => Ok(n.to_string()),
        other => Err(serde::de::Error::custom(format!(
            "expected a string or a number, got {other}"
        ))),
    }
}
