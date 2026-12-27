// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-notify-api` — the notification delivery seam. Notifications are **event-driven only**
//! (charge made or failed, flow paused or resumed, rate changed, connect problem — doc 10 §2); no
//! engagement notification exists, and no template proposes a money movement.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// One notification to one party.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// Recipient e-mail.
    pub to: String,
    /// The event type that caused it (`charge.failed`).
    pub event_type: String,
    /// Subject line.
    pub subject: String,
    /// Plain-text body.
    pub body: String,
}

/// Delivers notices (e-mail, SMS, chat).
#[async_trait]
pub trait Notifier: Send + Sync {
    /// Its id.
    fn id(&self) -> &'static str;
    /// Deliver; errors are retried by the caller.
    async fn send(&self, notice: &Notice) -> Result<(), String>;
}

/// Words a notice must never contain (anti-gamification guardrails, doc 10 §2.1): no engagement
/// prompts, no proposals to move money. The template review lint uses this list.
pub const BANNED_NOTICE_PHRASES: &[&str] = &[
    "you've earned",
    "cash out now",
    "withdraw now",
    "streak",
    "congratulations",
    "🎉",
];

/// Refuse a notice text that breaks the guardrails.
pub fn lint(text: &str) -> Result<(), String> {
    let lower = text.to_lowercase();
    for p in BANNED_NOTICE_PHRASES {
        if lower.contains(p) {
            return Err(format!("notice text contains the banned phrase `{p}`"));
        }
    }
    if text.contains('%') {
        return Err(
            "notice text shows a percentage; fees are amounts per second or per hour".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn engagement_templates_fail_review() {
        assert!(super::lint("You've earned $120 today!").is_err());
        assert!(super::lint("Your charge of $120.00 to Acme failed. The flow is paused.").is_ok());
    }
}
