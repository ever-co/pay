// SPDX-License-Identifier: Apache-2.0
//! The client's error: an RFC 9457 problem from the API (with its stable `slug`), or a failure
//! before an answer arrived.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Result alias.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// An RFC 9457 problem document as the API sends it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    /// `https://pay-app.ever.co/errors/<slug>`.
    #[serde(rename = "type", default)]
    pub type_url: String,
    /// The slug in words.
    #[serde(default)]
    pub title: String,
    /// HTTP status.
    #[serde(default)]
    pub status: u16,
    /// Human-readable reason.
    #[serde(default)]
    pub detail: String,
    /// The stable machine name, e.g. `payee_not_connected`.
    #[serde(default)]
    pub slug: String,
    /// The parameter at fault (422).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    /// The fields that say what fixes it (`connect_session_url`, `approval`, `confirmation_url`, …).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Problem {
    /// A string field of the problem's extra members.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&str> {
        self.extra.get(name).and_then(Value::as_str)
    }

    /// A problem for an answer that was not a problem document.
    #[must_use]
    pub fn from_status(status: u16, body: &str) -> Self {
        let slug = if status >= 500 {
            "internal_error".to_string()
        } else {
            format!("http_{status}")
        };
        Self {
            type_url: format!("https://pay-app.ever.co/errors/{slug}"),
            title: slug.replace('_', " "),
            status,
            detail: body.chars().take(500).collect(),
            slug,
            param: None,
            extra: Map::new(),
        }
    }
}

/// Every failure the client reports.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The API answered with a problem document.
    #[error("{} ({}): {}", .0.slug, .0.status, .0.detail)]
    Api(Box<Problem>),
    /// The request never got an answer.
    #[error("connection error: {0}")]
    Connection(String),
    /// An answer that did not decode into the expected type.
    #[error("could not decode the answer: {0}")]
    Decode(String),
    /// A webhook signature did not verify.
    #[error("webhook signature: {0}")]
    Webhook(String),
    /// The client was configured wrongly (no key, a bad URL).
    #[error("{0}")]
    Config(String),
}

impl Error {
    /// The problem, when the API answered with one.
    #[must_use]
    pub fn problem(&self) -> Option<&Problem> {
        match self {
            Self::Api(p) => Some(p),
            _ => None,
        }
    }

    /// The stable slug (`connection_error`, `decode_error`, … for local failures).
    #[must_use]
    pub fn slug(&self) -> &str {
        match self {
            Self::Api(p) => &p.slug,
            Self::Connection(_) => "connection_error",
            Self::Decode(_) => "decode_error",
            Self::Webhook(_) => "webhook_signature_invalid",
            Self::Config(_) => "client_config",
        }
    }

    /// HTTP status, when there was an answer.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        self.problem().map(|p| p.status)
    }

    /// `403 confirmation_required`: a mandate cap was hit and a person must approve.
    #[must_use]
    pub fn is_confirmation_required(&self) -> bool {
        self.slug() == "confirmation_required"
    }

    /// The approval id of a `confirmation_required` problem.
    #[must_use]
    pub fn approval(&self) -> Option<&str> {
        self.problem().and_then(|p| p.field("approval"))
    }

    /// Where the person approves, for a `confirmation_required` problem.
    #[must_use]
    pub fn confirmation_url(&self) -> Option<&str> {
        self.problem().and_then(|p| p.field("confirmation_url"))
    }

    /// Whether the call may be retried with the same idempotency key.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Api(p) => p.status == 429 || (p.status >= 500 && p.status != 501),
            Self::Connection(_) => true,
            _ => false,
        }
    }
}
