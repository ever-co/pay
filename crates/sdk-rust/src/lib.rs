// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-client` — the typed Rust client for the Ever Pay API (spec 007 FR-042).
//!
//! ```no_run
//! # async fn run() -> ever_pay_client::Result<()> {
//! use ever_pay_client::{Client, OpenFlow, RateInput, RequestOptions};
//! let pay = Client::new("sk_test_…", "http://localhost:8790")?;
//! let flow = pay
//!     .flows()
//!     .open(&OpenFlow::new("pyr_…", "pye_…", RateInput::per_hour("120.00", "USD")), &RequestOptions::key("contract-42"))
//!     .await?;
//! pay.flows().close(&flow.id, &RequestOptions::default()).await?;
//! # Ok(()) }
//! ```
//!
//! Every `POST` carries an `Idempotency-Key` (generated, or the caller's through
//! [`RequestOptions`]); `429` and `5xx` answers and connection failures are retried with the same key.
//! Errors are RFC 9457 problems with a stable `slug` ([`Error::slug`]).
//!
//! The key only ever goes to the origin the client was made for: a request path must start with
//! `/` and the joined URL must keep that origin, and every id put into a path must look like a
//! Ever Pay id (`flow_01J…`, see [`is_valid_id`]). The key never shows in `{:?}`.

pub mod error;
pub mod live;
pub mod ticker;
pub mod types;
pub mod webhooks;

use std::time::Duration;

use reqwest::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub use error::{Error, Problem, Result};
pub use live::{LiveMessage, LiveStream, SseParser};
pub use types::*;

/// The API version this client was written against.
pub const API_VERSION: &str = "2026-10-31";

/// Per-call options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestOptions {
    /// The `Idempotency-Key` (generated when absent).
    pub idempotency_key: Option<String>,
    /// The one-time value an approved approval returned (`Ever-Pay-Approval`).
    pub approval_token: Option<String>,
}

impl RequestOptions {
    /// Options with this idempotency key.
    #[must_use]
    pub fn key(k: impl Into<String>) -> Self {
        Self {
            idempotency_key: Some(k.into()),
            approval_token: None,
        }
    }

    /// Add an approval value.
    #[must_use]
    pub fn with_approval(mut self, token: impl Into<String>) -> Self {
        self.approval_token = Some(token.into());
        self
    }
}

/// The client. Cheap to clone; clones share one connection pool.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    base_url: reqwest::Url,
    key: String,
    version: String,
    max_retries: u32,
}

/// Written by hand so the key never reaches a log: only its kind (`sk_test_`, `rk_live_`, …) shows.
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .field("key", &format!("{}[redacted]", key_kind(&self.key)))
            .field("version", &self.version)
            .field("max_retries", &self.max_retries)
            .finish_non_exhaustive()
    }
}

/// The non-secret start of a key (`sk_test_`, `rk_live_`), or nothing when it has no such shape.
fn key_kind(key: &str) -> &str {
    let mut parts = key.splitn(3, '_');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(b), Some(_))
            if a.len() <= 4
                && b.len() <= 4
                && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_lowercase()) =>
        {
            &key[..a.len() + b.len() + 2]
        }
        _ => "",
    }
}

/// A fresh idempotency key.
#[must_use]
pub fn new_idempotency_key() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The longest id the client accepts (Ever Pay's ids are about 30 characters).
const MAX_ID_LEN: usize = 128;

/// Whether `s` looks like an Ever Pay id: lowercase letters, `_`, then letters and digits
/// (`^[a-z]+_[0-9A-Za-z]+$`), e.g. `flow_01M6QPN9STDM0AAW44RQV062X9`. Anything else could change
/// the request's path (`..`, `/`, `?`), so the client refuses it instead of sending it.
#[must_use]
pub fn is_valid_id(s: &str) -> bool {
    let Some((prefix, rest)) = s.split_once('_') else {
        return false;
    };
    s.len() <= MAX_ID_LEN
        && !prefix.is_empty()
        && prefix.bytes().all(|b| b.is_ascii_lowercase())
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// An id for a request path, refused when it is not an Ever Pay id.
fn path_id(s: &str) -> Result<&str> {
    if is_valid_id(s) {
        Ok(s)
    } else {
        Err(Error::Config(
            "that is not an Ever Pay id (lowercase letters, `_`, then letters and digits, like `flow_01J…`)"
                .into(),
        ))
    }
}

/// Check a request path before it is joined to the origin: it starts with one `/` and carries no
/// backslash, whitespace or control character. The path is never echoed (it may hold a value from
/// the environment).
fn check_path(path: &str) -> Result<()> {
    let ok = path.starts_with('/')
        && !path.starts_with("//")
        && !path
            .chars()
            .any(|c| c == '\\' || c.is_whitespace() || c.is_control());
    if ok {
        Ok(())
    } else {
        Err(Error::Config(
            "a request path must start with `/` (like `/v1/flows`) and hold no backslash, space or control character"
                .into(),
        ))
    }
}

fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Client {
    /// A client for `base_url` (the origin, without `/v1`) with `key`.
    pub fn new(key: impl Into<String>, base_url: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("ever-pay-client/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| Error::Config(e.to_string()))?;
        Self::with_http(http, key, base_url)
    }

    /// A client sharing an existing `reqwest::Client` (the MCP server builds one per request).
    pub fn with_http(
        http: reqwest::Client,
        key: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Result<Self> {
        let key = key.into();
        let base = base_url.into().trim_end_matches('/').to_string();
        if key.trim().is_empty() {
            return Err(Error::Config("an Ever Pay API key is required".into()));
        }
        let not_http = || {
            Error::Config(format!(
                "the API origin must be an http(s) URL without a user name, query or fragment, got `{base}`"
            ))
        };
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(not_http());
        }
        let base_url = reqwest::Url::parse(&base).map_err(|_| not_http())?;
        if base_url.host_str().is_none_or(str::is_empty)
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(not_http());
        }
        Ok(Self {
            http,
            base,
            base_url,
            key,
            version: API_VERSION.to_string(),
            max_retries: 2,
        })
    }

    /// Retries on 429, 5xx and connection failures (default 2).
    #[must_use]
    pub fn with_max_retries(mut self, n: u32) -> Self {
        self.max_retries = n;
        self
    }

    /// Send another `Ever-Pay-Version`.
    #[must_use]
    pub fn with_version(mut self, v: impl Into<String>) -> Self {
        self.version = v.into();
        self
    }

    /// The API origin.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// The full URL of `path` (plus an already-encoded query), refused unless it stays on the
    /// client's origin: a path like `@evil.example/x` or `//evil.example/x` would otherwise send
    /// the key somewhere else.
    fn url_for(&self, path: &str, query: &str) -> Result<reqwest::Url> {
        check_path(path)?;
        let joined = format!("{}{path}{query}", self.base);
        let url = reqwest::Url::parse(&joined).map_err(|_| {
            Error::Config("the request path does not make a valid URL with the API origin".into())
        })?;
        if url.origin() != self.base_url.origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(Error::Config(
                "the request would leave the API origin, so it was not sent".into(),
            ));
        }
        Ok(url)
    }

    /// One call. Paths start with `/v1/…`; `query` pairs are URL-encoded. A path that does not
    /// start with `/`, or that would leave the client's origin, is refused before anything is sent.
    pub async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
        opts: &RequestOptions,
    ) -> Result<T> {
        let v = self.request_value(method, path, query, body, opts).await?;
        serde_json::from_value(v).map_err(|e| Error::Decode(format!("{path}: {e}")))
    }

    /// One call, answered as raw JSON.
    pub async fn request_value(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
        opts: &RequestOptions,
    ) -> Result<Value> {
        let mut q = String::new();
        if !query.is_empty() {
            let pairs: Vec<String> = query
                .iter()
                .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
                .collect();
            q.push(if path.contains('?') { '&' } else { '?' });
            q.push_str(&pairs.join("&"));
        }
        let url = self.url_for(path, &q)?;
        let is_post = method == Method::POST;
        let key = is_post.then(|| {
            opts.idempotency_key
                .clone()
                .unwrap_or_else(new_idempotency_key)
        });
        let empty = json!({});
        let body = body.or(is_post.then_some(&empty));
        let mut attempt = 0_u32;
        loop {
            let mut rb = self
                .http
                .request(method.clone(), url.clone())
                .bearer_auth(&self.key)
                .header("accept", "application/json")
                .header("ever-pay-version", &self.version);
            if let Some(k) = &key {
                rb = rb.header("idempotency-key", k);
            }
            if let Some(t) = &opts.approval_token {
                rb = rb.header("ever-pay-approval", t);
            }
            if let Some(b) = body {
                rb = rb.json(b);
            }
            let result = match rb.send().await {
                Err(e) => Err(Error::Connection(e.to_string())),
                Ok(res) => {
                    let status = res.status().as_u16();
                    let text = res
                        .text()
                        .await
                        .map_err(|e| Error::Connection(e.to_string()))?;
                    if (200..300).contains(&status) {
                        return if text.is_empty() {
                            Ok(json!({}))
                        } else {
                            serde_json::from_str(&text).map_err(|e| Error::Decode(e.to_string()))
                        };
                    }
                    let mut p: Problem = serde_json::from_str(&text)
                        .ok()
                        .filter(|p: &Problem| !p.slug.is_empty())
                        .unwrap_or_else(|| Problem::from_status(status, &text));
                    if p.status == 0 {
                        p.status = status;
                    }
                    Err(Error::Api(Box::new(p)))
                }
            };
            let Err(e) = result else { return result };
            let retry_ok = e.is_retryable() && (method != Method::PATCH || e.status() == Some(429));
            if attempt < self.max_retries && retry_ok {
                tokio::time::sleep(Duration::from_millis(500_u64 << attempt.min(4))).await;
                attempt += 1;
                continue;
            }
            return Err(e);
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        self.request(Method::GET, path, query, None, &RequestOptions::default())
            .await
    }

    async fn post<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        opts: &RequestOptions,
    ) -> Result<T> {
        let v = serde_json::to_value(body).map_err(|e| Error::Decode(e.to_string()))?;
        self.request(Method::POST, path, &[], Some(&v), opts).await
    }

    async fn patch<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let v = serde_json::to_value(body).map_err(|e| Error::Decode(e.to_string()))?;
        self.request(
            Method::PATCH,
            path,
            &[],
            Some(&v),
            &RequestOptions::default(),
        )
        .await
    }

    async fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.request(Method::DELETE, path, &[], None, &RequestOptions::default())
            .await
    }

    /// Open the live stream for `topics` (`flow:flow_…`, `payee:pye_…`, `payer:pyr_…`, `account`).
    pub async fn live(&self, topics: &[&str], last_event_id: Option<&str>) -> Result<LiveStream> {
        let url = self.url_for("/v1/live", &format!("?topics={}", enc(&topics.join(","))))?;
        // the stream lives as long as the caller reads it: no total timeout
        let mut rb = self
            .http
            .get(url)
            .bearer_auth(&self.key)
            .header("accept", "text/event-stream")
            .header("ever-pay-version", &self.version)
            .timeout(Duration::from_secs(60 * 60 * 24 * 365));
        if let Some(id) = last_event_id {
            rb = rb.header("last-event-id", id);
        }
        let res = rb
            .send()
            .await
            .map_err(|e| Error::Connection(e.to_string()))?;
        if !res.status().is_success() {
            let status = res.status().as_u16();
            let text = res.text().await.unwrap_or_default();
            let p = serde_json::from_str(&text)
                .ok()
                .filter(|p: &Problem| !p.slug.is_empty())
                .unwrap_or_else(|| Problem::from_status(status, &text));
            return Err(Error::Api(Box::new(p)));
        }
        Ok(live::stream_of(res))
    }

    /// `GET /v1/meta` (public).
    pub async fn meta(&self) -> Result<Value> {
        self.get("/v1/meta", &[]).await
    }

    /// `GET /auth/me`: who this key is.
    pub async fn me(&self) -> Result<Value> {
        self.get("/auth/me", &[]).await
    }

    /// Pipes.
    #[must_use]
    pub fn pipes(&self) -> Pipes<'_> {
        Pipes(self)
    }
    /// Payees.
    #[must_use]
    pub fn payees(&self) -> Payees<'_> {
        Payees(self)
    }
    /// Payers.
    #[must_use]
    pub fn payers(&self) -> Payers<'_> {
        Payers(self)
    }
    /// Hosted sessions.
    #[must_use]
    pub fn sessions(&self) -> Sessions<'_> {
        Sessions(self)
    }
    /// Flows.
    #[must_use]
    pub fn flows(&self) -> Flows<'_> {
        Flows(self)
    }
    /// Charges.
    #[must_use]
    pub fn charges(&self) -> Charges<'_> {
        Charges(self)
    }
    /// Disputes.
    #[must_use]
    pub fn disputes(&self) -> Disputes<'_> {
        Disputes(self)
    }
    /// Reservations.
    #[must_use]
    pub fn reservations(&self) -> Reservations<'_> {
        Reservations(self)
    }
    /// Mandates and approvals.
    #[must_use]
    pub fn mandates(&self) -> Mandates<'_> {
        Mandates(self)
    }
    /// API keys.
    #[must_use]
    pub fn api_keys(&self) -> ApiKeys<'_> {
        ApiKeys(self)
    }
    /// Events.
    #[must_use]
    pub fn events(&self) -> Events<'_> {
        Events(self)
    }
    /// Webhook endpoints.
    #[must_use]
    pub fn webhook_endpoints(&self) -> WebhookEndpoints<'_> {
        WebhookEndpoints(self)
    }
    /// Test clocks and simulations.
    #[must_use]
    pub fn test_clocks(&self) -> TestClocks<'_> {
        TestClocks(self)
    }
}

fn page(limit: Option<u32>, cursor: Option<&str>) -> Vec<(&'static str, String)> {
    let mut q = vec![];
    if let Some(l) = limit {
        q.push(("limit", l.to_string()));
    }
    if let Some(c) = cursor {
        q.push(("cursor", c.to_string()));
    }
    q
}

/// `/v1/pipes`.
#[derive(Debug, Clone, Copy)]
pub struct Pipes<'a>(&'a Client);
impl Pipes<'_> {
    /// List pipes.
    pub async fn list(&self) -> Result<List<Pipe>> {
        self.0.get("/v1/pipes", &[]).await
    }
    /// Read a pipe.
    pub async fn retrieve(&self, id: &str) -> Result<Pipe> {
        self.0
            .get(&format!("/v1/pipes/{}", path_id(id)?), &[])
            .await
    }
    /// One plain-English note per setting.
    pub async fn compliance_notes(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/v1/pipes/{}/compliance_notes", path_id(id)?), &[])
            .await
    }
    /// Create a pipe.
    pub async fn create(&self, body: &Value, opts: &RequestOptions) -> Result<Pipe> {
        self.0.post("/v1/pipes", body, opts).await
    }
}

/// `/v1/payees`.
#[derive(Debug, Clone, Copy)]
pub struct Payees<'a>(&'a Client);
impl Payees<'_> {
    /// Create a payee.
    pub async fn create(&self, body: &CreatePayee, opts: &RequestOptions) -> Result<Payee> {
        self.0.post("/v1/payees", body, opts).await
    }
    /// Read a payee.
    pub async fn retrieve(&self, id: &str) -> Result<Payee> {
        self.0
            .get(&format!("/v1/payees/{}", path_id(id)?), &[])
            .await
    }
    /// List payees.
    pub async fn list(&self, limit: Option<u32>, cursor: Option<&str>) -> Result<List<Payee>> {
        self.0.get("/v1/payees", &page(limit, cursor)).await
    }
    /// Update a payee.
    pub async fn update(&self, id: &str, body: &Value) -> Result<Payee> {
        self.0
            .patch(&format!("/v1/payees/{}", path_id(id)?), body)
            .await
    }
    /// Earned, charged and the payee's own provider balance.
    pub async fn balance(&self, id: &str) -> Result<PayeeBalance> {
        self.0
            .get(&format!("/v1/payees/{}/balance", path_id(id)?), &[])
            .await
    }
    /// Standing.
    pub async fn standing(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/v1/payees/{}/standing", path_id(id)?), &[])
            .await
    }
    /// The one-document state.
    pub async fn state(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/v1/payees/{}/state", path_id(id)?), &[])
            .await
    }
    /// Charges on the payee's account.
    pub async fn charges(&self, id: &str) -> Result<List<Charge>> {
        self.0
            .get(&format!("/v1/payees/{}/charges", path_id(id)?), &[])
            .await
    }
    /// Start connecting the payee's own provider account.
    pub async fn connect_session(
        &self,
        id: &str,
        return_url: Option<&str>,
        opts: &RequestOptions,
    ) -> Result<HostedSessionLink> {
        self.0
            .post(
                &format!("/v1/payees/{}/connect/sessions", path_id(id)?),
                &json!({ "return_url": return_url }),
                opts,
            )
            .await
    }
    /// Revoke access; the payee's flows pause.
    pub async fn disconnect(&self, id: &str, opts: &RequestOptions) -> Result<Value> {
        self.0
            .post(
                &format!("/v1/payees/{}/connect/disconnect", path_id(id)?),
                &json!({}),
                opts,
            )
            .await
    }
    /// A link that signs the payee in to their own view.
    pub async fn portal_session(&self, id: &str, opts: &RequestOptions) -> Result<Value> {
        self.0
            .post(
                &format!("/v1/payees/{}/portal_sessions", path_id(id)?),
                &json!({}),
                opts,
            )
            .await
    }
}

/// `/v1/payers`.
#[derive(Debug, Clone, Copy)]
pub struct Payers<'a>(&'a Client);
impl Payers<'_> {
    /// Create a payer.
    pub async fn create(&self, body: &CreatePayer, opts: &RequestOptions) -> Result<Payer> {
        self.0.post("/v1/payers", body, opts).await
    }
    /// Read a payer.
    pub async fn retrieve(&self, id: &str) -> Result<Payer> {
        self.0
            .get(&format!("/v1/payers/{}", path_id(id)?), &[])
            .await
    }
    /// List payers.
    pub async fn list(&self, limit: Option<u32>, cursor: Option<&str>) -> Result<List<Payer>> {
        self.0.get("/v1/payers", &page(limit, cursor)).await
    }
    /// A hosted page to save a card (`card`) or a US bank account (`us_bank_account`).
    pub async fn setup_session(
        &self,
        id: &str,
        kind: Option<&str>,
        return_url: Option<&str>,
        opts: &RequestOptions,
    ) -> Result<HostedSessionLink> {
        self.0
            .post(
                &format!("/v1/payers/{}/payment_methods/setup_session", path_id(id)?),
                &json!({ "kind": kind, "return_url": return_url }),
                opts,
            )
            .await
    }
    /// Saved payment methods.
    pub async fn payment_methods(&self, id: &str) -> Result<List<PaymentMethod>> {
        self.0
            .get(&format!("/v1/payers/{}/payment_methods", path_id(id)?), &[])
            .await
    }
    /// Remove a payment method (flows using it pause).
    pub async fn remove_payment_method(&self, id: &str, pm: &str) -> Result<Value> {
        self.0
            .delete(&format!(
                "/v1/payers/{}/payment_methods/{}",
                path_id(id)?,
                path_id(pm)?
            ))
            .await
    }
    /// What this payer has been charged.
    pub async fn charges(&self, id: &str) -> Result<List<Charge>> {
        self.0
            .get(&format!("/v1/payers/{}/charges", path_id(id)?), &[])
            .await
    }
    /// The one-document state.
    pub async fn state(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/v1/payers/{}/state", path_id(id)?), &[])
            .await
    }
    /// Adopt an authorization already made on the payee's account.
    pub async fn adopt_reservation(
        &self,
        id: &str,
        body: &Value,
        opts: &RequestOptions,
    ) -> Result<Value> {
        self.0
            .post(
                &format!("/v1/payers/{}/reservations/adopt", path_id(id)?),
                body,
                opts,
            )
            .await
    }
}

/// `/v1/sessions` — public hosted sessions (the id is the bearer).
#[derive(Debug, Clone, Copy)]
pub struct Sessions<'a>(&'a Client);
impl Sessions<'_> {
    /// Read a session.
    pub async fn retrieve(&self, id: &str) -> Result<HostedSession> {
        self.0
            .get(&format!("/v1/sessions/{}", path_id(id)?), &[])
            .await
    }
    /// Finish a session (fake rail: `{}` to connect, `{"card":{"number":…}}` to save a card).
    pub async fn complete(
        &self,
        id: &str,
        body: &Value,
        opts: &RequestOptions,
    ) -> Result<HostedSession> {
        self.0
            .post(
                &format!("/v1/sessions/{}/complete", path_id(id)?),
                body,
                opts,
            )
            .await
    }
}

/// `/v1/flows`.
#[derive(Debug, Clone, Copy)]
pub struct Flows<'a>(&'a Client);
impl Flows<'_> {
    /// Fees per second and per hour, the first charge and the pipe's notes; nothing opens.
    pub async fn quote(&self, body: &OpenFlow) -> Result<FlowQuote> {
        self.0
            .post("/v1/flows/quote", body, &RequestOptions::default())
            .await
    }
    /// Open a flow. Above a mandate's threshold the error is `confirmation_required`.
    pub async fn open(&self, body: &OpenFlow, opts: &RequestOptions) -> Result<Flow> {
        self.0.post("/v1/flows", body, opts).await
    }
    /// Read a flow.
    pub async fn retrieve(&self, id: &str) -> Result<Flow> {
        self.0
            .get(&format!("/v1/flows/{}", path_id(id)?), &[])
            .await
    }
    /// List flows; `filters` are `payer`, `payee`, `pipe`, `status`, `reference`.
    pub async fn list(
        &self,
        filters: &[(&str, String)],
        limit: Option<u32>,
        cursor: Option<&str>,
    ) -> Result<List<Flow>> {
        let mut q: Vec<(&str, String)> = filters.to_vec();
        q.extend(page(limit, cursor));
        self.0.get("/v1/flows", &q).await
    }
    /// Pause.
    pub async fn pause(&self, id: &str, opts: &RequestOptions) -> Result<Flow> {
        self.0
            .post(
                &format!("/v1/flows/{}/pause", path_id(id)?),
                &json!({}),
                opts,
            )
            .await
    }
    /// Resume.
    pub async fn resume(&self, id: &str, opts: &RequestOptions) -> Result<Flow> {
        self.0
            .post(
                &format!("/v1/flows/{}/resume", path_id(id)?),
                &json!({}),
                opts,
            )
            .await
    }
    /// Change the rate.
    pub async fn set_rate(
        &self,
        id: &str,
        rate: &RateInput,
        opts: &RequestOptions,
    ) -> Result<Flow> {
        self.0
            .post(
                &format!("/v1/flows/{}/rate", path_id(id)?),
                &json!({ "rate": rate }),
                opts,
            )
            .await
    }
    /// Close: the final checkpoint and the last capture.
    pub async fn close(&self, id: &str, opts: &RequestOptions) -> Result<Flow> {
        self.0
            .post(
                &format!("/v1/flows/{}/close", path_id(id)?),
                &json!({}),
                opts,
            )
            .await
    }
    /// Keep a heartbeat flow's lease alive.
    pub async fn heartbeat(&self, id: &str) -> Result<Flow> {
        self.0
            .post(
                &format!("/v1/flows/{}/heartbeat", path_id(id)?),
                &json!({}),
                &RequestOptions::default(),
            )
            .await
    }
    /// The flow's checkpoints.
    pub async fn checkpoints(&self, id: &str) -> Result<List<Checkpoint>> {
        self.0
            .get(&format!("/v1/flows/{}/checkpoints", path_id(id)?), &[])
            .await
    }
    /// The flow's charges.
    pub async fn charges(&self, id: &str) -> Result<List<Charge>> {
        self.0
            .get(&format!("/v1/flows/{}/charges", path_id(id)?), &[])
            .await
    }
    /// The flow's segments.
    pub async fn segments(&self, id: &str) -> Result<List<Value>> {
        self.0
            .get(&format!("/v1/flows/{}/segments", path_id(id)?), &[])
            .await
    }
}

/// `/v1/charges`.
#[derive(Debug, Clone, Copy)]
pub struct Charges<'a>(&'a Client);
impl Charges<'_> {
    /// Read a charge.
    pub async fn retrieve(&self, id: &str) -> Result<Charge> {
        self.0
            .get(&format!("/v1/charges/{}", path_id(id)?), &[])
            .await
    }
    /// List charges, optionally of one flow.
    pub async fn list(&self, flow: Option<&str>, limit: Option<u32>) -> Result<List<Charge>> {
        let mut q = page(limit, None);
        if let Some(f) = flow {
            q.push(("flow", f.to_string()));
        }
        self.0.get("/v1/charges", &q).await
    }
    /// Refund on the payee's account (Ever's fee reversed). `amount` omitted = all of it.
    pub async fn refund(
        &self,
        id: &str,
        amount: Option<&str>,
        opts: &RequestOptions,
    ) -> Result<Refund> {
        self.0
            .post(
                &format!("/v1/charges/{}/refund", path_id(id)?),
                &json!({ "amount": amount }),
                opts,
            )
            .await
    }
}

/// `/v1/disputes`.
#[derive(Debug, Clone, Copy)]
pub struct Disputes<'a>(&'a Client);
impl Disputes<'_> {
    /// List disputes.
    pub async fn list(&self) -> Result<List<Value>> {
        self.0.get("/v1/disputes", &[]).await
    }
    /// Read a dispute.
    pub async fn retrieve(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/v1/disputes/{}", path_id(id)?), &[])
            .await
    }
    /// The evidence pack.
    pub async fn evidence(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/v1/disputes/{}/evidence", path_id(id)?), &[])
            .await
    }
}

/// `/v1/reservations`.
#[derive(Debug, Clone, Copy)]
pub struct Reservations<'a>(&'a Client);
impl Reservations<'_> {
    /// Read a reservation.
    pub async fn retrieve(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/v1/reservations/{}", path_id(id)?), &[])
            .await
    }
    /// Release an unused authorization.
    pub async fn release(&self, id: &str, opts: &RequestOptions) -> Result<Value> {
        self.0
            .post(
                &format!("/v1/reservations/{}/release", path_id(id)?),
                &json!({}),
                opts,
            )
            .await
    }
}

/// `/v1/mandates` and `/v1/approvals`.
#[derive(Debug, Clone, Copy)]
pub struct Mandates<'a>(&'a Client);
impl Mandates<'_> {
    /// Create a mandate.
    pub async fn create(&self, body: &Value, opts: &RequestOptions) -> Result<Mandate> {
        self.0.post("/v1/mandates", body, opts).await
    }
    /// Read a mandate.
    pub async fn retrieve(&self, id: &str) -> Result<Mandate> {
        self.0
            .get(&format!("/v1/mandates/{}", path_id(id)?), &[])
            .await
    }
    /// Revoke a mandate (immediately).
    pub async fn revoke(&self, id: &str, opts: &RequestOptions) -> Result<Mandate> {
        self.0
            .post(
                &format!("/v1/mandates/{}/revoke", path_id(id)?),
                &json!({}),
                opts,
            )
            .await
    }
    /// Read an approval.
    pub async fn approval(&self, id: &str) -> Result<Approval> {
        self.0
            .get(&format!("/v1/approvals/{}", path_id(id)?), &[])
            .await
    }
    /// Approve (a person signed in); the one-time value is returned once.
    pub async fn approve(&self, id: &str) -> Result<Approval> {
        self.0
            .post(
                &format!("/v1/approvals/{}/approve", path_id(id)?),
                &json!({}),
                &RequestOptions::default(),
            )
            .await
    }
}

/// `/v1/api_keys`.
#[derive(Debug, Clone, Copy)]
pub struct ApiKeys<'a>(&'a Client);
impl ApiKeys<'_> {
    /// Create a key (the secret is shown once).
    pub async fn create(&self, body: &Value, opts: &RequestOptions) -> Result<ApiKey> {
        self.0.post("/v1/api_keys", body, opts).await
    }
    /// List keys.
    pub async fn list(&self) -> Result<List<ApiKey>> {
        self.0.get("/v1/api_keys", &[]).await
    }
    /// Revoke a key.
    pub async fn revoke(&self, id: &str) -> Result<Value> {
        self.0
            .delete(&format!("/v1/api_keys/{}", path_id(id)?))
            .await
    }
}

/// `/v1/events`.
#[derive(Debug, Clone, Copy)]
pub struct Events<'a>(&'a Client);
impl Events<'_> {
    /// List events (30 days), newest first; `event_type` and `related` filter.
    pub async fn list(
        &self,
        event_type: Option<&str>,
        related: Option<&str>,
        limit: Option<u32>,
        cursor: Option<&str>,
    ) -> Result<List<Event>> {
        let mut q = page(limit, cursor);
        if let Some(t) = event_type {
            q.push(("type", t.to_string()));
        }
        if let Some(r) = related {
            q.push(("related", r.to_string()));
        }
        self.0.get("/v1/events", &q).await
    }
    /// Read an event.
    pub async fn retrieve(&self, id: &str) -> Result<Event> {
        self.0
            .get(&format!("/v1/events/{}", path_id(id)?), &[])
            .await
    }
}

/// `/v1/webhook_endpoints`.
#[derive(Debug, Clone, Copy)]
pub struct WebhookEndpoints<'a>(&'a Client);
impl WebhookEndpoints<'_> {
    /// Create an endpoint (the secret is shown once).
    pub async fn create(
        &self,
        url: &str,
        enabled_events: &[&str],
        opts: &RequestOptions,
    ) -> Result<WebhookEndpoint> {
        self.0
            .post(
                "/v1/webhook_endpoints",
                &json!({ "url": url, "enabled_events": enabled_events }),
                opts,
            )
            .await
    }
    /// List endpoints.
    pub async fn list(&self) -> Result<List<WebhookEndpoint>> {
        self.0.get("/v1/webhook_endpoints", &[]).await
    }
}

/// `/v1/test_clocks` and `/v1/simulations`.
#[derive(Debug, Clone, Copy)]
pub struct TestClocks<'a>(&'a Client);
impl TestClocks<'_> {
    /// Create a test clock at `frozen_time`.
    pub async fn create(
        &self,
        frozen_time: &str,
        name: Option<&str>,
        opts: &RequestOptions,
    ) -> Result<TestClock> {
        self.0
            .post(
                "/v1/test_clocks",
                &json!({ "frozen_time": frozen_time, "name": name }),
                opts,
            )
            .await
    }
    /// Read a test clock.
    pub async fn retrieve(&self, id: &str) -> Result<TestClock> {
        self.0
            .get(&format!("/v1/test_clocks/{}", path_id(id)?), &[])
            .await
    }
    /// Advance to `to`: runs every clock-bound job and fires every webhook.
    pub async fn advance(&self, id: &str, to: &str) -> Result<TestClock> {
        self.0
            .post(
                &format!("/v1/test_clocks/{}/advance", path_id(id)?),
                &json!({ "to": to }),
                &RequestOptions::default(),
            )
            .await
    }
    /// Delete a test clock.
    pub async fn delete(&self, id: &str) -> Result<Value> {
        self.0
            .delete(&format!("/v1/test_clocks/{}", path_id(id)?))
            .await
    }
    /// Make a charge `succeed`, `fail` or `dispute`.
    pub async fn simulate_charge(&self, id: &str, action: &str) -> Result<Value> {
        if action.is_empty() || !action.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            return Err(Error::Config(
                "the simulation is one word: succeed, fail or dispute".into(),
            ));
        }
        self.0
            .post(
                &format!("/v1/simulations/charges/{}/{}", path_id(id)?, enc(action)),
                &json!({}),
                &RequestOptions::default(),
            )
            .await
    }
}
