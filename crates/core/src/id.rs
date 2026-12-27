// SPDX-License-Identifier: Apache-2.0
//! Ids are ULIDs stored as `uuid` and exposed with a type prefix: `flow_01JBX…` (doc 08 §1).

use serde::{Deserialize, Serialize};
use std::fmt;
use ulid::Ulid;
use uuid::Uuid;

use crate::error::{EverPayError, Result};

/// What an id names; decides its prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdKind {
    /// `acct_`
    Account,
    /// `pyr_`
    Payer,
    /// `pye_`
    Payee,
    /// `agt_`
    Agent,
    /// `pipe_`
    Pipe,
    /// `flow_`
    Flow,
    /// `seg_`
    Segment,
    /// `chk_`
    Checkpoint,
    /// `rcp_`
    Receipt,
    /// `chg_`
    Charge,
    /// `pm_`
    PaymentMethod,
    /// `rsv_`
    Reservation,
    /// `po_`
    Payout,
    /// `rf_`
    Refund,
    /// `dsp_`
    Dispute,
    /// `mnd_`
    Mandate,
    /// `apr_`
    Approval,
    /// `evt_`
    Event,
    /// `we_`
    WebhookEndpoint,
    /// `tc_`
    TestClock,
    /// `rec_`
    ReconciliationCase,
    /// `key_`
    ApiKey,
    /// `stm_`
    Statement,
    /// `ent_`
    Entitlement,
    /// `led_` — a ledger entry (internal; exposed on checkpoints)
    LedgerEntry,
    /// `job_` — internal
    Job,
    /// `cs_` — a hosted session (connect / save a payment method)
    Session,
}

impl IdKind {
    /// The wire prefix without the underscore.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Account => "acct",
            Self::Payer => "pyr",
            Self::Payee => "pye",
            Self::Agent => "agt",
            Self::Pipe => "pipe",
            Self::Flow => "flow",
            Self::Segment => "seg",
            Self::Checkpoint => "chk",
            Self::Receipt => "rcp",
            Self::Charge => "chg",
            Self::PaymentMethod => "pm",
            Self::Reservation => "rsv",
            Self::Payout => "po",
            Self::Refund => "rf",
            Self::Dispute => "dsp",
            Self::Mandate => "mnd",
            Self::Approval => "apr",
            Self::Event => "evt",
            Self::WebhookEndpoint => "we",
            Self::TestClock => "tc",
            Self::ReconciliationCase => "rec",
            Self::ApiKey => "key",
            Self::Statement => "stm",
            Self::Entitlement => "ent",
            Self::LedgerEntry => "led",
            Self::Job => "job",
            Self::Session => "cs",
        }
    }
}

/// A 128-bit id (a ULID held as a `Uuid` for Postgres).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id(pub Uuid);

impl Id {
    /// From a ULID.
    #[must_use]
    pub fn from_ulid(u: Ulid) -> Self {
        Self(Uuid::from(u))
    }

    /// The raw uuid.
    #[must_use]
    pub const fn uuid(self) -> Uuid {
        self.0
    }

    /// The prefixed wire form: `flow_01JBX…`.
    #[must_use]
    pub fn display(self, kind: IdKind) -> String {
        format!("{}_{}", kind.prefix(), Ulid::from(self.0))
    }

    /// Parse a prefixed id, refusing the wrong prefix.
    pub fn parse(kind: IdKind, s: &str) -> Result<Self> {
        let want = kind.prefix();
        let Some((prefix, body)) = s.split_once('_') else {
            return Err(EverPayError::invalid(
                want,
                format!("`{s}` is not a {want}_ id"),
            ));
        };
        if prefix != want {
            return Err(EverPayError::invalid(
                want,
                format!("`{s}` is not a {want}_ id"),
            ));
        }
        let u = Ulid::from_string(body)
            .map_err(|_| EverPayError::invalid(want, format!("`{s}` is not a {want}_ id")))?;
        Ok(Self::from_ulid(u))
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Ulid::from(self.0))
    }
}

/// Format a raw uuid with a prefix (convenience for row structs).
#[must_use]
pub fn pfx(kind: IdKind, u: Uuid) -> String {
    Id(u).display(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixed_round_trip() -> Result<()> {
        let id = Id::from_ulid(Ulid::new());
        let s = id.display(IdKind::Flow);
        assert!(s.starts_with("flow_"));
        assert_eq!(Id::parse(IdKind::Flow, &s)?, id);
        assert!(Id::parse(IdKind::Payer, &s).is_err());
        Ok(())
    }
}
