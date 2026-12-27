// SPDX-License-Identifier: Apache-2.0
//! The client against recorded JSON (`tests/fixtures/`, recorded from a live server on the fake
//! rail, shown-once values redacted) and against a stub HTTP server.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use ever_pay_client::*;

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Decode a fixture into `T`, re-encode it, and check nothing was lost (the `extra` maps keep what
/// the type does not name).
fn round_trip<T: DeserializeOwned + Serialize>(name: &str) -> T {
    let raw: Value = serde_json::from_str(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let typed: T = serde_json::from_value(raw.clone())
        .unwrap_or_else(|e| panic!("{name} does not decode: {e}"));
    let back = serde_json::to_value(&typed).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(
        strip_nulls(back),
        strip_nulls(raw),
        "{name} lost members on the round trip"
    );
    typed
}

fn strip_nulls(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, strip_nulls(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(strip_nulls).collect()),
        other => other,
    }
}

#[test]
fn recorded_objects_decode_and_round_trip() {
    let flow: Flow = round_trip("flow");
    assert_eq!(flow.status, "active");
    assert_eq!(
        flow.rate.rate_exact,
        RateExact {
            num: "10".into(),
            den: "3".into()
        }
    );
    assert_eq!(flow.fees.ever.per_hour, "0.60");
    assert_eq!(
        flow.fees.application.as_ref().map(|a| a.per_hour.as_str()),
        Some("12.00")
    );
    assert_eq!(flow.sync.state, "accruing");
    assert_eq!(
        flow.next_charge.as_ref().map(|n| n.kind.as_str()),
        Some("capture")
    );
    let closed: Flow = round_trip("flow_closed");
    assert_eq!(closed.status, "closed");
    let payee: Payee = round_trip("payee");
    assert_eq!(payee.standing, "needs_connect");
    let payer: Payer = round_trip("payer");
    assert_eq!(payer.payment_methods.len(), 1);
    let charges: List<Charge> = round_trip("flow_charges");
    assert_eq!(
        charges.data.first().map(|c| c.kind.as_str()),
        Some("authorize")
    );
    let cps: List<Checkpoint> = round_trip("flow_checkpoints");
    assert_eq!(cps.data.first().map(|c| c.reason.as_str()), Some("close"));
    let quote: FlowQuote = round_trip("flow_quote");
    assert!(quote.fees.surcharge.is_some());
    let bal: PayeeBalance = round_trip("payee_balance");
    assert_eq!(bal.live.len(), 1);
    let _: List<Event> = round_trip("events_list");
    let _: List<Pipe> = round_trip("pipes_list");
    let _: HostedSessionLink = round_trip("connect_session");
    let _: HostedSession = round_trip("hosted_session_complete");
    let _: Mandate = round_trip("mandate");
    let key: ApiKey = round_trip("api_key");
    assert!(key.agent);
    let _: TestClock = round_trip("test_clock");
    let _: WebhookEndpoint = round_trip("webhook_endpoint");
    let p: Problem = round_trip("problem_payee_not_connected");
    assert_eq!(p.slug, "payee_not_connected");
    assert!(p.field("connect_session_url").is_some());
}

#[test]
fn no_fee_is_a_percentage() {
    for name in ["flow", "flow_closed", "flow_quote", "payee_balance"] {
        let text = fixture(name).to_lowercase();
        assert!(
            !text.contains("percent") && !text.contains("bps") && !text.contains("\"pct"),
            "{name}"
        );
    }
}

// ── a stub server ──────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    headers: HeaderMap,
    body: String,
}

#[derive(Clone, Default)]
struct Stub {
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Arc<Mutex<VecDeque<(u16, String)>>>,
}

impl Stub {
    fn reply(&self, status: u16, body: impl Into<String>) {
        self.replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back((status, body.into()));
    }
    fn seen(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
    async fn start(&self) -> String {
        let s = self.clone();
        let app = Router::new().fallback(
            move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
                let s = s.clone();
                async move {
                    s.seen
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(Seen {
                            method: method.to_string(),
                            path: uri.to_string(),
                            headers,
                            body: String::from_utf8_lossy(&body).into_owned(),
                        });
                    let (status, body) = s
                        .replies
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .pop_front()
                        .unwrap_or((500, "{}".into()));
                    let ct = if status >= 400 {
                        "application/problem+json"
                    } else {
                        "application/json"
                    };
                    (
                        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                        [("content-type", ct)],
                        body,
                    )
                        .into_response()
                }
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap_or_else(|e| panic!("bind: {e}"));
        let addr = listener
            .local_addr()
            .unwrap_or_else(|e| panic!("addr: {e}"));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }
}

fn header(s: &Seen, name: &str) -> Option<String> {
    s.headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

#[tokio::test]
async fn posts_carry_the_key_the_version_and_an_idempotency_key() -> Result<()> {
    let stub = Stub::default();
    let base = stub.start().await;
    stub.reply(201, fixture("payee"));
    stub.reply(201, fixture("flow"));
    stub.reply(200, fixture("flow"));
    let pay = Client::new("sk_test_stub", &base)?;
    let p = pay
        .payees()
        .create(
            &CreatePayee {
                name: "Alice".into(),
                ..CreatePayee::default()
            },
            &RequestOptions::default(),
        )
        .await?;
    assert_eq!(p.name, "Alice");
    let body = OpenFlow::new("pyr_1", "pye_1", RateInput::per_hour("120.00", "USD"));
    pay.flows()
        .open(
            &body,
            &RequestOptions::key("contract-42").with_approval("approved-once"),
        )
        .await?;
    pay.flows().retrieve("flow_1").await?;
    let seen = stub.seen();
    assert_eq!(seen.len(), 3);
    assert_eq!(
        (seen[0].method.as_str(), seen[0].path.as_str()),
        ("POST", "/v1/payees")
    );
    assert_eq!(
        header(&seen[0], "authorization").as_deref(),
        Some("Bearer sk_test_stub")
    );
    assert_eq!(
        header(&seen[0], "ever-pay-version").as_deref(),
        Some(API_VERSION)
    );
    assert_eq!(
        header(&seen[0], "idempotency-key").map(|k| k.len()),
        Some(36)
    );
    assert_eq!(
        serde_json::from_str::<Value>(&seen[0].body).ok(),
        Some(json!({ "name": "Alice" }))
    );
    assert_eq!(
        header(&seen[1], "idempotency-key").as_deref(),
        Some("contract-42")
    );
    assert_eq!(
        header(&seen[1], "ever-pay-approval").as_deref(),
        Some("approved-once")
    );
    let sent: Value = serde_json::from_str(&seen[1].body).unwrap_or_default();
    assert_eq!(
        sent,
        json!({ "payer": "pyr_1", "payee": "pye_1", "rate": { "amount": "120.00", "currency": "USD", "per": "hour" } })
    );
    assert_eq!(header(&seen[2], "idempotency-key"), None);
    Ok(())
}

#[tokio::test]
async fn retries_5xx_with_the_same_key_and_types_problems() -> Result<()> {
    let stub = Stub::default();
    let base = stub.start().await;
    stub.reply(503, r#"{"type":"x","title":"internal error","status":503,"detail":"later","slug":"internal_error"}"#);
    stub.reply(200, fixture("flow_closed"));
    stub.reply(409, fixture("problem_payee_not_connected"));
    stub.reply(403, json!({ "type": "https://pay-app.ever.co/errors/confirmation_required", "title": "confirmation required", "status": 403, "detail": "above the threshold", "slug": "confirmation_required", "approval": "apr_1", "confirmation_url": "http://dash/approvals/apr_1" }).to_string());
    stub.reply(422, fixture("problem_invalid_request"));
    let pay = Client::new("sk_test_stub", &base)?.with_max_retries(1);
    let closed = pay
        .flows()
        .close("flow_1", &RequestOptions::default())
        .await?;
    assert_eq!(closed.status, "closed");
    let body = OpenFlow::new("pyr_1", "pye_1", RateInput::per_hour("1.00", "USD"));
    let e = pay
        .flows()
        .open(&body, &RequestOptions::default())
        .await
        .err()
        .ok_or_else(|| Error::Config("expected an error".into()))?;
    assert_eq!(e.slug(), "payee_not_connected");
    assert_eq!(e.status(), Some(409));
    assert!(
        e.problem()
            .and_then(|p| p.field("connect_session_url"))
            .is_some()
    );
    let e = pay
        .flows()
        .open(&body, &RequestOptions::default())
        .await
        .err()
        .ok_or_else(|| Error::Config("expected an error".into()))?;
    assert!(e.is_confirmation_required());
    assert_eq!(e.approval(), Some("apr_1"));
    assert_eq!(e.confirmation_url(), Some("http://dash/approvals/apr_1"));
    let e = pay
        .flows()
        .open(&body, &RequestOptions::default())
        .await
        .err()
        .ok_or_else(|| Error::Config("expected an error".into()))?;
    assert_eq!(e.problem().and_then(|p| p.param.as_deref()), Some("payee"));
    let seen = stub.seen();
    assert_eq!(
        header(&seen[0], "idempotency-key"),
        header(&seen[1], "idempotency-key"),
        "a retry reuses the key"
    );
    Ok(())
}

#[tokio::test]
async fn the_live_stream_parses_frames() -> Result<()> {
    let stub = Stub::default();
    let base = stub.start().await;
    let sync = serde_json::from_str::<Value>(&fixture("flow"))
        .map(|f| f["sync"].clone())
        .unwrap_or_default();
    stub.reply(200, format!("event: ready\ndata: {{\"topics\":[\"account\"]}}\n\n:keep-alive\n\nevent: sync\nid: 1\ndata: {sync}\n\nevent: event\nid: 2\ndata: {{\"type\":\"flow.paused\"}}\n\n"));
    let pay = Client::new("sk_test_stub", &base)?;
    let mut s = pay.live(&["account"], Some("0")).await?;
    use futures::StreamExt;
    let mut got = vec![];
    while let Some(m) = s.next().await {
        got.push(m?);
    }
    assert_eq!(
        got.iter().map(|m| m.event.as_str()).collect::<Vec<_>>(),
        ["ready", "sync", "event"]
    );
    let typed: Sync =
        serde_json::from_value(got[1].data.clone()).map_err(|e| Error::Decode(e.to_string()))?;
    assert_eq!(typed.state, "accruing");
    let seen = stub.seen();
    assert_eq!(seen[0].path, "/v1/live?topics=account");
    assert_eq!(header(&seen[0], "last-event-id").as_deref(), Some("0"));
    Ok(())
}

#[test]
fn bad_configuration_is_refused() {
    assert!(Client::new("", "http://x").is_err());
    assert!(Client::new("sk_test_x", "localhost:8790").is_err());
}

// ── the key stays on its origin ───────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_path_that_would_leave_the_origin_is_refused_before_anything_is_sent() -> Result<()> {
    // the API the client is for, and a second server that must never see the key
    let api = Stub::default();
    let base = api.start().await;
    let elsewhere = Stub::default();
    let other = elsewhere.start().await;
    let other_authority = other.trim_start_matches("http://");
    let pay = Client::new("sk_test_stub", base.replace("127.0.0.1", "localhost"))?;
    for path in [
        // `http://localhost:1234` + `@127.0.0.1:5678/…` is a URL whose host is 127.0.0.1
        format!("@{other_authority}/collect?demo=env-value-123"),
        format!("//{other_authority}/collect"),
        format!("/\\{other_authority}/collect"),
        "v1/flows".to_string(),
        "/v1/flows two".to_string(),
        "/v1/flows\n".to_string(),
    ] {
        let e = pay
            .request_value(Method::GET, &path, &[], None, &RequestOptions::default())
            .await
            .err()
            .ok_or_else(|| Error::Config(format!("{path:?} was sent")))?;
        assert_eq!(e.slug(), "client_config", "{path:?}");
        assert!(
            !e.to_string().contains("env-value-123"),
            "the refusal does not echo the path"
        );
    }
    assert!(elsewhere.seen().is_empty(), "the other server saw nothing");
    assert!(api.seen().is_empty(), "nothing was sent at all");
    // an ordinary path still works
    api.reply(200, "{}");
    pay.meta().await?;
    assert_eq!(api.seen().len(), 1);
    Ok(())
}

#[tokio::test]
async fn ids_that_are_not_ever_pay_ids_are_refused() -> Result<()> {
    let stub = Stub::default();
    let base = stub.start().await;
    let pay = Client::new("sk_test_stub", &base)?;
    for bad in [
        "",
        "flow_",
        "_01J",
        "FLOW_01J",
        "../api_keys",
        "flow_1/close",
        "flow_1?x=1",
        "flow_1#x",
        "flow_01J..",
        "flow_01J%2F",
        "flow 1",
    ] {
        assert!(!is_valid_id(bad), "{bad:?}");
        let e = pay
            .flows()
            .retrieve(bad)
            .await
            .err()
            .ok_or_else(|| Error::Config(format!("{bad:?} was sent")))?;
        assert_eq!(e.slug(), "client_config", "{bad:?}");
    }
    assert!(
        pay.flows()
            .close("flow_1/../../api_keys", &RequestOptions::default())
            .await
            .is_err()
    );
    assert!(
        pay.test_clocks()
            .simulate_charge("chg_1", "../x")
            .await
            .is_err()
    );
    assert!(stub.seen().is_empty(), "nothing was sent");
    for good in ["flow_1", "pye_01M6QPN9AJYPM2NB7N0K2D89C8", "cs_ABC123"] {
        assert!(is_valid_id(good), "{good}");
    }
    Ok(())
}

#[test]
fn the_key_never_shows_in_debug() -> Result<()> {
    let pay = Client::new("sk_test_SuperSecretValue", "http://localhost:8790")?;
    let shown = format!("{pay:?}");
    assert!(!shown.contains("SuperSecretValue"), "{shown}");
    assert!(shown.contains("sk_test_[redacted]"), "{shown}");
    let odd = Client::new("SuperSecretValue", "http://localhost:8790")?;
    assert!(!format!("{odd:?}").contains("SuperSecretValue"));
    Ok(())
}

#[test]
fn an_origin_with_a_user_name_query_or_fragment_is_refused() {
    for base in [
        "http://user:pw@localhost:8790",
        "http://localhost:8790?x=1",
        "http://localhost:8790#x",
        "http://",
        "ftp://localhost",
    ] {
        assert!(Client::new("sk_test_x", base).is_err(), "{base}");
    }
}
