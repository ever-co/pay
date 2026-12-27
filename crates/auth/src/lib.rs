// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-auth` — API keys, sessions and the secret box (spec 004 FR-032).
//!
//! Keys carry the prefixes `sk_test_…`, `rk_live_…`, `pk_test_…`; only a SHA-256 hash, the prefix
//! and the last four characters are stored — the key is shown once. Sessions are random tokens in an
//! `HttpOnly` cookie, stored hashed. Webhook signing secrets must be recoverable (HMAC needs the
//! secret), so they are **encrypted**, never hashed (doc 12 §4), with a key derived from
//! `EVER_PAY_SECRET_KEY`.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use ever_pay_core::{EverPayError, Result};

/// Key kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// `sk_` — break-glass, every scope.
    Secret,
    /// `rk_` — scoped (the default for integrations and agents).
    Restricted,
    /// `pk_` — browser widgets; read-only, public objects.
    Publishable,
}

impl KeyKind {
    /// The prefix letters.
    #[must_use]
    pub const fn letters(self) -> &'static str {
        match self {
            Self::Secret => "sk",
            Self::Restricted => "rk",
            Self::Publishable => "pk",
        }
    }
    /// Column value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Secret => "secret",
            Self::Restricted => "restricted",
            Self::Publishable => "publishable",
        }
    }
    /// Parse the column value.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "secret" => Some(Self::Secret),
            "restricted" => Some(Self::Restricted),
            "publishable" => Some(Self::Publishable),
            _ => None,
        }
    }
}

/// A newly minted key: the plaintext (shown once) and what is stored.
#[derive(Debug, Clone)]
pub struct MintedKey {
    /// The full key, shown once.
    pub plaintext: String,
    /// `sk_test`.
    pub prefix: String,
    /// Last four characters.
    pub last4: String,
    /// SHA-256 of the plaintext.
    pub hash: Vec<u8>,
}

fn random_token(bytes: usize) -> String {
    let mut b = vec![0_u8; bytes];
    rand::rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b).replace(['-', '_'], "x")
}

/// SHA-256 of a token.
#[must_use]
pub fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Mint an API key.
#[must_use]
pub fn mint_key(kind: KeyKind, livemode: bool) -> MintedKey {
    let prefix = format!(
        "{}_{}",
        kind.letters(),
        if livemode { "live" } else { "test" }
    );
    let plaintext = format!("{prefix}_{}", random_token(24));
    let last4 = plaintext
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    MintedKey {
        hash: hash_token(&plaintext),
        plaintext,
        prefix,
        last4,
    }
}

/// Parse the mode of a presented key from its prefix.
#[must_use]
pub fn key_mode(key: &str) -> Option<(KeyKind, bool)> {
    let mut parts = key.splitn(3, '_');
    let kind = match parts.next()? {
        "sk" => KeyKind::Secret,
        "rk" => KeyKind::Restricted,
        "pk" => KeyKind::Publishable,
        _ => return None,
    };
    let live = match parts.next()? {
        "live" => true,
        "test" => false,
        _ => return None,
    };
    Some((kind, live))
}

/// A new opaque session or portal token.
#[must_use]
pub fn new_session_token() -> String {
    random_token(32)
}

/// A webhook endpoint secret: `whsec_` + 32 random bytes, base64.
#[must_use]
pub fn new_webhook_secret() -> String {
    let mut b = [0_u8; 32];
    rand::rng().fill_bytes(&mut b);
    format!("whsec_{}", STANDARD.encode(b))
}

/// The secret box: ChaCha20-Poly1305 (RustCrypto, an audited AEAD) with a key derived from the
/// deployment secret by HMAC-SHA256. The fleet replaces the key source with OpenBao transit
/// (doc 12 §4).
#[derive(Clone)]
pub struct SecretBox {
    key: chacha20poly1305::Key,
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBox(…)")
    }
}

type HmacSha256 = Hmac<Sha256>;

fn hmac(key: &[u8], parts: &[&[u8]]) -> Result<Vec<u8>> {
    let mut m =
        HmacSha256::new_from_slice(key).map_err(|_| EverPayError::Internal("hmac key".into()))?;
    for p in parts {
        m.update(p);
    }
    Ok(m.finalize().into_bytes().to_vec())
}

impl SecretBox {
    /// Derive from the deployment secret (≥ 32 characters).
    pub fn new(secret: &str) -> Result<Self> {
        if secret.len() < 32 {
            return Err(EverPayError::Internal(
                "EVER_PAY_SECRET_KEY must be at least 32 characters".into(),
            ));
        }
        let k = hmac(secret.as_bytes(), &[b"ever-pay:secret-box:v1"])?;
        let arr: [u8; 32] = k
            .get(..32)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| EverPayError::Internal("key derivation".into()))?;
        Ok(Self {
            key: chacha20poly1305::Key::from(arr),
        })
    }

    /// Encrypt: `nonce(12) ‖ ciphertext+tag`.
    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng};
        let cipher = chacha20poly1305::ChaCha20Poly1305::new(&self.key);
        let nonce = chacha20poly1305::ChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ct = cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| EverPayError::Internal("seal failed".into()))?;
        Ok([&nonce[..], &ct].concat())
    }

    /// Decrypt, refusing anything whose tag does not verify.
    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        use chacha20poly1305::aead::{Aead, KeyInit};
        if sealed.len() < 12 + 16 {
            return Err(EverPayError::Internal("sealed value too short".into()));
        }
        let (nonce, ct) = sealed.split_at(12);
        let cipher = chacha20poly1305::ChaCha20Poly1305::new(&self.key);
        let n: [u8; 12] = nonce
            .try_into()
            .map_err(|_| EverPayError::Internal("nonce".into()))?;
        cipher
            .decrypt(&chacha20poly1305::Nonce::from(n), ct)
            .map_err(|_| EverPayError::Internal("sealed value failed authentication".into()))
    }
}

/// Standard Webhooks signature: `v1,` + base64(HMAC-SHA256(secret, `id.timestamp.body`)), where the
/// secret is the base64 part of `whsec_…`.
pub fn standard_webhooks_signature(
    secret: &str,
    id: &str,
    timestamp: i64,
    body: &[u8],
) -> Result<String> {
    let raw = secret.strip_prefix("whsec_").unwrap_or(secret);
    let key = STANDARD
        .decode(raw)
        .map_err(|_| EverPayError::Internal("webhook secret is not base64".into()))?;
    let sig = hmac(
        &key,
        &[
            id.as_bytes(),
            b".",
            timestamp.to_string().as_bytes(),
            b".",
            body,
        ],
    )?;
    Ok(format!("v1,{}", STANDARD.encode(sig)))
}

/// The `Ever-Pay-Signature` header: `t=<ts>,v1=<hex(HMAC(secret, ts.body))>`.
pub fn ever_pay_signature(secret: &str, timestamp: i64, body: &[u8]) -> Result<String> {
    let sig = hmac(
        secret.as_bytes(),
        &[timestamp.to_string().as_bytes(), b".", body],
    )?;
    Ok(format!("t={timestamp},v1={}", hex::encode(sig)))
}

/// Verify a `Ever-Pay-Signature` within a 5-minute tolerance (the SDKs do the same).
pub fn verify_ever_pay_signature(
    secret: &str,
    header: &str,
    body: &[u8],
    now_s: i64,
) -> Result<()> {
    let mut ts: Option<i64> = None;
    let mut sigs: Vec<&str> = vec![];
    for part in header.split(',') {
        match part.split_once('=') {
            Some(("t", v)) => ts = v.parse().ok(),
            Some(("v1", v)) => sigs.push(v),
            _ => {}
        }
    }
    let ts =
        ts.ok_or_else(|| EverPayError::Unauthenticated("signature has no timestamp".into()))?;
    if (now_s - ts).abs() > 300 {
        return Err(EverPayError::Unauthenticated(
            "signature outside the 5-minute window".into(),
        ));
    }
    let expect = ever_pay_signature(secret, ts, body)?;
    let expect_v1 = expect.split("v1=").nth(1).unwrap_or_default();
    if sigs
        .iter()
        .any(|s| s.as_bytes().ct_eq(expect_v1.as_bytes()).unwrap_u8() == 1)
    {
        Ok(())
    } else {
        Err(EverPayError::Unauthenticated(
            "signature does not match".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_their_mode() {
        let k = mint_key(KeyKind::Restricted, false);
        assert!(k.plaintext.starts_with("rk_test_"));
        assert_eq!(key_mode(&k.plaintext), Some((KeyKind::Restricted, false)));
        assert_eq!(hash_token(&k.plaintext), k.hash);
    }

    #[test]
    fn secret_box_seals_and_refuses_tampering() -> Result<()> {
        let b = SecretBox::new("0123456789abcdef0123456789abcdef-x")?;
        let s = b.seal(b"whsec_abc")?;
        assert_eq!(b.open(&s)?, b"whsec_abc");
        let mut t = s.clone();
        if let Some(x) = t.get_mut(20) {
            *x ^= 1;
        }
        assert!(b.open(&t).is_err());
        Ok(())
    }

    #[test]
    fn signatures_verify_inside_the_window_only() -> Result<()> {
        let h = ever_pay_signature("whsec_x", 1_000, b"{}")?;
        verify_ever_pay_signature("whsec_x", &h, b"{}", 1_100)?;
        assert!(verify_ever_pay_signature("whsec_x", &h, b"{}", 2_000).is_err());
        assert!(verify_ever_pay_signature("whsec_y", &h, b"{}", 1_100).is_err());
        Ok(())
    }
}
