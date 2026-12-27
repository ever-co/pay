// SPDX-License-Identifier: Apache-2.0
//! Events: `object.verb_in_past_tense`, thin by default (doc 08 §4). Two documented exceptions to
//! the naming rule are documented in doc 08 §4 (`payer.runway_low`, `reconciliation.break`); spec 005
//! names two more (`payer.payment_method_expiring`, `dispute.evidence_due`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::instant::Instant;

/// Every event type the platform emits. The naming rule is a test over this list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EventType {
    /// A pipe was created.
    #[serde(rename = "pipe.created")]
    PipeCreated,
    /// A pipe's settings changed (applies to flows opened afterwards).
    #[serde(rename = "pipe.updated")]
    PipeUpdated,
    /// A payer was created.
    #[serde(rename = "payer.created")]
    PayerCreated,
    /// A payer saved a payment method on the platform customer.
    #[serde(rename = "payer.payment_method_saved")]
    PayerPaymentMethodSaved,
    /// A payer removed a payment method.
    #[serde(rename = "payer.payment_method_removed")]
    PayerPaymentMethodRemoved,
    /// A saved card expires within 30 days.
    #[serde(rename = "payer.payment_method_expiring")]
    PayerPaymentMethodExpiring,
    /// A payee was created.
    #[serde(rename = "payee.created")]
    PayeeCreated,
    /// A payee connected their own provider account.
    #[serde(rename = "payee.connected")]
    PayeeConnected,
    /// The provider reported requirements the payee must complete.
    #[serde(rename = "payee.restricted")]
    PayeeRestricted,
    /// A payee disconnected (or revoked access at the provider).
    #[serde(rename = "payee.disconnected")]
    PayeeDisconnected,
    /// A flow opened.
    #[serde(rename = "flow.opened")]
    FlowOpened,
    /// A flow paused (by request or by a gate).
    #[serde(rename = "flow.paused")]
    FlowPaused,
    /// A flow resumed.
    #[serde(rename = "flow.resumed")]
    FlowResumed,
    /// A flow's rate changed.
    #[serde(rename = "flow.rate_changed")]
    FlowRateChanged,
    /// A checkpoint booked accrual into the ledger.
    #[serde(rename = "flow.checkpointed")]
    FlowCheckpointed,
    /// A flow closed.
    #[serde(rename = "flow.closed")]
    FlowClosed,
    /// A card block was authorized on the payee's account.
    #[serde(rename = "charge.authorized")]
    ChargeAuthorized,
    /// A charge or capture succeeded.
    #[serde(rename = "charge.succeeded")]
    ChargeSucceeded,
    /// A charge, capture or authorization failed.
    #[serde(rename = "charge.failed")]
    ChargeFailed,
    /// A charge was refunded.
    #[serde(rename = "charge.refunded")]
    ChargeRefunded,
    /// A dispute opened on a direct charge.
    #[serde(rename = "dispute.opened")]
    DisputeOpened,
    /// A dispute's evidence is due.
    #[serde(rename = "dispute.evidence_due")]
    DisputeEvidenceDue,
    /// A dispute closed.
    #[serde(rename = "dispute.closed")]
    DisputeClosed,
    /// A payee's payout at the provider was mirrored.
    #[serde(rename = "payout.mirrored")]
    PayoutMirrored,
    /// A mandate was created.
    #[serde(rename = "mandate.created")]
    MandateCreated,
    /// A mandate was revoked.
    #[serde(rename = "mandate.revoked")]
    MandateRevoked,
    /// An approval was requested above a mandate's confirmation threshold.
    #[serde(rename = "approval.requested")]
    ApprovalRequested,
    /// An approval was granted.
    #[serde(rename = "approval.approved")]
    ApprovalApproved,
    /// A test clock advanced.
    #[serde(rename = "test_clock.advanced")]
    TestClockAdvanced,
    /// Balance pipes: runway fell under the policy's mark (documented exception).
    #[serde(rename = "payer.runway_low")]
    PayerRunwayLow,
    /// The ledger and a rail disagree (documented exception).
    #[serde(rename = "reconciliation.break")]
    ReconciliationBreak,
}

impl EventType {
    /// Every event type, for the naming-rule test, the AsyncAPI document and `enabled_events`.
    pub const ALL: &'static [Self] = &[
        Self::PipeCreated,
        Self::PipeUpdated,
        Self::PayerCreated,
        Self::PayerPaymentMethodSaved,
        Self::PayerPaymentMethodRemoved,
        Self::PayerPaymentMethodExpiring,
        Self::PayeeCreated,
        Self::PayeeConnected,
        Self::PayeeRestricted,
        Self::PayeeDisconnected,
        Self::FlowOpened,
        Self::FlowPaused,
        Self::FlowResumed,
        Self::FlowRateChanged,
        Self::FlowCheckpointed,
        Self::FlowClosed,
        Self::ChargeAuthorized,
        Self::ChargeSucceeded,
        Self::ChargeFailed,
        Self::ChargeRefunded,
        Self::DisputeOpened,
        Self::DisputeEvidenceDue,
        Self::DisputeClosed,
        Self::PayoutMirrored,
        Self::MandateCreated,
        Self::MandateRevoked,
        Self::ApprovalRequested,
        Self::ApprovalApproved,
        Self::TestClockAdvanced,
        Self::PayerRunwayLow,
        Self::ReconciliationBreak,
    ];

    /// The wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PipeCreated => "pipe.created",
            Self::PipeUpdated => "pipe.updated",
            Self::PayerCreated => "payer.created",
            Self::PayerPaymentMethodSaved => "payer.payment_method_saved",
            Self::PayerPaymentMethodRemoved => "payer.payment_method_removed",
            Self::PayerPaymentMethodExpiring => "payer.payment_method_expiring",
            Self::PayeeCreated => "payee.created",
            Self::PayeeConnected => "payee.connected",
            Self::PayeeRestricted => "payee.restricted",
            Self::PayeeDisconnected => "payee.disconnected",
            Self::FlowOpened => "flow.opened",
            Self::FlowPaused => "flow.paused",
            Self::FlowResumed => "flow.resumed",
            Self::FlowRateChanged => "flow.rate_changed",
            Self::FlowCheckpointed => "flow.checkpointed",
            Self::FlowClosed => "flow.closed",
            Self::ChargeAuthorized => "charge.authorized",
            Self::ChargeSucceeded => "charge.succeeded",
            Self::ChargeFailed => "charge.failed",
            Self::ChargeRefunded => "charge.refunded",
            Self::DisputeOpened => "dispute.opened",
            Self::DisputeEvidenceDue => "dispute.evidence_due",
            Self::DisputeClosed => "dispute.closed",
            Self::PayoutMirrored => "payout.mirrored",
            Self::MandateCreated => "mandate.created",
            Self::MandateRevoked => "mandate.revoked",
            Self::ApprovalRequested => "approval.requested",
            Self::ApprovalApproved => "approval.approved",
            Self::TestClockAdvanced => "test_clock.advanced",
            Self::PayerRunwayLow => "payer.runway_low",
            Self::ReconciliationBreak => "reconciliation.break",
        }
    }

    /// Parse a wire name.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|e| e.as_str() == s)
    }
}

/// The envelope an event travels in, from the outbox to SSE and webhooks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    /// `evt_` id (uuid form).
    pub id: Uuid,
    /// The event type.
    pub event_type: EventType,
    /// The tenant.
    pub account_id: Uuid,
    /// Live or test.
    pub livemode: bool,
    /// The object the event is about (`flow`, `payee`, …).
    pub related_type: String,
    /// Its id (uuid form).
    pub related_id: Uuid,
    /// The object as the API renders it after the change (snapshot opt-in for webhooks; always
    /// present on the internal bus so the public projection can redact it).
    pub data: Value,
    /// When the fact happened.
    pub created: Instant,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naming_rule_holds_with_two_exceptions() {
        let exceptions = [
            "payer.runway_low",
            "reconciliation.break",
            "payer.payment_method_expiring",
            "dispute.evidence_due",
        ];
        for e in EventType::ALL {
            let name = e.as_str();
            assert_eq!(EventType::parse(name), Some(*e));
            if exceptions.contains(&name) {
                continue;
            }
            let verb = name.rsplit(['.', '_']).next().unwrap_or("");
            assert!(
                verb.ends_with("ed"),
                "event `{name}` does not end in a past-tense verb"
            );
        }
    }
}
