// SPDX-License-Identifier: Apache-2.0
//! The one error type of the domain. Every variant maps to an RFC 9457 problem with a stable slug
//! (doc 08 §1): `409` for a refusal a party's state explains, `403 confirmation_required` for a
//! mandate cap, `422` for a request that can never be valid, `404` for an object the caller cannot
//! see. `402` is reserved for the payment challenge and is never produced here.

use serde_json::Value;
use thiserror::Error;

/// How [`EverPayError::Internal`] details start for a database that is briefly unavailable (a
/// pool timeout, a lost connection, a serialization failure or deadlock): the same request may
/// succeed when sent again.
pub const TRANSIENT_DATABASE: &str = "database (transient): ";

/// Result alias for the domain.
pub type Result<T, E = EverPayError> = std::result::Result<T, E>;

/// A domain error. `slug` is the stable machine name; `extra` carries the fields that tell the
/// caller *what fixes it* (a connect url, a setup-session url, the flag a pipe needs).
#[derive(Debug, Error, Clone)]
pub enum EverPayError {
    /// 422: the request can never be valid as sent.
    #[error("{detail}")]
    Invalid {
        /// The parameter at fault.
        param: String,
        /// Human-readable reason.
        detail: String,
    },
    /// 409: a party's state refuses the action; `extra` says what fixes it.
    #[error("{detail}")]
    Conflict {
        /// Stable slug, e.g. `payee_not_connected`.
        slug: String,
        /// Human-readable reason.
        detail: String,
        /// Fields merged into the problem document.
        extra: Value,
    },
    /// 403 `confirmation_required`: a mandate cap was hit and a human must approve.
    #[error("{detail}")]
    ConfirmationRequired {
        /// Human-readable reason.
        detail: String,
        /// `approval` id and `confirmation_url`.
        extra: Value,
    },
    /// 401: no or bad credentials.
    #[error("{0}")]
    Unauthenticated(String),
    /// 403: authenticated but not allowed.
    #[error("{0}")]
    Forbidden(String),
    /// 404: no such object for this caller (never 403, which would leak existence).
    #[error("no such {0}")]
    NotFound(&'static str),
    /// 502: a rail answered with an error the caller can retry.
    #[error("rail error: {0}")]
    Rail(String),
    /// Arithmetic refused (overflow, mixed currencies). Never a wrap.
    #[error("arithmetic refused: {0}")]
    Arithmetic(&'static str),
    /// 500: everything else. The detail is logged, never shown.
    #[error("internal error: {0}")]
    Internal(String),
}

impl EverPayError {
    /// A `422` with the parameter named.
    pub fn invalid(param: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::Invalid {
            param: param.into(),
            detail: detail.into(),
        }
    }

    /// A `409` with no extra fields.
    pub fn conflict(slug: &str, detail: impl Into<String>) -> Self {
        Self::Conflict {
            slug: slug.to_string(),
            detail: detail.into(),
            extra: Value::Null,
        }
    }

    /// A `409` carrying the fields that fix it.
    pub fn conflict_with(slug: &str, detail: impl Into<String>, extra: Value) -> Self {
        Self::Conflict {
            slug: slug.to_string(),
            detail: detail.into(),
            extra,
        }
    }

    /// A refusal that says "not now", not "no": the caller may send the same request again, so an
    /// `Idempotency-Key` must not keep this answer.
    pub fn is_retry_later(&self) -> bool {
        match self {
            Self::ConfirmationRequired { .. } => true,
            Self::Conflict { slug, .. } => {
                matches!(slug.as_str(), "refund_in_progress" | "refund_pending")
            }
            _ => false,
        }
    }

    /// Whether an `Idempotency-Key` keeps this answer. A "not now" refusal is not kept, nor is a
    /// refusal of a reused key: kept under the reusing request's body, it would lock the key's
    /// own request out of its answer for the key's whole life.
    pub fn is_kept_under_idempotency_key(&self) -> bool {
        !self.is_retry_later() && self.slug() != "idempotency_key_reused"
    }

    /// Whether this is a database that was briefly unavailable ([`TRANSIENT_DATABASE`]).
    pub fn is_transient_database(&self) -> bool {
        matches!(self, Self::Internal(m) if m.starts_with(TRANSIENT_DATABASE))
    }

    /// An internal error from anything displayable.
    pub fn internal(e: impl std::fmt::Display) -> Self {
        Self::Internal(e.to_string())
    }

    /// The stable slug of the problem document.
    #[must_use]
    pub fn slug(&self) -> &str {
        match self {
            Self::Invalid { .. } => "invalid_request",
            Self::Conflict { slug, .. } => slug,
            Self::ConfirmationRequired { .. } => "confirmation_required",
            Self::Unauthenticated(_) => "unauthenticated",
            Self::Forbidden(_) => "forbidden",
            Self::NotFound(_) => "not_found",
            Self::Rail(_) => "rail_error",
            Self::Arithmetic(_) => "arithmetic_refused",
            Self::Internal(_) => "internal_error",
        }
    }

    /// The HTTP status this error is served with.
    #[must_use]
    pub const fn status(&self) -> u16 {
        match self {
            Self::Invalid { .. } | Self::Arithmetic(_) => 422,
            Self::Conflict { .. } => 409,
            Self::ConfirmationRequired { .. } | Self::Forbidden(_) => 403,
            Self::Unauthenticated(_) => 401,
            Self::NotFound(_) => 404,
            Self::Rail(_) => 502,
            Self::Internal(_) => 500,
        }
    }
}
