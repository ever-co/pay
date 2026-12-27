// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-pipe-api` — the **pipe**: the configured path a flow's money runs through.
//!
//! A flow is the money (rate × time, payer → payee); a pipe is the plumbing. Pipes are
//! configuration rows; their *shapes* are registered by rail plugins. Every setting that implies
//! possession, direction of funds, licence, tax or consumer-law exposure carries a plain-English
//! **compliance note**, and a pipe whose `flags_required` are off is refused (`409
//! pipe_requires_flag`). The licence-shaped behaviours are deployment **flags, all off by default**
//! (doc 11 §1.1); there is no advance flag.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use ever_pay_core::{Currency, EverPayError, Result};

/// Notes catalogue version; bump when any note text changes so stored notes re-render.
pub const NOTES_VERSION: &str = "2026-12-11.1";

/// Who holds money on the pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum HoldingLevel {
    /// Level 0 — every balance is a party's own account at the holder (the default).
    Party,
    /// Level 1 — Ever's balance holds the buffer (flag).
    Platform,
    /// Level 2 — Ever's own accounts (flag).
    Own,
}

impl HoldingLevel {
    /// Wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Party => "party",
            Self::Platform => "platform",
            Self::Own => "own",
        }
    }
    /// Parse.
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "party" => Ok(Self::Party),
            "platform" => Ok(Self::Platform),
            "own" => Ok(Self::Own),
            _ => Err(EverPayError::invalid(
                "holding_level",
                "one of party | platform | own",
            )),
        }
    }
}

/// Which funding policies may run on a pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum FundingMode {
    /// Cards on a direct pipe: authorize the next block on the payee's account, capture what accrued.
    Reserve,
    /// Bank debits on a direct pipe: one direct charge per window.
    Charge,
    /// Balance pipes: a prefunded balance with a runway.
    Prefund,
    /// Balance pipes: charge after the fact; accrual is owed until paid.
    Arrears,
    /// Balance pipes: the payer tops up by hand.
    Manual,
}

impl FundingMode {
    /// Wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reserve => "reserve",
            Self::Charge => "charge",
            Self::Prefund => "prefund",
            Self::Arrears => "arrears",
            Self::Manual => "manual",
        }
    }
    /// Parse.
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "reserve" => Ok(Self::Reserve),
            "charge" => Ok(Self::Charge),
            "prefund" => Ok(Self::Prefund),
            "arrears" => Ok(Self::Arrears),
            "manual" => Ok(Self::Manual),
            _ => Err(EverPayError::invalid(
                "funding_modes",
                format!("unknown funding mode `{s}`"),
            )),
        }
    }
}

/// Who pays the provider's processing cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RailCostPayer {
    /// The payee, as merchant (the default on `stripe_direct`).
    Payee,
    /// The payer: the charge is grossed up (a surcharge; rules apply).
    Payer,
    /// The platform absorbs it.
    Platform,
}

impl RailCostPayer {
    /// Wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Payee => "payee",
            Self::Payer => "payer",
            Self::Platform => "platform",
        }
    }
    /// Parse.
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "payee" => Ok(Self::Payee),
            "payer" => Ok(Self::Payer),
            "platform" => Ok(Self::Platform),
            _ => Err(EverPayError::invalid(
                "rail_cost_payer",
                "one of payee | payer | platform",
            )),
        }
    }
}

/// Who releases money from the payee's account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayoutControl {
    /// The provider's own schedule runs the payee's account; nothing is held back.
    RailSchedule,
    /// Ever triggers payouts from a manual-payout account (flag `EVER_TRIGGERED_PAYOUTS`).
    EverTriggered,
}

impl PayoutControl {
    /// Wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RailSchedule => "rail_schedule",
            Self::EverTriggered => "ever_triggered",
        }
    }
    /// Parse.
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "rail_schedule" => Ok(Self::RailSchedule),
            "ever_triggered" => Ok(Self::EverTriggered),
            _ => Err(EverPayError::invalid(
                "payout_control",
                "one of rail_schedule | ever_triggered",
            )),
        }
    }
}

/// Where currency conversion happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FxPoint {
    /// On the settlement transfer (Level 0).
    Transfer,
    /// At payout (Level 1).
    Payout,
}

impl FxPoint {
    /// Wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transfer => "transfer",
            Self::Payout => "payout",
        }
    }
    /// Parse.
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "transfer" => Ok(Self::Transfer),
            "payout" => Ok(Self::Payout),
            _ => Err(EverPayError::invalid(
                "fx_point",
                "one of transfer | payout",
            )),
        }
    }
}

/// How card-funded money is released on balance pipes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleasePolicy {
    /// Released by trust tier, before finality at Ever's risk, marked `released_at_risk`.
    TieredAtRisk,
    /// Released only at the rail's finality.
    FinalityWait,
}

impl ReleasePolicy {
    /// Wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TieredAtRisk => "tiered_at_risk",
            Self::FinalityWait => "finality_wait",
        }
    }
    /// Parse.
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "tiered_at_risk" => Ok(Self::TieredAtRisk),
            "finality_wait" => Ok(Self::FinalityWait),
            _ => Err(EverPayError::invalid(
                "release_policy",
                "one of tiered_at_risk | finality_wait",
            )),
        }
    }
}

/// The licence-shaped deployment flags (doc 11 §1.1). **All off by default**; a flag that is on
/// prints the holder at boot. There is no advance flag and there never will be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Flag {
    /// Prefunded balances, runway and settlement windows.
    BalancePipes,
    /// Ever triggers payouts from a manual-payout account.
    EverTriggeredPayouts,
    /// Payers prepay into Ever's own balance (Level 1).
    PrepayToEver,
    /// Rolling reserves on payees.
    PayeeReserves,
    /// Schedules with `nothing_until` cliffs into `pending`.
    CliffsPending,
    /// Release gated by an evaluator's acceptance.
    EvaluatorRelease,
    /// Escrow-shaped holds.
    Escrow,
    /// Withholding custody for a filer.
    WithholdFiler,
    /// W-2 payroll through a partner.
    W2Payroll,
    /// Ever's own accounts (alias of `EVER_PAY_HOLDING=own`).
    OwnAccounts,
    /// Digital-dollar balances held for parties.
    DigitalDollarCustody,
}

impl Flag {
    /// Every flag.
    pub const ALL: &'static [Self] = &[
        Self::BalancePipes,
        Self::EverTriggeredPayouts,
        Self::PrepayToEver,
        Self::PayeeReserves,
        Self::CliffsPending,
        Self::EvaluatorRelease,
        Self::Escrow,
        Self::WithholdFiler,
        Self::W2Payroll,
        Self::OwnAccounts,
        Self::DigitalDollarCustody,
    ];

    /// The flag's name (`BALANCE_PIPES`); the environment variable is `EVER_PAY_` + this.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::BalancePipes => "BALANCE_PIPES",
            Self::EverTriggeredPayouts => "EVER_TRIGGERED_PAYOUTS",
            Self::PrepayToEver => "PREPAY_TO_EVER",
            Self::PayeeReserves => "PAYEE_RESERVES",
            Self::CliffsPending => "CLIFFS_PENDING",
            Self::EvaluatorRelease => "EVALUATOR_RELEASE",
            Self::Escrow => "ESCROW",
            Self::WithholdFiler => "WITHHOLD_FILER",
            Self::W2Payroll => "W2_PAYROLL",
            Self::OwnAccounts => "OWN_ACCOUNTS",
            Self::DigitalDollarCustody => "DIGITAL_DOLLAR_CUSTODY",
        }
    }

    /// What turning the flag on means, printed at boot when it is on.
    #[must_use]
    pub const fn obligation(self) -> &'static str {
        match self {
            Self::BalancePipes => {
                "payer money waits in a cash balance on the operator's provider account between settlement windows; needs the provider's approval and a legal review for your jurisdictions"
            }
            Self::EverTriggeredPayouts => {
                "the operator directs when money leaves payees' accounts; prompt-payment and money-transmission rules apply"
            }
            Self::PrepayToEver => {
                "payers prepay into the operator's own balance; the operator holds customer money (licence-shaped)"
            }
            Self::PayeeReserves => {
                "a share of payee earnings is held back as a reserve; state prompt-payment laws limit this for individuals"
            }
            Self::CliffsPending => {
                "earnings wait in pending until a cliff date; not for individual freelancers in NY, CA, IL or NYC"
            }
            Self::EvaluatorRelease => {
                "money is released only when an evaluator accepts the work; escrow-like"
            }
            Self::Escrow => {
                "money is held for a third party until a condition is met; escrow licences may apply"
            }
            Self::WithholdFiler => {
                "the operator withholds tax for a filer and holds it until deposit"
            }
            Self::W2Payroll => {
                "wages to employees through a payroll partner; the partner files and pays"
            }
            Self::OwnAccounts => {
                "the operator runs its own accounts (Level 2); full licensing required"
            }
            Self::DigitalDollarCustody => "the operator holds digital-dollar balances for parties",
        }
    }

    /// Parse a flag name (with or without the `EVER_PAY_` prefix).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.strip_prefix("EVER_PAY_").unwrap_or(s);
        Self::ALL.iter().copied().find(|f| f.name() == s)
    }
}

/// The deployment's view of the flags: what is on. Built from the environment at boot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Flags {
    on: BTreeMap<Flag, bool>,
}

impl Flags {
    /// All off (the default).
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Read `EVER_PAY_<FLAG>=1|true|on` for every flag through `get`.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let mut on = BTreeMap::new();
        for f in Flag::ALL {
            let v = get(&format!("EVER_PAY_{}", f.name())).unwrap_or_default();
            if matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes") {
                on.insert(*f, true);
            }
        }
        Self { on }
    }

    /// Turn a flag on (tests, per-account narrowing never widens).
    #[must_use]
    pub fn with(mut self, f: Flag) -> Self {
        self.on.insert(f, true);
        self
    }

    /// Whether a flag is on.
    #[must_use]
    pub fn is_on(&self, f: Flag) -> bool {
        self.on.get(&f).copied().unwrap_or(false)
    }

    /// The flags that are on.
    #[must_use]
    pub fn enabled(&self) -> Vec<Flag> {
        self.on
            .iter()
            .filter(|(_, v)| **v)
            .map(|(k, _)| *k)
            .collect()
    }

    /// `{ "BALANCE_PIPES": false, … }` for `/v1/meta`.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        for f in Flag::ALL {
            m.insert(
                f.name().to_string(),
                serde_json::Value::Bool(self.is_on(*f)),
            );
        }
        serde_json::Value::Object(m)
    }
}

/// Direct pipes (the payee is the merchant) or balance pipes (a prefunded balance; not built yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipeClass {
    /// Money goes payer → the payee's own provider account; nothing rests with Ever.
    Direct,
    /// A prefunded balance, a runway, settlement windows.
    Balance,
}

/// A funding shape a rail plugin registers (doc 08 §2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FundingShape {
    /// `stripe_direct`, `polar_usage`, `stripe_cash_balance`, …
    pub id: String,
    /// Direct or balance.
    pub class: PipeClass,
    /// The rail that funds it.
    pub rail: String,
    /// The funding modes it allows.
    pub modes: Vec<FundingMode>,
    /// Flags that must be on before a flow may use it.
    pub flags_required: Vec<Flag>,
    /// Whether the build implements its money path (shapes not built yet are registered with their
    /// notes but refuse flows).
    pub implemented: bool,
    /// The plain-English note for this shape.
    pub note: String,
}

/// Every shape of doc 08 §2, as the rails register them. `rail-stripe` registers the Stripe
/// shapes, `rail-polar` `polar_usage`, the others are notes-only until they are built.
#[must_use]
pub fn builtin_shapes() -> Vec<FundingShape> {
    let direct = |id: &str, rail: &str, modes: Vec<FundingMode>, note: &str| FundingShape {
        id: id.into(),
        class: PipeClass::Direct,
        rail: rail.into(),
        modes,
        flags_required: vec![],
        implemented: true,
        note: note.into(),
    };
    let balance = |id: &str, rail: &str, flags: Vec<Flag>, note: &str| FundingShape {
        id: id.into(),
        class: PipeClass::Balance,
        rail: rail.into(),
        modes: vec![
            FundingMode::Prefund,
            FundingMode::Arrears,
            FundingMode::Manual,
        ],
        flags_required: flags,
        implemented: false,
        note: note.into(),
    };
    vec![
        direct(
            "stripe_direct",
            "stripe",
            vec![FundingMode::Reserve, FundingMode::Charge],
            "The payee is the merchant on their own Stripe account. The payer's saved card or bank account is charged on the payee's account for the seconds worked; Ever's fee is taken as an application fee. Ever holds no money: it instructs charges and possesses no funds.",
        ),
        direct(
            "polar_usage",
            "polar",
            vec![FundingMode::Charge],
            "The payee is a Polar seller. Ever reports the seconds to Polar's usage meter; Polar, as merchant of record, bills the payer on its own cycle and pays the payee out (manual payouts, a 7-day settlement delay, reserves up to 120 days). Software, API and agent payees only: Polar's acceptable-use policy excludes human services.",
        ),
        balance(
            "stripe_cash_balance",
            "stripe",
            vec![Flag::BalancePipes],
            "The payer prefunds a cash balance held as a customer balance on the operator's Stripe account; each settlement window it transits the operator's platform balance once into the payee's own connected account. Needs Stripe's approval and a legal review for your jurisdictions.",
        ),
        balance(
            "stripe_card_reserve",
            "stripe",
            vec![Flag::BalancePipes],
            "Card money is charged on the operator's platform account and settled to payees in windows; the operator is the merchant for those charges.",
        ),
        balance(
            "stripe_connected_payer_debit",
            "stripe",
            vec![Flag::BalancePipes],
            "The payer is a connected account of its own and its balance is debited each window into the payee's account.",
        ),
        balance(
            "moov_wallet",
            "moov",
            vec![Flag::BalancePipes],
            "Each party has its own Moov balance; money moves balance to balance each window. Needs Moov's written confirmation of its licensing position.",
        ),
        balance(
            "arrears_destination_charge",
            "stripe",
            vec![Flag::BalancePipes],
            "The payer is charged after the fact by a destination charge; accrual is owed, never available, until the charge succeeds.",
        ),
        balance(
            "platform_prepay",
            "stripe",
            vec![Flag::BalancePipes, Flag::PrepayToEver],
            "Payers prepay into the operator's own balance (Level 1). The operator holds customer money; licence-shaped.",
        ),
        balance(
            "own_account",
            "own",
            vec![Flag::BalancePipes, Flag::OwnAccounts],
            "The operator runs its own accounts (Level 2). Full money-transmission licensing required.",
        ),
        balance(
            "digital_dollar",
            "usdc",
            vec![Flag::BalancePipes, Flag::DigitalDollarCustody],
            "Balances in digital dollars on a rail; custody by a licensed provider.",
        ),
    ]
}

/// The settings of a pipe (doc 14 §2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipeSettings {
    /// Who holds money.
    pub holding_level: HoldingLevel,
    /// The funding shape id.
    pub funding_shape: String,
    /// The funding rail id.
    pub funding_rail: String,
    /// The payout rail id.
    pub payout_rail: String,
    /// Allowed funding modes.
    pub funding_modes: Vec<FundingMode>,
    /// Who pays the provider's processing cost.
    pub rail_cost_payer: RailCostPayer,
    /// Who releases payouts.
    pub payout_control: PayoutControl,
    /// Where FX happens.
    pub fx_point: FxPoint,
    /// Release policy (balance pipes).
    pub release_policy: ReleasePolicy,
    /// Cooling hours by payee tier (`ever_triggered` only).
    pub cooling_hours: Option<serde_json::Value>,
    /// The free payout schedule (`ever_triggered` only), an ISO duration.
    pub free_payout_schedule: Option<String>,
    /// The pipe's currency.
    pub currency: Currency,
}

impl PipeSettings {
    /// The hosted default: `stripe_direct` (doc 08 §2).
    #[must_use]
    pub fn stripe_direct() -> Self {
        Self {
            holding_level: HoldingLevel::Party,
            funding_shape: "stripe_direct".into(),
            funding_rail: "stripe".into(),
            payout_rail: "stripe".into(),
            funding_modes: vec![FundingMode::Reserve, FundingMode::Charge],
            rail_cost_payer: RailCostPayer::Payee,
            payout_control: PayoutControl::RailSchedule,
            fx_point: FxPoint::Transfer,
            release_policy: ReleasePolicy::TieredAtRisk,
            cooling_hours: None,
            free_payout_schedule: None,
            currency: Currency::Usd,
        }
    }

    /// The same shape on the sandbox rail: identical settings, `rail = fake`.
    #[must_use]
    pub fn fake_direct() -> Self {
        Self {
            funding_rail: "fake".into(),
            payout_rail: "fake".into(),
            ..Self::stripe_direct()
        }
    }
}

/// One plain-English note about one setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComplianceNote {
    /// The setting the note explains.
    pub setting: String,
    /// Its value.
    pub value: String,
    /// The note.
    pub text: String,
    /// Flags this value needs.
    pub flags_required: Vec<String>,
}

fn note(setting: &str, value: &str, text: &str, flags: &[Flag]) -> ComplianceNote {
    ComplianceNote {
        setting: setting.into(),
        value: value.into(),
        text: text.into(),
        flags_required: flags.iter().map(|f| f.name().to_string()).collect(),
    }
}

/// The result of checking a pipe's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipeCheck {
    /// One note per setting.
    pub notes: Vec<ComplianceNote>,
    /// Every flag the settings need.
    pub flags_required: Vec<Flag>,
    /// The shape's class.
    pub class: PipeClass,
    /// Whether the build implements this shape's money path.
    pub implemented: bool,
}

/// Validate settings against the registered shapes and render one note per setting (the notes
/// catalogue, versioned by [`NOTES_VERSION`]).
pub fn check(settings: &PipeSettings, shapes: &[FundingShape]) -> Result<PipeCheck> {
    let shape = shapes
        .iter()
        .find(|s| s.id == settings.funding_shape)
        .ok_or_else(|| {
            EverPayError::invalid(
                "funding_shape",
                format!(
                    "no rail registers the funding shape `{}`",
                    settings.funding_shape
                ),
            )
        })?;
    if settings.funding_modes.is_empty() {
        return Err(EverPayError::invalid(
            "funding_modes",
            "a pipe needs at least one funding mode",
        ));
    }
    for m in &settings.funding_modes {
        if !shape.modes.contains(m) {
            return Err(EverPayError::invalid(
                "funding_modes",
                format!("`{}` is not a funding mode of `{}`", m.as_str(), shape.id),
            ));
        }
    }
    let mut flags: Vec<Flag> = shape.flags_required.clone();
    let mut notes = vec![note(
        "funding_shape",
        &shape.id,
        &shape.note,
        &shape.flags_required,
    )];

    let holding_note = match settings.holding_level {
        HoldingLevel::Party => note(
            "holding_level",
            "party",
            "Level 0: every balance is a party's own account at the holder. Ever never holds money on this setting.",
            &[],
        ),
        HoldingLevel::Platform => {
            flags.push(Flag::PrepayToEver);
            note(
                "holding_level",
                "platform",
                "Level 1: the operator's balance holds money between the payer and the payee. Licence-shaped: off by default; needs a legal review for your jurisdictions and any required licences.",
                &[Flag::PrepayToEver],
            )
        }
        HoldingLevel::Own => {
            flags.push(Flag::OwnAccounts);
            note(
                "holding_level",
                "own",
                "Level 2: the operator's own accounts. Full licensing required.",
                &[Flag::OwnAccounts],
            )
        }
    };
    notes.push(holding_note);

    for m in &settings.funding_modes {
        let text = match m {
            FundingMode::Reserve => {
                "Cards: a block of time is authorized on the payer's card before it runs, and only the time worked is captured at the block's end; the rest of the authorization is released. A failed authorization pauses the flow at once."
            }
            FundingMode::Charge => {
                "Bank debits: one debit per window for the time worked. A US bank debit can be returned for up to 60 days; a returned debit pauses the pair's flows and the amount is owed again."
            }
            FundingMode::Prefund => {
                "The payer funds a balance ahead of time; flows pause at the exact instant it runs out. Nobody is paid before the payer has paid."
            }
            FundingMode::Arrears => {
                "The payer is charged after the time is worked; until the charge succeeds the amount is owed, never available to the payee."
            }
            FundingMode::Manual => {
                "The payer tops up by hand; flows pause when the balance runs out."
            }
        };
        notes.push(note("funding_modes", m.as_str(), text, &[]));
    }

    notes.push(match settings.rail_cost_payer {
        RailCostPayer::Payee => note(
            "rail_cost_payer",
            "payee",
            "The provider's processing fee is the payee's, as merchant; it is shown as a separate line, never folded into Ever's fee.",
            &[],
        ),
        RailCostPayer::Payer => note(
            "rail_cost_payer",
            "payer",
            "The payer pays the provider's processing fee as a surcharge on top of the time worked. Surcharging is credit cards only, is restricted in some US states and needs 30 days' notice to the card acquirer.",
            &[],
        ),
        RailCostPayer::Platform => note("rail_cost_payer", "platform", "The platform absorbs the provider's processing fee.", &[]),
    });

    notes.push(match settings.payout_control {
        PayoutControl::RailSchedule => note(
            "payout_control",
            "rail_schedule",
            "The payee's own provider schedule pays them out (daily, weekly or monthly, and the provider's instant payouts); Ever creates no payouts and holds nothing back.",
            &[],
        ),
        PayoutControl::EverTriggered => {
            if shape.class == PipeClass::Direct {
                return Err(EverPayError::invalid(
                    "payout_control",
                    "a direct pipe cannot use ever_triggered: a platform cannot create payouts on the payee's own account",
                ));
            }
            flags.push(Flag::EverTriggeredPayouts);
            note(
                "payout_control",
                "ever_triggered",
                "Ever directs release from your account: the connected account is on manual payouts that Ever triggers, which enables cadences, minimums, holds and cooling.",
                &[Flag::EverTriggeredPayouts],
            )
        }
    });

    notes.push(match settings.fx_point {
        FxPoint::Transfer => note("fx_point", "transfer", "One currency per flow; any conversion happens once, on the settlement transfer, at the rail's locked quote.", &[]),
        FxPoint::Payout => note("fx_point", "payout", "Conversion happens at payout from the operator's balance (Level 1).", &[]),
    });

    if shape.class == PipeClass::Balance {
        notes.push(match settings.release_policy {
            ReleasePolicy::TieredAtRisk => note(
                "release_policy",
                "tiered_at_risk",
                "Card money is released to payees by trust tier, before finality at the operator's risk, and marked released at risk; it is never clawed back from the payee.",
                &[],
            ),
            ReleasePolicy::FinalityWait => note("release_policy", "finality_wait", "Money is released to payees only when the rail says it can no longer be reversed.", &[]),
        });
    }

    if !settings.currency.launch_allowed() {
        return Err(EverPayError::invalid(
            "currency",
            "USD is the only currency available",
        ));
    }

    flags.sort();
    flags.dedup();
    Ok(PipeCheck {
        notes,
        flags_required: flags,
        class: shape.class,
        implemented: shape.implemented,
    })
}

/// Refuse a pipe whose flags are off (`409 pipe_requires_flag`, with the flag and its obligation).
pub fn require_flags(check: &PipeCheck, flags: &Flags) -> Result<()> {
    for f in &check.flags_required {
        if !flags.is_on(*f) {
            return Err(EverPayError::conflict_with(
                "pipe_requires_flag",
                format!(
                    "this pipe needs the deployment flag EVER_PAY_{} which is off",
                    f.name()
                ),
                serde_json::json!({ "flag": f.name(), "obligation": f.obligation() }),
            ));
        }
    }
    if !check.implemented {
        return Err(EverPayError::conflict(
            "pipe_not_available",
            "this funding shape is documented and flagged but its money path is not built yet",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_pipe_has_one_note_per_setting_and_no_flags() -> Result<()> {
        let c = check(&PipeSettings::stripe_direct(), &builtin_shapes())?;
        assert!(c.flags_required.is_empty());
        assert!(
            c.notes
                .iter()
                .any(|n| n.text.contains("Ever holds no money"))
        );
        for s in [
            "funding_shape",
            "holding_level",
            "funding_modes",
            "rail_cost_payer",
            "payout_control",
            "fx_point",
        ] {
            assert!(
                c.notes.iter().any(|n| n.setting == s),
                "missing note for {s}"
            );
        }
        require_flags(&c, &Flags::none())?;
        Ok(())
    }

    #[test]
    fn cash_balance_needs_its_flag_known_dirty_control() -> Result<()> {
        let mut s = PipeSettings::stripe_direct();
        s.funding_shape = "stripe_cash_balance".into();
        s.funding_modes = vec![FundingMode::Prefund];
        let c = check(&s, &builtin_shapes())?;
        assert!(c.flags_required.contains(&Flag::BalancePipes));
        let err = require_flags(&c, &Flags::none()).err();
        assert_eq!(
            err.map(|e| e.slug().to_string()).as_deref(),
            Some("pipe_requires_flag")
        );
        // with the flag on it is still refused: the money path is not built yet
        let err = require_flags(&c, &Flags::none().with(Flag::BalancePipes)).err();
        assert_eq!(
            err.map(|e| e.slug().to_string()).as_deref(),
            Some("pipe_not_available")
        );
        Ok(())
    }

    #[test]
    fn ever_triggered_is_refused_on_direct_and_flagged_on_balance() -> Result<()> {
        let mut s = PipeSettings::stripe_direct();
        s.payout_control = PayoutControl::EverTriggered;
        assert!(check(&s, &builtin_shapes()).is_err());
        s.funding_shape = "stripe_cash_balance".into();
        s.funding_modes = vec![FundingMode::Prefund];
        let c = check(&s, &builtin_shapes())?;
        assert!(
            c.notes
                .iter()
                .any(|n| n.text.contains("Ever directs release from your account"))
        );
        assert!(c.flags_required.contains(&Flag::EverTriggeredPayouts));
        Ok(())
    }

    #[test]
    fn no_note_mentions_a_percentage() -> Result<()> {
        for shape in builtin_shapes() {
            assert!(!shape.note.contains('%'));
        }
        for f in Flag::ALL {
            assert!(!f.obligation().contains('%'));
        }
        Ok(())
    }

    #[test]
    fn flags_default_off_and_parse_from_env() {
        let none = Flags::from_lookup(|_| None);
        assert!(Flag::ALL.iter().all(|f| !none.is_on(*f)));
        let on = Flags::from_lookup(|k| (k == "EVER_PAY_BALANCE_PIPES").then(|| "1".to_string()));
        assert!(on.is_on(Flag::BalancePipes));
        assert!(!on.is_on(Flag::PrepayToEver));
    }
}
