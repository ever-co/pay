// SPDX-License-Identifier: Apache-2.0
//! [`UsageMeterRail`] over Polar's REST API (no official Rust SDK exists): Ever reports the seconds
//! a flow accrued to Polar's usage meter; Polar, as merchant of record, bills the payer on its own
//! cycle and pays the payee when the payee withdraws.
//!
//! `report_usage` → `POST {api}/v1/events/ingest` with one event:
//!
//! ```json
//! {"events":[{"name":"<meter>","external_customer_id":"<payer>","external_id":"<idempotency key>",
//!             "organization_id":"<organisation>","metadata":{"seconds":3600,"meter":"<meter>"}}]}
//! ```
//!
//! `external_id` is Polar's deduplication key, so a replay of the same key is a duplicate Polar
//! drops (`{"inserted":0,"duplicates":1}`), never a second bill. `organization_id` is sent only when
//! the token is not already scoped to one organisation (Polar infers it from such a token).
//! Retries on 429/5xx/transport failures reuse the same body and key.

use std::time::Duration as StdDuration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Mutex;

use ever_pay_rail_api::{RailError, UsageMeterRail};

use crate::config::{ConfigError, PolarConfig, env};

const MAX_ATTEMPTS: u32 = 4;
/// Polar's longest event name.
const MAX_NAME: usize = 128;

/// The Polar usage rail.
pub struct PolarRail {
    config: PolarConfig,
    http: reqwest::Client,
    bucket: Bucket,
}

impl std::fmt::Debug for PolarRail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PolarRail")
            .field("sandbox", &self.config.sandbox)
            .finish_non_exhaustive()
    }
}

/// Requests per minute Polar allows (spec 013 research R3: 500 production, 100 sandbox), as a token
/// bucket in micro-tokens.
#[derive(Debug)]
struct Bucket {
    per_minute: u64,
    state: Mutex<(u64, std::time::Instant)>,
}

const ONE: u64 = 1_000_000;

impl Bucket {
    fn new(per_minute: u64) -> Self {
        Self {
            per_minute,
            state: Mutex::new((per_minute * ONE, std::time::Instant::now())),
        }
    }

    async fn acquire(&self) {
        loop {
            let wait_micros = {
                let mut st = self.state.lock().await;
                let now = std::time::Instant::now();
                let elapsed_us = u64::try_from(now.saturating_duration_since(st.1).as_micros())
                    .unwrap_or(u64::MAX);
                // per_minute tokens per 60 s: elapsed_us × per_minute / 60 micro-tokens.
                st.0 =
                    st.0.saturating_add(elapsed_us.saturating_mul(self.per_minute) / 60)
                        .min(self.per_minute * ONE);
                st.1 = now;
                if st.0 >= ONE {
                    st.0 -= ONE;
                    return;
                }
                ((ONE - st.0) * 60).div_ceil(self.per_minute)
            };
            tokio::time::sleep(StdDuration::from_micros(wait_micros)).await;
        }
    }
}

fn backoff(n: u32) -> StdDuration {
    StdDuration::from_millis(250u64.saturating_mul(1u64 << n.min(4)))
}

#[derive(Debug, Deserialize)]
struct IngestAnswer {
    inserted: i64,
    duplicates: i64,
}

impl PolarRail {
    /// The rail from the process environment.
    ///
    /// # Errors
    /// See [`PolarConfig::from_lookup`].
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::new(PolarConfig::from_env()?)
    }

    /// The rail from a configuration.
    ///
    /// # Errors
    /// An HTTP client that cannot be built.
    pub fn new(config: PolarConfig) -> Result<Self, ConfigError> {
        let http = reqwest::Client::builder()
            .timeout(StdDuration::from_secs(30))
            .user_agent(concat!("ever-pay-rail-polar/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| ConfigError(format!("the Polar client could not be built: {e}")))?;
        let bucket = Bucket::new(if config.sandbox { 100 } else { 500 });
        if !config.sandbox {
            tracing::warn!(
                operator = config.operator_entity.as_deref().unwrap_or_default(),
                "rail-polar: PRODUCTION Polar — usage reported here is billed by Polar to real payers"
            );
        }
        Ok(Self {
            config,
            http,
            bucket,
        })
    }

    /// Sandbox or production.
    #[must_use]
    pub fn sandbox(&self) -> bool {
        self.config.sandbox
    }

    /// The ingest body for one usage report (pure; exposed for tests and the conformance suite).
    ///
    /// # Errors
    /// [`RailError::Invalid`] for an empty or over-long meter, an empty customer or key, or negative
    /// seconds.
    pub fn ingest_body(
        &self,
        organisation_ref: &str,
        customer_external_id: &str,
        meter: &str,
        seconds: i64,
        idempotency_key: &str,
    ) -> Result<serde_json::Value, RailError> {
        if meter.is_empty() || meter.len() > MAX_NAME {
            return Err(RailError::Invalid(format!(
                "a Polar meter name is 1–{MAX_NAME} characters"
            )));
        }
        if customer_external_id.is_empty() {
            return Err(RailError::Invalid(
                "the payer's external customer id is empty".into(),
            ));
        }
        if idempotency_key.is_empty() {
            return Err(RailError::Invalid("the idempotency key is empty".into()));
        }
        if seconds < 0 {
            return Err(RailError::Invalid("usage is never negative".into()));
        }
        let mut event = json!({
            "name": meter,
            "external_customer_id": customer_external_id,
            "external_id": idempotency_key,
            "metadata": { "seconds": seconds, "meter": meter },
        });
        if !organisation_ref.is_empty() && !self.config.organisation_scoped_token() {
            event["organization_id"] = json!(organisation_ref);
        }
        Ok(json!({ "events": [event] }))
    }

    /// The organisation connect URL (Polar OAuth 2.0, an organisation-scoped grant):
    /// `{web}/oauth2/authorize?response_type=code&client_id=…&redirect_uri={EVER_PAY_PUBLIC_URL}/v1/connect/callback
    /// &scope=…&state=…&sub_type=organization`.
    ///
    /// # Errors
    /// [`RailError::NotConfigured`] without `EVER_PAY_POLAR_OAUTH_CLIENT_ID` or `EVER_PAY_PUBLIC_URL`.
    pub fn connect_url(&self, state: &str) -> Result<String, RailError> {
        let client_id = self.config.oauth_client_id.as_deref().ok_or_else(|| {
            RailError::NotConfigured(format!("{} is not set", env::OAUTH_CLIENT_ID))
        })?;
        let public =
            self.config.public_url.as_deref().ok_or_else(|| {
                RailError::NotConfigured(format!("{} is not set", env::PUBLIC_URL))
            })?;
        if state.is_empty() {
            return Err(RailError::Invalid(
                "the connect state must not be empty".into(),
            ));
        }
        let redirect = format!("{public}/v1/connect/callback");
        url::Url::parse_with_params(
            &format!("{}/oauth2/authorize", self.config.web_base()),
            &[
                ("response_type", "code"),
                ("client_id", client_id),
                ("redirect_uri", redirect.as_str()),
                (
                    "scope",
                    "openid organizations:read meters:read events:write customers:read",
                ),
                ("state", state),
                ("sub_type", "organization"),
            ],
        )
        .map(String::from)
        .map_err(|e| RailError::Invalid(format!("connect url: {e}")))
    }

    /// Verify a Polar delivery with `EVER_PAY_POLAR_WEBHOOK_SECRET`.
    ///
    /// # Errors
    /// [`RailError::NotConfigured`] without the secret; see [`crate::webhook::verify`].
    pub fn verify_notification(
        &self,
        headers: &[(String, String)],
        body: &[u8],
        now: ever_pay_core::Instant,
    ) -> Result<crate::webhook::PolarWebhook, RailError> {
        let secret = self.config.webhook_secret.as_ref().ok_or_else(|| {
            RailError::NotConfigured(format!("{} is not set", env::WEBHOOK_SECRET))
        })?;
        crate::webhook::verify(secret.expose(), headers, body, now)
    }

    async fn post_ingest(&self, body: &serde_json::Value) -> Result<IngestAnswer, RailError> {
        let url = format!("{}/v1/events/ingest", self.config.api_base());
        let mut n = 0;
        loop {
            self.bucket.acquire().await;
            let sent = self
                .http
                .post(&url)
                .bearer_auth(self.config.access_token.expose())
                .json(body)
                .send()
                .await;
            let transient = match sent {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    match status {
                        200..=299 => {
                            return resp.json::<IngestAnswer>().await.map_err(|e| {
                                RailError::Invalid(format!("Polar's ingest answer could not be read ({e}); a replay with the same key is safe"))
                            });
                        }
                        401 | 403 => {
                            return Err(RailError::NotConfigured(
                                "Polar refused the access token".into(),
                            ));
                        }
                        429 | 500..=599 => format!("Polar ingest: status {status}"),
                        _ => {
                            let detail = resp.text().await.unwrap_or_default();
                            let detail: String = detail.chars().take(300).collect();
                            return Err(RailError::Invalid(format!(
                                "Polar refused the usage event (status {status}): {detail}"
                            )));
                        }
                    }
                }
                Err(e) => format!("Polar ingest: {}", e.without_url()),
            };
            if n + 1 >= MAX_ATTEMPTS {
                return Err(RailError::Transient(transient));
            }
            tracing::warn!(
                attempt = n + 1,
                "polar ingest failed transiently; retrying with the same external id"
            );
            tokio::time::sleep(backoff(n)).await;
            n += 1;
        }
    }
}

#[async_trait]
impl UsageMeterRail for PolarRail {
    fn id(&self) -> &'static str {
        "polar"
    }

    async fn report_usage(
        &self,
        organisation_ref: &str,
        customer_external_id: &str,
        meter: &str,
        seconds: i64,
        idempotency_key: &str,
    ) -> Result<(), RailError> {
        let body = self.ingest_body(
            organisation_ref,
            customer_external_id,
            meter,
            seconds,
            idempotency_key,
        )?;
        if seconds == 0 {
            return Ok(()); // nothing accrued: no event, nothing to bill
        }
        let answer = self.post_ingest(&body).await?;
        if answer.inserted + answer.duplicates == 1 {
            if answer.duplicates == 1 {
                tracing::debug!("polar: usage event already ingested (idempotent replay)");
            }
            Ok(())
        } else {
            Err(RailError::Invalid(format!(
                "Polar accounted for {} of 1 usage event ({} inserted, {} duplicates)",
                answer.inserted + answer.duplicates,
                answer.inserted,
                answer.duplicates
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::Arc;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn config(pairs: &[(&str, &str)]) -> Result<PolarConfig, ConfigError> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        PolarConfig::from_lookup(move |k| map.get(k).cloned())
    }

    fn sandbox(token: &str) -> Result<PolarRail, ConfigError> {
        PolarRail::new(config(&[(env::ACCESS_TOKEN, token), (env::SANDBOX, "1")])?)
    }

    #[test]
    fn the_ingest_body_carries_the_seconds_and_the_key() -> Result<(), String> {
        let rail = sandbox("polar_pat_user").map_err(|e| e.0)?;
        let body = rail
            .ingest_body("org_1", "payer_01", "ever_seconds", 3_600, "chk:flw_1:42")
            .map_err(|e| e.to_string())?;
        let e = &body["events"][0];
        assert_eq!(e["name"], "ever_seconds");
        assert_eq!(e["external_customer_id"], "payer_01");
        assert_eq!(e["external_id"], "chk:flw_1:42");
        assert_eq!(e["organization_id"], "org_1");
        assert_eq!(e["metadata"]["seconds"], 3_600);
        assert_eq!(e["metadata"]["meter"], "ever_seconds");

        let org = sandbox("polar_oat_org").map_err(|e| e.0)?;
        let body = org
            .ingest_body("org_1", "payer_01", "ever_seconds", 1, "k")
            .map_err(|e| e.to_string())?;
        assert!(
            body["events"][0].get("organization_id").is_none(),
            "an organisation token implies the organisation"
        );
        Ok(())
    }

    #[test]
    fn bad_reports_are_refused_before_any_call() -> Result<(), String> {
        let rail = sandbox("polar_oat_x").map_err(|e| e.0)?;
        assert!(rail.ingest_body("o", "c", "", 1, "k").is_err());
        assert!(
            rail.ingest_body("o", "c", &"m".repeat(129), 1, "k")
                .is_err()
        );
        assert!(rail.ingest_body("o", "", "m", 1, "k").is_err());
        assert!(rail.ingest_body("o", "c", "m", 1, "").is_err());
        assert!(rail.ingest_body("o", "c", "m", -1, "k").is_err());
        Ok(())
    }

    #[test]
    fn the_connect_url_is_an_organisation_grant() -> Result<(), String> {
        let rail = PolarRail::new(
            config(&[
                (env::ACCESS_TOKEN, "polar_oat_x"),
                (env::SANDBOX, "1"),
                (env::OAUTH_CLIENT_ID, "polar_ci_test"),
                (env::PUBLIC_URL, "https://pay.example.com"),
            ])
            .map_err(|e| e.0)?,
        )
        .map_err(|e| e.0)?;
        let url = url::Url::parse(&rail.connect_url("st_9").map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        assert_eq!(url.host_str(), Some("sandbox.polar.sh"));
        assert_eq!(url.path(), "/oauth2/authorize");
        let q: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(
            q.get("client_id").map(String::as_str),
            Some("polar_ci_test")
        );
        assert_eq!(
            q.get("redirect_uri").map(String::as_str),
            Some("https://pay.example.com/v1/connect/callback")
        );
        assert_eq!(q.get("sub_type").map(String::as_str), Some("organization"));
        assert_eq!(q.get("state").map(String::as_str), Some("st_9"));
        assert!(q.get("scope").is_some_and(|s| s.contains("events:write")));
        let bare = sandbox("polar_oat_x").map_err(|e| e.0)?;
        assert!(matches!(
            bare.connect_url("s"),
            Err(RailError::NotConfigured(_))
        ));
        Ok(())
    }

    /// A one-request-per-connection HTTP server answering from a script and recording requests.
    async fn mock(
        script: Vec<(u16, &'static str)>,
    ) -> Result<(String, Arc<Mutex<Vec<String>>>), std::io::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let mut script: VecDeque<(u16, &'static str)> = script.into();
        tokio::spawn(async move {
            while let Some((status, body)) = script.pop_front() {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(n) = sock.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(head_end) = text.find("\r\n\r\n") {
                        let len = text[..head_end]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if buf.len() >= head_end + 4 + len {
                            break;
                        }
                    }
                }
                log.lock()
                    .await
                    .push(String::from_utf8_lossy(&buf).to_string());
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        Ok((base, seen))
    }

    fn rail_at(base: String) -> Result<PolarRail, ConfigError> {
        let mut c = config(&[(env::ACCESS_TOKEN, "polar_oat_TOKEN"), (env::SANDBOX, "1")])?;
        c.api_base = Some(base);
        PolarRail::new(c)
    }

    #[tokio::test]
    async fn report_usage_posts_one_event_and_retries_with_the_same_key()
    -> Result<(), Box<dyn std::error::Error>> {
        let (base, seen) =
            mock(vec![(503, "{}"), (200, r#"{"inserted":1,"duplicates":0}"#)]).await?;
        let rail = rail_at(base)?;
        rail.report_usage("org_1", "payer_01", "ever_seconds", 60, "chk:flw_1:1")
            .await?;
        let seen = seen.lock().await;
        assert_eq!(seen.len(), 2, "one retry after the 503");
        for req in seen.iter() {
            assert!(req.starts_with("POST /v1/events/ingest "), "{req}");
            assert!(
                req.to_ascii_lowercase()
                    .contains("authorization: bearer polar_oat_token"),
                "bearer token sent"
            );
            assert!(
                req.contains(r#""external_id":"chk:flw_1:1""#),
                "the same key on every attempt"
            );
            assert!(req.contains(r#""seconds":60"#));
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_replayed_key_is_a_success_and_a_refusal_is_not_retried()
    -> Result<(), Box<dyn std::error::Error>> {
        let (base, seen) = mock(vec![
            (200, r#"{"inserted":0,"duplicates":1}"#),
            (422, r#"{"detail":"bad"}"#),
            (401, "{}"),
        ])
        .await?;
        let rail = rail_at(base)?;
        rail.report_usage("org_1", "payer_01", "m", 60, "k1")
            .await?;
        let refused = rail.report_usage("org_1", "payer_01", "m", 60, "k2").await;
        assert!(matches!(refused, Err(RailError::Invalid(_))), "{refused:?}");
        let token = rail.report_usage("org_1", "payer_01", "m", 60, "k3").await;
        assert!(
            matches!(token, Err(RailError::NotConfigured(_))),
            "{token:?}"
        );
        assert_eq!(seen.lock().await.len(), 3, "no retries on 4xx");
        // Zero seconds sends nothing.
        rail.report_usage("org_1", "payer_01", "m", 0, "k4").await?;
        assert_eq!(seen.lock().await.len(), 3);
        Ok(())
    }
}
