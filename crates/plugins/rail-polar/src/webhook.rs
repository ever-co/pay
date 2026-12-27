// SPDX-License-Identifier: Apache-2.0
//! Inbound Polar notifications, verified per **Standard Webhooks** (standardwebhooks.com), which
//! Polar uses for secrets generated on or after 2026-09-08 (spec 013 plan).
//!
//! ```text
//! webhook-id:        msg_…
//! webhook-timestamp: <unix seconds>
//! webhook-signature: v1,<base64> [v1,<base64> …]       (space-separated; any match accepts)
//! signed content  =  "<webhook-id>.<webhook-timestamp>.<raw body>"
//! key             =  base64-decode(secret without "whsec_")      (Standard Webhooks secrets)
//!                 =  the secret's own bytes                       (older "Polar HMAC" secrets)
//! ```
//!
//! The tolerance is five minutes either way. The compare is `Mac::verify_slice` (constant time).
//! Pure: no I/O and no clock of its own.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use hmac::{Hmac, Mac as _};
use serde_json::Value;
use sha2::Sha256;

use ever_pay_core::Instant;
use ever_pay_rail_api::RailError;

/// How far a delivery's timestamp may sit from `now`.
pub const TOLERANCE_SECONDS: i64 = 300;

const NS_PER_S: i64 = 1_000_000_000;

type HmacSha256 = Hmac<Sha256>;

/// A verified Polar delivery: its id (deliveries are deduplicated on it), its type and its data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolarWebhook {
    /// `webhook-id` — the dedup key.
    pub id: String,
    /// The event type (`order.paid`, `customer.state_changed`, …).
    pub event_type: String,
    /// When Polar signed it, unix seconds.
    pub timestamp: i64,
    /// The payload's `data`.
    pub data: Value,
}

fn key_bytes(secret: &str) -> Result<Vec<u8>, RailError> {
    match secret.strip_prefix("whsec_") {
        Some(b64) => B64.decode(b64).map_err(|_| {
            RailError::NotConfigured(
                "the Polar webhook secret is not valid base64 after `whsec_`".into(),
            )
        }),
        None => Ok(secret.as_bytes().to_vec()),
    }
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Verify and parse a delivery.
///
/// # Errors
/// [`RailError::Invalid`] naming the failed check (never quoting a signature or the body);
/// [`RailError::NotConfigured`] for an unusable secret.
pub fn verify(
    secret: &str,
    headers: &[(String, String)],
    body: &[u8],
    now: Instant,
) -> Result<PolarWebhook, RailError> {
    let refuse = |why: &str| RailError::Invalid(format!("Polar notification refused: {why}"));
    let id = header(headers, "webhook-id").ok_or_else(|| refuse("no webhook-id header"))?;
    let ts_text = header(headers, "webhook-timestamp")
        .ok_or_else(|| refuse("no webhook-timestamp header"))?;
    let signatures = header(headers, "webhook-signature")
        .ok_or_else(|| refuse("no webhook-signature header"))?;
    let timestamp: i64 = ts_text
        .trim()
        .parse()
        .map_err(|_| refuse("webhook-timestamp is not a number"))?;
    let skew = now
        .ns()
        .div_euclid(NS_PER_S)
        .saturating_sub(timestamp)
        .saturating_abs();
    if skew > TOLERANCE_SECONDS {
        return Err(refuse(&format!(
            "timestamp is {skew}s from now (tolerance {TOLERANCE_SECONDS}s)"
        )));
    }
    let key = key_bytes(secret)?;
    let candidates: Vec<Vec<u8>> = signatures
        .split_whitespace()
        .filter_map(|s| s.strip_prefix("v1,"))
        .filter_map(|b64| B64.decode(b64).ok())
        .collect();
    if candidates.is_empty() {
        return Err(refuse("webhook-signature has no v1 signature"));
    }
    let accepted = candidates.iter().any(|candidate| {
        let Ok(mut mac) = HmacSha256::new_from_slice(&key) else {
            return false;
        };
        mac.update(id.as_bytes());
        mac.update(b".");
        mac.update(ts_text.trim().as_bytes());
        mac.update(b".");
        mac.update(body);
        mac.verify_slice(candidate).is_ok()
    });
    if !accepted {
        return Err(refuse("no signature matches this body"));
    }
    let payload: Value =
        serde_json::from_slice(body).map_err(|e| refuse(&format!("body is not JSON: {e}")))?;
    let event_type = payload
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| refuse("no event type"))?
        .to_owned();
    Ok(PolarWebhook {
        id: id.to_owned(),
        event_type,
        timestamp,
        data: payload.get("data").cloned().unwrap_or(Value::Null),
    })
}

/// The `webhook-signature` value for a body — for tests that deliver real-shaped events.
#[must_use]
pub fn sign_for_test(secret: &str, id: &str, timestamp: i64, body: &[u8]) -> String {
    let key = key_bytes(secret).unwrap_or_else(|_| secret.as_bytes().to_vec());
    let mut mac = HmacSha256::new_from_slice(&key)
        .unwrap_or_else(|_| unreachable!("HMAC accepts a key of any length"));
    mac.update(id.as_bytes());
    mac.update(b".");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("v1,{}", B64.encode(mac.finalize().into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The secret of the Standard Webhooks specification's own example.
    const SECRET: &str = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
    const T: i64 = 1_793_455_200;

    /// The specification's published test vector: a known answer, not our own round trip.
    #[test]
    fn the_standard_webhooks_test_vector() {
        let body = br#"{"test": 2432232314}"#;
        assert_eq!(
            sign_for_test(SECRET, "msg_p5jXN8AQM9LWM0D4loKWxJek", 1_614_265_330, body),
            "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE="
        );
    }

    fn now(secs: i64) -> Instant {
        Instant::from_ns(secs * NS_PER_S)
    }

    fn headers(id: &str, ts: i64, sig: &str) -> Vec<(String, String)> {
        vec![
            ("Webhook-Id".into(), id.into()),
            ("webhook-timestamp".into(), ts.to_string()),
            ("webhook-signature".into(), sig.into()),
        ]
    }

    fn body() -> Vec<u8> {
        let path = format!("{}/fixtures/order.paid.json", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("fixture {path}: {e}"))
    }

    #[test]
    fn a_good_delivery_verifies_and_parses() -> Result<(), RailError> {
        let b = body();
        let sig = sign_for_test(SECRET, "msg_1", T, &b);
        let w = verify(SECRET, &headers("msg_1", T, &sig), &b, now(T + 5))?;
        assert_eq!(w.id, "msg_1");
        assert_eq!(w.event_type, "order.paid");
        assert_eq!(w.data["customer"]["external_id"], "payer_01");
        Ok(())
    }

    #[test]
    fn tampering_is_refused() {
        let b = body();
        let sig = sign_for_test(SECRET, "msg_1", T, &b);
        let mut tampered = b.clone();
        if let Some(byte) = tampered.iter_mut().find(|c| c.is_ascii_digit()) {
            *byte = if *byte == b'9' { b'1' } else { b'9' };
        }
        assert!(
            verify(SECRET, &headers("msg_1", T, &sig), &tampered, now(T)).is_err(),
            "tampered body"
        );
        assert!(
            verify(SECRET, &headers("msg_2", T, &sig), &b, now(T)).is_err(),
            "another message id"
        );
        assert!(
            verify(SECRET, &headers("msg_1", T + 1, &sig), &b, now(T)).is_err(),
            "another timestamp"
        );
        assert!(
            verify("whsec_b3RoZXI=", &headers("msg_1", T, &sig), &b, now(T)).is_err(),
            "another secret"
        );
        assert!(
            verify(SECRET, &headers("msg_1", T, "v2,abc"), &b, now(T)).is_err(),
            "no v1"
        );
        assert!(verify(SECRET, &[], &b, now(T)).is_err(), "no headers");
    }

    #[test]
    fn outside_the_tolerance_is_refused() {
        let b = body();
        let sig = sign_for_test(SECRET, "msg_1", T, &b);
        assert!(verify(SECRET, &headers("msg_1", T, &sig), &b, now(T + 300)).is_ok());
        assert!(verify(SECRET, &headers("msg_1", T, &sig), &b, now(T + 301)).is_err());
        assert!(verify(SECRET, &headers("msg_1", T, &sig), &b, now(T - 301)).is_err());
    }

    #[test]
    fn rotated_signatures_any_match_accepts() -> Result<(), RailError> {
        let b = body();
        let old = sign_for_test("whsec_b2xkLWtleQ==", "msg_1", T, &b);
        let new = sign_for_test(SECRET, "msg_1", T, &b);
        let both = format!("{old} {new}");
        verify(SECRET, &headers("msg_1", T, &both), &b, now(T))?;
        verify(
            "whsec_b2xkLWtleQ==",
            &headers("msg_1", T, &both),
            &b,
            now(T),
        )?;
        Ok(())
    }

    #[test]
    fn an_older_polar_hmac_secret_uses_its_own_bytes() -> Result<(), RailError> {
        let b = body();
        let legacy = "polar_whs_legacy_secret";
        let sig = sign_for_test(legacy, "msg_1", T, &b);
        verify(legacy, &headers("msg_1", T, &sig), &b, now(T))?;
        assert!(matches!(
            verify("whsec_!!notbase64", &headers("msg_1", T, &sig), &b, now(T)),
            Err(RailError::NotConfigured(_))
        ));
        Ok(())
    }
}
