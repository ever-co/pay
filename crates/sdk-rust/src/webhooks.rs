// SPDX-License-Identifier: Apache-2.0
//! Webhook signatures (doc 08 §4). Ever Pay signs every delivery twice:
//!
//! - Standard Webhooks: `webhook-id`, `webhook-timestamp`, `webhook-signature:
//!   v1,base64(HMAC-SHA256(base64decode(secret without "whsec_"), "id.ts.body"))`;
//! - the Stripe-shaped mirror: `Ever-Pay-Signature: t=<ts>,v1=hex(HMAC-SHA256(secret, "ts.body"))`.
//!
//! Both carry a 5-minute tolerance. [`verify`] requires every scheme present to verify.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::error::{Error, Result};

/// Five minutes, either side.
pub const TOLERANCE_SECONDS: i64 = 300;

/// Anything headers can be read from (case-insensitive).
pub trait HeaderSource {
    /// The header's value.
    fn header(&self, name: &str) -> Option<String>;
}

impl HeaderSource for reqwest::header::HeaderMap {
    fn header(&self, name: &str) -> Option<String> {
        self.get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }
}

impl<K: AsRef<str>, V: AsRef<str>> HeaderSource for [(K, V)] {
    fn header(&self, name: &str) -> Option<String> {
        self.iter()
            .find(|(k, _)| k.as_ref().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_ref().to_string())
    }
}

impl<K: AsRef<str>, V: AsRef<str>> HeaderSource for Vec<(K, V)> {
    fn header(&self, name: &str) -> Option<String> {
        self.as_slice().header(name)
    }
}

impl<S: std::hash::BuildHasher> HeaderSource for std::collections::HashMap<String, String, S> {
    fn header(&self, name: &str) -> Option<String> {
        self.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Result<Vec<u8>> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).map_err(|e| Error::Webhook(e.to_string()))?;
    for p in parts {
        m.update(p);
    }
    Ok(m.finalize().into_bytes().to_vec())
}

/// The shortest signing key accepted, in bytes (Ever Pay issues 32). A shorter key, or none at all
/// (a bare `whsec_`), would let anyone forge a delivery.
pub const MIN_SECRET_BYTES: usize = 16;

fn standard_key(secret: &str) -> Result<Vec<u8>> {
    let key = STANDARD
        .decode(secret.strip_prefix("whsec_").unwrap_or(secret))
        .map_err(|_| Error::Webhook("the secret is not base64 after whsec_".into()))?;
    if key.len() < MIN_SECRET_BYTES {
        return Err(Error::Webhook(format!(
            "the webhook secret is too short: its key must be at least {MIN_SECRET_BYTES} bytes (use the whsec_… value Ever Pay showed when the endpoint was made)"
        )));
    }
    Ok(key)
}

fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.as_bytes().ct_eq(b.as_bytes()).unwrap_u8() == 1
}

fn check_time(ts: i64, now_s: i64) -> Result<()> {
    if (now_s - ts).abs() > TOLERANCE_SECONDS {
        return Err(Error::Webhook(
            "the signature is outside the 5-minute window".into(),
        ));
    }
    Ok(())
}

/// The signature headers of one delivery (what the server sends; `pay listen` signs
/// forwarded events with it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    /// `webhook-id`.
    pub id: String,
    /// `webhook-timestamp`.
    pub timestamp: i64,
    /// `webhook-signature`.
    pub standard: String,
    /// `Ever-Pay-Signature`.
    pub ever_pay: String,
}

impl Signed {
    /// As header pairs.
    #[must_use]
    pub fn headers(&self) -> Vec<(&'static str, String)> {
        vec![
            ("webhook-id", self.id.clone()),
            ("webhook-timestamp", self.timestamp.to_string()),
            ("webhook-signature", self.standard.clone()),
            ("ever-pay-signature", self.ever_pay.clone()),
        ]
    }
}

/// Sign a body with both schemes.
pub fn sign(body: &[u8], secret: &str, id: &str, timestamp: i64) -> Result<Signed> {
    let ts = timestamp.to_string();
    let std = mac(
        &standard_key(secret)?,
        &[id.as_bytes(), b".", ts.as_bytes(), b".", body],
    )?;
    let mirror = mac(secret.as_bytes(), &[ts.as_bytes(), b".", body])?;
    Ok(Signed {
        id: id.to_string(),
        timestamp,
        standard: format!("v1,{}", STANDARD.encode(std)),
        ever_pay: format!("t={ts},v1={}", hex::encode(mirror)),
    })
}

fn verify_standard(
    body: &[u8],
    h: &(impl HeaderSource + ?Sized),
    secrets: &[&str],
    now_s: i64,
) -> Result<Option<bool>> {
    let (id, ts, sig) = (
        h.header("webhook-id"),
        h.header("webhook-timestamp"),
        h.header("webhook-signature"),
    );
    if id.is_none() && ts.is_none() && sig.is_none() {
        return Ok(None);
    }
    let (Some(id), Some(ts), Some(sig)) = (id, ts, sig) else {
        return Err(Error::Webhook(
            "incomplete Standard Webhooks headers".into(),
        ));
    };
    let t: i64 = ts
        .trim()
        .parse()
        .map_err(|_| Error::Webhook("webhook-timestamp is not a number".into()))?;
    check_time(t, now_s)?;
    let offered: Vec<&str> = sig
        .split(' ')
        .filter_map(|s| s.trim().strip_prefix("v1,"))
        .collect();
    for s in secrets {
        let want = STANDARD.encode(mac(
            &standard_key(s)?,
            &[id.as_bytes(), b".", ts.trim().as_bytes(), b".", body],
        )?);
        if offered.iter().any(|o| ct_eq(o, &want)) {
            return Ok(Some(true));
        }
    }
    Ok(Some(false))
}

fn verify_ever_pay(
    body: &[u8],
    h: &(impl HeaderSource + ?Sized),
    secrets: &[&str],
    now_s: i64,
) -> Result<Option<bool>> {
    let Some(raw) = h.header("ever-pay-signature") else {
        return Ok(None);
    };
    let mut ts: Option<String> = None;
    let mut offered: Vec<String> = vec![];
    for part in raw.split(',') {
        match part.split_once('=') {
            Some((k, v)) if k.trim() == "t" => ts = Some(v.trim().to_string()),
            Some((k, v)) if k.trim() == "v1" => offered.push(v.trim().to_string()),
            _ => {}
        }
    }
    let ts = ts.ok_or_else(|| Error::Webhook("Ever-Pay-Signature has no timestamp".into()))?;
    let t: i64 = ts
        .parse()
        .map_err(|_| Error::Webhook("Ever-Pay-Signature timestamp is not a number".into()))?;
    check_time(t, now_s)?;
    for s in secrets {
        let want = hex::encode(mac(s.as_bytes(), &[ts.as_bytes(), b".", body])?);
        if offered.iter().any(|o| ct_eq(o, &want)) {
            return Ok(Some(true));
        }
    }
    Ok(Some(false))
}

/// Verify a delivery at `now_s` (Unix seconds) and return the parsed event. Pass the raw body.
/// `secrets` holds one secret, or two during a rotation's 24-hour overlap.
pub fn verify_at(
    body: &[u8],
    headers: &(impl HeaderSource + ?Sized),
    secrets: &[&str],
    now_s: i64,
) -> Result<Value> {
    if secrets.is_empty() {
        return Err(Error::Webhook("no webhook secret given".into()));
    }
    // every secret must be a real one, whichever scheme the delivery carries
    for s in secrets {
        standard_key(s)?;
    }
    let results = [
        verify_standard(body, headers, secrets, now_s)?,
        verify_ever_pay(body, headers, secrets, now_s)?,
    ];
    let present: Vec<bool> = results.iter().flatten().copied().collect();
    if present.is_empty() {
        return Err(Error::Webhook(
            "no Ever Pay signature headers on this request".into(),
        ));
    }
    if present.contains(&false) {
        return Err(Error::Webhook("the signature does not match".into()));
    }
    serde_json::from_slice(body)
        .map_err(|e| Error::Webhook(format!("the signed body is not JSON: {e}")))
}

/// Verify a delivery now.
pub fn verify(body: &[u8], headers: &(impl HeaderSource + ?Sized), secret: &str) -> Result<Value> {
    verify_at(body, headers, &[secret], unix_now())
}

/// Seconds since the Unix epoch.
#[must_use]
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "whsec_7SxeLj0fVISUF5z2J6zcHEqdm6FgwCve0b0PLuoBtig=";
    const BODY: &[u8] = br#"{"id":"evt_01J","object":"event","type":"flow.paused"}"#;

    #[test]
    fn signs_and_verifies_both_schemes() -> Result<()> {
        let s = sign(BODY, SECRET, "msg_1", 1_000)?;
        let v = verify_at(BODY, &s.headers(), &[SECRET], 1_100)?;
        assert_eq!(v["type"], "flow.paused");
        // each scheme alone
        verify_at(
            BODY,
            &[("Ever-Pay-Signature", s.ever_pay.clone())][..],
            &[SECRET],
            1_000,
        )?;
        verify_at(BODY, &s.headers()[..3], &[SECRET], 1_000)?;
        Ok(())
    }

    #[test]
    fn matches_an_independent_implementation() -> Result<()> {
        // computed with node:crypto, independently of this code
        let s = sign(br#"{"id":"evt_01J"}"#, SECRET, "msg_1", 1_000)?;
        assert_eq!(
            s.standard,
            "v1,cYrDKJMO+qpqwyKtsxUegXFRiSm6xMO8X/AayRGN7F0="
        );
        assert_eq!(
            s.ever_pay,
            "t=1000,v1=7441229bdc6644b06d9e0e0e9c811adfa6587b20c19b429358ed2ea6b8f1de70"
        );
        Ok(())
    }

    #[test]
    fn refuses_tampering_wrong_secret_and_stale_timestamps() -> Result<()> {
        let s = sign(BODY, SECRET, "msg_1", 1_000)?;
        let h = s.headers();
        assert!(verify_at(b"{}", &h, &[SECRET], 1_000).is_err());
        assert!(
            verify_at(
                BODY,
                &h,
                &["whsec_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="],
                1_000
            )
            .is_err()
        );
        assert!(verify_at(BODY, &h, &[SECRET], 1_301).is_err());
        assert!(verify_at(BODY, &h, &[SECRET], 699).is_err());
        let none: Vec<(String, String)> = vec![];
        assert!(verify_at(BODY, &none, &[SECRET], 1_000).is_err());
        let mut bad = h.clone();
        if let Some(x) = bad.iter_mut().find(|(k, _)| *k == "ever-pay-signature") {
            x.1 = format!("t=1000,v1={}", "0".repeat(64));
        }
        assert!(verify_at(BODY, &bad, &[SECRET], 1_000).is_err());
        Ok(())
    }

    #[test]
    fn refuses_an_empty_or_short_secret() -> Result<()> {
        let s = sign(BODY, SECRET, "msg_1", 1_000)?;
        let mirror_only = [("Ever-Pay-Signature", s.ever_pay.clone())];
        // a bare prefix, an empty key and a 15-byte key are refused, signing or verifying
        for short in ["whsec_", "", "whsec_AAAAAAAAAAAAAAAAAAAA"] {
            assert!(sign(BODY, short, "msg_1", 1_000).is_err(), "{short}");
            let forged = Signed {
                id: "msg_1".into(),
                timestamp: 1_000,
                standard: String::new(),
                ever_pay: format!(
                    "t=1000,v1={}",
                    hex::encode(mac(short.as_bytes(), &[b"1000.", BODY])?)
                ),
            };
            let h = [("Ever-Pay-Signature", forged.ever_pay)];
            assert!(verify_at(BODY, &h[..], &[short], 1_000).is_err(), "{short}");
            assert!(verify_at(BODY, &mirror_only[..], &[SECRET, short], 1_000).is_err());
        }
        // 16 bytes is enough
        let sixteen = "whsec_AAAAAAAAAAAAAAAAAAAAAA==";
        let s = sign(BODY, sixteen, "msg_1", 1_000)?;
        verify_at(BODY, &s.headers(), &[sixteen], 1_000)?;
        Ok(())
    }

    #[test]
    fn accepts_the_old_secret_during_rotation() -> Result<()> {
        let old = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let s = sign(BODY, old, "msg_3", 1_000)?;
        verify_at(BODY, &s.headers(), &[SECRET, old], 1_000)?;
        Ok(())
    }
}
