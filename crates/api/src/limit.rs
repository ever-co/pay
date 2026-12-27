// SPDX-License-Identifier: Apache-2.0
//! Per-credential rate limits (doc 08 §1, spec 004 FR-031): a token bucket per API key or session,
//! per node, in integer milli-tokens. Over the limit answers `429 rate_limited` with `Retry-After`.
//! Live keys get 100 requests per second (burst 200); test keys 25 (burst 50), like the rail they
//! usually drive; anonymous public routes share one bucket per client address.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

const MILLI: u64 = 1_000;

struct Bucket {
    milli_tokens: u64,
    at: Instant,
}

/// The node's limiter, shared by every router this process serves.
pub static LIMITER: std::sync::LazyLock<Limiter> = std::sync::LazyLock::new(Limiter::default);

/// The client's address as the edge reports it.
#[must_use]
pub fn client_ip(headers: &HeaderMap, peer: Option<std::net::SocketAddr>) -> Option<String> {
    headers
        .get("cf-connecting-ip")
        .or_else(|| headers.get("x-forwarded-for"))
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or(v).trim().to_string())
        .or_else(|| peer.map(|a| a.ip().to_string()))
}

/// `429 rate_limited` with `Retry-After`.
#[must_use]
pub fn too_many(retry: u64) -> Response {
    let body = serde_json::json!({
        "type": "https://pay-app.ever.co/docs/errors#rate_limited",
        "title": "rate_limited",
        "status": 429,
        "detail": "too many requests for this key; slow down",
        "code": "rate_limited",
        "retry_after": retry,
    });
    let mut r = (StatusCode::TOO_MANY_REQUESTS, axum::Json(body)).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    if let Ok(v) = HeaderValue::from_str(&retry.to_string()) {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    r
}

/// The same limits as a middleware, for routers outside the route table (`/mcp`).
pub async fn middleware(req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0);
    let ip = client_ip(req.headers(), peer);
    if let Err(retry) = LIMITER.check(req.headers(), ip.as_deref()) {
        return too_many(retry);
    }
    next.run(req).await
}

/// The node's buckets.
pub struct Limiter {
    buckets: Mutex<HashMap<[u8; 16], Bucket>>,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
        }
    }
}

fn key_of(headers: &HeaderMap, ip: Option<&str>) -> ([u8; 16], u64, u64) {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let cookie = crate::session_token(headers).unwrap_or_default();
    let (material, rate, burst) = if !auth.is_empty() {
        let live = auth.contains("_live_");
        (
            auth.to_string(),
            if live { 100 } else { 25 },
            if live { 200 } else { 50 },
        )
    } else if !cookie.is_empty() {
        (cookie, 50, 100)
    } else {
        (format!("ip:{}", ip.unwrap_or("?")), 20, 40)
    };
    let h = Sha256::digest(material.as_bytes());
    let mut k = [0_u8; 16];
    k.copy_from_slice(&h[..16]);
    (k, rate, burst)
}

impl Limiter {
    /// Take one request; `Err(retry_after_seconds)` when over the limit.
    pub fn check(&self, headers: &HeaderMap, ip: Option<&str>) -> Result<(), u64> {
        let (k, rate, burst) = key_of(headers, ip);
        let now = Instant::now();
        let Ok(mut map) = self.buckets.lock() else {
            return Ok(());
        };
        if map.len() > 100_000 {
            map.retain(|_, b| now.duration_since(b.at).as_secs() < 60);
        }
        let b = map.entry(k).or_insert(Bucket {
            milli_tokens: burst * MILLI,
            at: now,
        });
        let elapsed_ms = u64::try_from(now.duration_since(b.at).as_millis()).unwrap_or(u64::MAX);
        b.milli_tokens = (b
            .milli_tokens
            .saturating_add(elapsed_ms.saturating_mul(rate)))
        .min(burst * MILLI);
        b.at = now;
        if b.milli_tokens >= MILLI {
            b.milli_tokens -= MILLI;
            Ok(())
        } else {
            let missing = MILLI - b.milli_tokens;
            Err(missing.div_ceil(rate.max(1) * MILLI).max(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_key_is_limited_after_its_burst() {
        let l = Limiter::default();
        let mut h = HeaderMap::new();
        h.insert(
            "authorization",
            "Bearer sk_test_abc".parse().expect("header"),
        );
        let ok = (0..50).filter(|_| l.check(&h, None).is_ok()).count();
        assert_eq!(ok, 50);
        assert!(l.check(&h, None).is_err());
        let mut other = HeaderMap::new();
        other.insert(
            "authorization",
            "Bearer sk_test_other".parse().expect("header"),
        );
        assert!(l.check(&other, None).is_ok(), "buckets are per credential");
    }
}
