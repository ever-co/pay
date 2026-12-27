// SPDX-License-Identifier: Apache-2.0
//! The MCP server end to end over HTTP: the `tools/list` snapshot, the protocol edges, and
//! `tools/call` against a stub Ever Pay API that records what it was sent.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use serde_json::{Value, json};

/// Where the tests say the MCP server is reached publicly.
const PUBLIC: &str = "https://pay.example";

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    headers: HeaderMap,
    body: String,
}

/// Records every call except `GET /auth/me`, which it answers itself (counted in `me_calls`) from
/// the bearer: what `credential_for` says the key is, or 401.
#[derive(Clone, Default)]
struct Stub {
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Arc<Mutex<VecDeque<(u16, Value)>>>,
    me_calls: Arc<AtomicUsize>,
}

/// What `GET /auth/me` says each test key is (the server's `credential` member).
fn credential_for(key: &str) -> Option<Value> {
    Some(match key {
        "rk_test_agent" => {
            json!({ "kind": "restricted", "livemode": false, "agent": true, "mandate": "mnd_01A", "scopes": ["read", "flows:write", "money:write"] })
        }
        "sk_test_x" => {
            json!({ "kind": "secret", "livemode": false, "agent": false, "mandate": null, "scopes": ["*"] })
        }
        "rk_live_star" => {
            json!({ "kind": "restricted", "livemode": true, "agent": false, "mandate": null, "scopes": ["*"] })
        }
        "rk_live_agent" => {
            json!({ "kind": "restricted", "livemode": true, "agent": true, "mandate": "mnd_01A", "scopes": ["read", "flows:write", "money:write"] })
        }
        "rk_live_agent_unbound" => {
            json!({ "kind": "restricted", "livemode": true, "agent": true, "mandate": null, "scopes": ["read", "flows:write"] })
        }
        "live_session" => json!({ "kind": "session", "livemode": true }),
        _ => return None,
    })
}

impl Stub {
    fn reply(&self, status: u16, body: Value) {
        self.replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back((status, body));
    }
    fn seen(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

async fn serve(app: Router) -> String {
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

async fn stub_api() -> (Stub, String) {
    let stub = Stub::default();
    let s = stub.clone();
    let app = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let s = s.clone();
            async move {
                if uri.path() == "/auth/me" {
                    s.me_calls.fetch_add(1, Ordering::SeqCst);
                    let key = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.strip_prefix("Bearer "))
                        .unwrap_or_default();
                    return match credential_for(key) {
                        Some(c) => (
                            StatusCode::OK,
                            axum::Json(json!({ "object": "session", "credential": c })),
                        )
                            .into_response(),
                        None => (
                            StatusCode::UNAUTHORIZED,
                            axum::Json(json!({ "type": "https://pay-app.ever.co/errors/unauthorized", "title": "unauthorized", "status": 401, "detail": "no such key", "slug": "unauthorized" })),
                        )
                            .into_response(),
                    };
                }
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
                    .unwrap_or((500, json!({})));
                (
                    StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                    axum::Json(body),
                )
                    .into_response()
            }
        },
    );
    let base = serve(app).await;
    (stub, base)
}

async fn mcp() -> (Stub, String) {
    let (stub, api) = stub_api().await;
    let base = serve(ever_pay_mcp::router(api, PUBLIC.to_string())).await;
    (stub, format!("{base}/mcp"))
}

async fn rpc(
    url: &str,
    key: Option<&str>,
    msg: &Value,
) -> (u16, Value, reqwest::header::HeaderMap) {
    let mut rb = reqwest::Client::new()
        .post(url)
        .header("accept", "application/json, text/event-stream")
        .json(msg);
    if let Some(k) = key {
        rb = rb.bearer_auth(k);
    }
    let res = rb.send().await.unwrap_or_else(|e| panic!("send: {e}"));
    let status = res.status().as_u16();
    let headers = res.headers().clone();
    let text = res.text().await.unwrap_or_default();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::Null),
        headers,
    )
}

fn call(id: u64, name: &str, args: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } })
}

fn header(s: &Seen, name: &str) -> Option<String> {
    s.headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn flow_json(status: &str) -> Value {
    json!({
        "id": "flow_01TEST", "object": "flow", "status": status, "paused_reason": null,
        "rate": { "amount": "120.00", "currency": "USD", "per": "hour", "rate_exact": { "num": "10", "den": "3" } },
        "accrued": { "amount": "0.00", "currency": "USD", "as_of": "2026-11-06T00:00:00Z" },
        "charged": { "amount": "0.00", "currency": "USD", "through": null },
        "next_charge": { "at": "2026-11-06T01:00:00Z", "amount": { "amount": "120.00", "currency": "USD", "minor": 12000 }, "kind": "capture" },
        "fees": { "ever": { "per_second": "0.000167", "per_hour": "0.60", "currency": "USD", "rate_exact": { "num": "1", "den": "60" } }, "application": null, "surcharge": null, "rail": [] }
    })
}

#[tokio::test]
async fn tools_list_matches_the_snapshot() {
    let (_, url) = mcp().await;
    let (status, v, headers) = rpc(
        &url,
        None,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        headers
            .get("mcp-protocol-version")
            .and_then(|h| h.to_str().ok()),
        Some(ever_pay_mcp::PROTOCOL_VERSION)
    );
    let result = &v["result"];
    assert_eq!(result["ttlMs"], 3_600_000);
    assert_eq!(result["cacheScope"], "server");
    let names: Vec<&str> = result["tools"]
        .as_array()
        .map(|a| a.iter().filter_map(|t| t["name"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(names.len(), 16);
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/snapshots/tools_list.json"
    );
    let pretty = format!(
        "{}\n",
        serde_json::to_string_pretty(result).unwrap_or_default()
    );
    if std::env::var("UPDATE_SNAPSHOTS").is_ok() {
        std::fs::write(path, &pretty).unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    let want = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{path}: {e} (run with UPDATE_SNAPSHOTS=1 to create it)"));
    assert_eq!(
        pretty.replace("\r\n", "\n"),
        want.replace("\r\n", "\n"),
        "tools/list changed: review it, then UPDATE_SNAPSHOTS=1"
    );
    // deterministic: the same answer twice
    let (_, again, _) = rpc(
        &url,
        None,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    )
    .await;
    assert_eq!(again["result"], v["result"]);
}

#[tokio::test]
async fn protocol_edges() {
    let (_, url) = mcp().await;
    let (_, v, _) = rpc(&url, None, &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } } })).await;
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(v["result"]["capabilities"]["tools"]["listChanged"], false);
    let (_, v, _) = rpc(&url, None, &json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } })).await;
    assert_eq!(
        v["result"]["protocolVersion"],
        ever_pay_mcp::PROTOCOL_VERSION
    );
    let (_, v, _) = rpc(
        &url,
        None,
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "server/discover" }),
    )
    .await;
    assert_eq!(
        v["result"]["supportedVersions"][0],
        ever_pay_mcp::PROTOCOL_VERSION
    );
    let (_, v, _) = rpc(
        &url,
        None,
        &json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" }),
    )
    .await;
    assert_eq!(v["result"], json!({}));
    let (status, _, _) = rpc(
        &url,
        None,
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    assert_eq!(status, 202);
    let (_, v, _) = rpc(
        &url,
        None,
        &json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }),
    )
    .await;
    assert_eq!(v["error"]["code"], -32601);
    let (_, v, _) = rpc(
        &url,
        Some("sk_test_x"),
        &call(6, "ever_pay_no_such_tool", json!({})),
    )
    .await;
    assert_eq!(v["error"]["code"], -32602);
    let r = reqwest::Client::new()
        .get(&url)
        .send()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.status().as_u16(), 405);
    let r = reqwest::Client::new()
        .post(&url)
        .header("mcp-protocol-version", "1999-01-01")
        .json(&json!({ "jsonrpc": "2.0", "id": 7, "method": "ping" }))
        .send()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.status().as_u16(), 400);
    let r = reqwest::Client::new()
        .post(&url)
        .body("{not json")
        .send()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.status().as_u16(), 400);
}

#[tokio::test]
async fn a_call_without_a_key_is_401_with_the_metadata_pointer() {
    let (stub, url) = mcp().await;
    let (status, v, headers) = rpc(&url, None, &call(1, "ever_pay_list_pipes", json!({}))).await;
    assert_eq!(status, 401);
    assert_eq!(v["error"]["code"], -32001);
    let www = headers
        .get("www-authenticate")
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    assert!(www.contains("resource_metadata="), "{www}");
    let (status, _, _) = rpc(
        &url,
        Some("sk_live_abc"),
        &call(2, "ever_pay_list_pipes", json!({})),
    )
    .await;
    assert_eq!(status, 401, "a live secret key is refused");
    assert!(stub.seen().is_empty(), "nothing reached the API");
}

#[tokio::test]
async fn open_flow_forwards_the_key_and_answers_a_summary() {
    let (stub, url) = mcp().await;
    stub.reply(201, flow_json("active"));
    let args = json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": "120.00", "currency": "USD", "per": "hour" }, "cap": { "amount": "50.00", "currency": "USD" }, "idempotency_key": "job-7" });
    let (status, v, _) = rpc(
        &url,
        Some("rk_test_agent"),
        &call(1, "ever_pay_open_flow", args),
    )
    .await;
    assert_eq!(status, 200);
    let r = &v["result"];
    assert_eq!(r["isError"], false);
    assert_eq!(r["structuredContent"]["id"], "flow_01TEST");
    let text = r["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.starts_with("Opened. Flow flow_01TEST is active at 120.00 USD per hour"),
        "{text}"
    );
    let seen = stub.seen();
    assert_eq!(
        (seen[0].method.as_str(), seen[0].path.as_str()),
        ("POST", "/v1/flows")
    );
    assert_eq!(
        header(&seen[0], "authorization").as_deref(),
        Some("Bearer rk_test_agent")
    );
    assert_eq!(
        header(&seen[0], "idempotency-key").as_deref(),
        Some("job-7")
    );
    let sent: Value = serde_json::from_str(&seen[0].body).unwrap_or_default();
    assert_eq!(
        sent,
        json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": "120.00", "currency": "USD", "per": "hour" }, "cap": { "amount": "50.00", "currency": "USD" } })
    );
}

#[tokio::test]
async fn above_the_mandate_a_person_approves_then_the_retry_carries_the_approval() {
    let (stub, url) = mcp().await;
    stub.reply(403, json!({ "type": "https://pay-app.ever.co/errors/confirmation_required", "title": "confirmation required", "status": 403, "detail": "this flow is above the mandate's confirmation threshold of 50.00", "slug": "confirmation_required", "approval": "apr_01X", "confirmation_url": "https://pay-app.ever.co/approvals/apr_01X" }));
    stub.reply(201, flow_json("active"));
    let args = json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": "100.00", "currency": "USD", "per": "hour" }, "cap": { "amount": "100.00", "currency": "USD" }, "idempotency_key": "job-8" });
    let (_, v, _) = rpc(
        &url,
        Some("rk_test_agent"),
        &call(1, "ever_pay_open_flow", args.clone()),
    )
    .await;
    let r = &v["result"];
    assert_eq!(r["resultType"], "input_required");
    assert_eq!(r["isError"], false);
    assert_eq!(r["structuredContent"]["approval"], "apr_01X");
    assert_eq!(
        r["structuredContent"]["confirmation_url"],
        "https://pay-app.ever.co/approvals/apr_01X"
    );
    assert_eq!(
        r["inputRequests"]["approval"]["params"]["url"],
        "https://pay-app.ever.co/approvals/apr_01X"
    );
    // the multi-round-trip retry: the same arguments plus the client's input response
    let retry = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "ever_pay_open_flow", "arguments": args, "inputResponses": { "approval": { "action": "accept", "content": { "approval_token": "once-only" } } }, "requestState": "apr_01X" } });
    let (_, v, _) = rpc(&url, Some("rk_test_agent"), &retry).await;
    assert_eq!(v["result"]["isError"], false);
    let seen = stub.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        header(&seen[1], "ever-pay-approval").as_deref(),
        Some("once-only")
    );
    assert_ne!(
        header(&seen[1], "idempotency-key"),
        header(&seen[0], "idempotency-key"),
        "the approved retry is not answered with the stored refusal"
    );
}

#[tokio::test]
async fn refusals_are_tool_errors_the_model_can_act_on() {
    let (stub, url) = mcp().await;
    stub.reply(409, json!({ "type": "https://pay-app.ever.co/errors/payee_not_connected", "title": "payee not connected", "status": 409, "detail": "the payee has not connected their own payment account on this pipe's rail", "slug": "payee_not_connected", "connect_session_url": "/v1/payees/pye_01B/connect/sessions" }));
    let args = json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": "1.00", "currency": "USD", "per": "hour" } });
    let (_, v, _) = rpc(
        &url,
        Some("sk_test_x"),
        &call(1, "ever_pay_open_flow", args),
    )
    .await;
    let r = &v["result"];
    assert_eq!(r["isError"], true);
    assert_eq!(r["structuredContent"]["slug"], "payee_not_connected");
    assert_eq!(
        r["structuredContent"]["connect_session_url"],
        "/v1/payees/pye_01B/connect/sessions"
    );
    let (_, v, _) = rpc(
        &url,
        Some("sk_test_x"),
        &call(2, "ever_pay_get_flow", json!({})),
    )
    .await;
    assert_eq!(
        v["result"]["isError"], true,
        "a missing argument is a tool error"
    );
}

#[tokio::test]
async fn receipts_and_next_charge_read_the_right_routes() {
    let (stub, url) = mcp().await;
    stub.reply(200, json!({ "object": "list", "data": [{ "id": "chg_1", "kind": "capture" }], "has_more": false, "next_cursor": null }));
    stub.reply(200, json!({ "object": "list", "data": [{ "id": "chk_1" }], "has_more": false, "next_cursor": null }));
    stub.reply(200, flow_json("active"));
    let (_, v, _) = rpc(
        &url,
        Some("sk_test_x"),
        &call(1, "ever_pay_get_receipts", json!({ "flow": "flow_01TEST" })),
    )
    .await;
    assert_eq!(
        v["result"]["structuredContent"]["charges"][0]["id"],
        "chg_1"
    );
    assert_eq!(
        v["result"]["structuredContent"]["checkpoints"][0]["id"],
        "chk_1"
    );
    let (_, v, _) = rpc(
        &url,
        Some("sk_test_x"),
        &call(
            2,
            "ever_pay_get_next_charge",
            json!({ "flow": "flow_01TEST" }),
        ),
    )
    .await;
    assert_eq!(
        v["result"]["structuredContent"]["next_charge"]["kind"],
        "capture"
    );
    let paths: Vec<String> = stub
        .seen()
        .iter()
        .map(|s| format!("{} {}", s.method, s.path))
        .collect();
    assert_eq!(
        paths,
        [
            "GET /v1/flows/flow_01TEST/charges",
            "GET /v1/flows/flow_01TEST/checkpoints",
            "GET /v1/flows/flow_01TEST"
        ]
    );
}

// ── what a caller cannot make the server do: keys, arguments, bounds, retries ─────────────────

fn open_args() -> Value {
    json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": "1.00", "currency": "USD", "per": "hour" } })
}

fn pay_for_args() -> Value {
    json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": "1.00", "currency": "USD", "per": "hour" }, "max_amount": { "amount": "5.00", "currency": "USD" }, "description": "one report" })
}

#[tokio::test]
async fn live_keys_run_tools_only_as_agent_keys_bound_to_a_mandate() {
    let (stub, url) = mcp().await;
    // a live restricted key with every scope but no mandate is refused: it could move money
    for key in ["rk_live_star", "rk_live_agent_unbound", "live_session"] {
        let (status, v, _) =
            rpc(&url, Some(key), &call(1, "ever_pay_open_flow", open_args())).await;
        assert_eq!(status, 403, "{key}");
        assert_eq!(v["error"]["code"], -32001, "{key}");
        let msg = v["error"]["message"].as_str().unwrap_or_default();
        assert!(msg.contains("agent key bound to a mandate"), "{msg}");
    }
    assert!(stub.seen().is_empty(), "no tool reached the API");
    // an agent key bound to a mandate runs, live or test
    stub.reply(201, flow_json("active"));
    stub.reply(201, flow_json("active"));
    for key in ["rk_live_agent", "rk_test_agent"] {
        let (status, v, _) =
            rpc(&url, Some(key), &call(2, "ever_pay_open_flow", open_args())).await;
        assert_eq!(status, 200, "{key}");
        assert_eq!(v["result"]["isError"], false, "{key}");
    }
    // and so does any test key
    stub.reply(
        200,
        json!({ "object": "list", "data": [], "has_more": false }),
    );
    let (status, v, _) = rpc(
        &url,
        Some("sk_test_x"),
        &call(3, "ever_pay_list_pipes", json!({})),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(v["result"]["isError"], false);
    assert_eq!(stub.seen().len(), 3);
}

#[tokio::test]
async fn the_answer_about_a_key_is_reused_and_an_unknown_key_is_401() {
    let (stub, url) = mcp().await;
    for i in 0..3 {
        stub.reply(
            200,
            json!({ "object": "list", "data": [], "has_more": false }),
        );
        rpc(
            &url,
            Some("sk_test_x"),
            &call(i, "ever_pay_list_pipes", json!({})),
        )
        .await;
    }
    assert_eq!(
        stub.me_calls.load(Ordering::SeqCst),
        1,
        "one /auth/me per key per minute"
    );
    let (status, v, headers) = rpc(
        &url,
        Some("sk_test_nobody"),
        &call(9, "ever_pay_list_pipes", json!({})),
    )
    .await;
    assert_eq!(status, 401);
    assert_eq!(v["error"]["code"], -32001);
    assert!(headers.get("www-authenticate").is_some());
    assert_eq!(stub.me_calls.load(Ordering::SeqCst), 2);
    assert_eq!(stub.seen().len(), 3, "the unknown key ran nothing");
}

#[tokio::test]
async fn pay_for_needs_max_amount_and_every_tool_checks_its_arguments() {
    let (stub, url) = mcp().await;
    let mut no_cap = pay_for_args();
    no_cap.as_object_mut().map(|m| m.remove("max_amount"));
    let (_, v, _) = rpc(
        &url,
        Some("rk_test_agent"),
        &call(1, "ever_pay_pay_for", no_cap),
    )
    .await;
    assert_eq!(v["result"]["isError"], true);
    assert_eq!(
        v["result"]["structuredContent"]["slug"],
        "invalid_arguments"
    );
    assert_eq!(v["result"]["structuredContent"]["param"], "max_amount");
    let bad = [
        (
            "ever_pay_open_flow",
            json!({ "payer": "pyr_01A", "payee": "pye_01B" }),
            "rate",
        ),
        (
            "ever_pay_open_flow",
            json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": 1, "currency": "USD", "per": "hour" } }),
            "rate.amount",
        ),
        (
            "ever_pay_open_flow",
            json!({ "payer": "pyr_01A", "payee": "pye_01B", "rate": { "amount": "1.00", "currency": "USD", "per": "hour" }, "metadata": { "x": 1 } }),
            "metadata",
        ),
        (
            "ever_pay_get_flow",
            json!({ "flow": "flow_1/../../api_keys" }),
            "flow",
        ),
        ("ever_pay_get_flow", json!({ "flow": "pye_01B" }), "flow"),
        ("ever_pay_list_events", json!({ "limit": "all" }), "limit"),
        ("ever_pay_get_flow", json!("flow_01A"), "arguments"),
    ];
    for (tool, args, param) in bad {
        let (_, v, _) = rpc(&url, Some("rk_test_agent"), &call(2, tool, args)).await;
        assert_eq!(v["result"]["isError"], true, "{tool} {param}");
        assert_eq!(
            v["result"]["structuredContent"]["param"], param,
            "{tool} {param}"
        );
    }
    assert!(stub.seen().is_empty(), "nothing invalid reached the API");
    assert_eq!(
        stub.me_calls.load(Ordering::SeqCst),
        0,
        "arguments are checked before the key"
    );
    // with the cap it opens, and the cap is what the flow is opened with
    stub.reply(201, flow_json("active"));
    let (_, v, _) = rpc(
        &url,
        Some("rk_test_agent"),
        &call(3, "ever_pay_pay_for", pay_for_args()),
    )
    .await;
    assert_eq!(v["result"]["isError"], false);
    let sent: Value = serde_json::from_str(&stub.seen()[0].body).unwrap_or_default();
    assert_eq!(sent["cap"], json!({ "amount": "5.00", "currency": "USD" }));
}

#[tokio::test]
async fn a_huge_for_is_an_error_and_the_server_stays_up() {
    let (stub, url) = mcp().await;
    for d in ["PT9223372036854775807S", "P3000000D"] {
        let mut args = pay_for_args();
        args["for"] = json!(d);
        let (status, v, _) = rpc(
            &url,
            Some("rk_test_agent"),
            &call(1, "ever_pay_pay_for", args),
        )
        .await;
        assert_eq!(status, 200, "{d}");
        assert_eq!(v["result"]["isError"], true, "{d}");
        assert_eq!(v["result"]["structuredContent"]["param"], "for", "{d}");
    }
    assert!(stub.seen().is_empty());
    let (status, v, _) = rpc(
        &url,
        None,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
    )
    .await;
    assert_eq!(status, 200, "still answering");
    assert_eq!(v["result"], json!({}));
}

#[tokio::test]
async fn batches_and_bodies_are_bounded() {
    let (stub, url) = mcp().await;
    let ping = |i: u64| json!({ "jsonrpc": "2.0", "id": i, "method": "ping" });
    let eleven: Vec<Value> = (0..11).map(ping).collect();
    let (status, v, _) = rpc(&url, None, &Value::Array(eleven)).await;
    assert_eq!(status, 400);
    assert_eq!(v["error"]["code"], -32600);
    let (status, _, _) = rpc(&url, None, &json!([])).await;
    assert_eq!(status, 400);
    let two_calls = json!([
        call(1, "ever_pay_list_pipes", json!({})),
        call(2, "ever_pay_list_pipes", json!({}))
    ]);
    let (status, v, _) = rpc(&url, Some("sk_test_x"), &two_calls).await;
    assert_eq!(status, 400);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("at most one tools/call")
    );
    assert!(stub.seen().is_empty());
    let (status, v, _) = rpc(&url, None, &json!([ping(1), ping(2)])).await;
    assert_eq!(status, 200);
    assert_eq!(v.as_array().map(Vec::len), Some(2));
    // 64 KiB is the most a request may carry
    let big = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping", "params": { "pad": "x".repeat(ever_pay_mcp::MAX_BODY_BYTES) } });
    let (status, _, _) = rpc(&url, None, &big).await;
    assert_eq!(status, 413);
}

#[tokio::test]
async fn the_server_never_retries_a_call() {
    let (stub, url) = mcp().await;
    stub.reply(503, json!({ "type": "x", "title": "internal error", "status": 503, "detail": "later", "slug": "internal_error" }));
    stub.reply(201, flow_json("active"));
    let (_, v, _) = rpc(
        &url,
        Some("rk_test_agent"),
        &call(1, "ever_pay_open_flow", open_args()),
    )
    .await;
    assert_eq!(v["result"]["isError"], true);
    assert_eq!(stub.seen().len(), 1, "one attempt, no retry");
}

#[tokio::test]
async fn the_public_origin_is_named_and_the_api_address_never_is() {
    let (stub, api) = stub_api().await;
    let base = serve(ever_pay_mcp::router(api.clone(), PUBLIC.to_string())).await;
    let meta: Value = reqwest::get(format!("{base}/.well-known/oauth-protected-resource/mcp"))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .json()
        .await
        .unwrap_or_default();
    assert_eq!(meta["resource"], format!("{PUBLIC}/mcp"));
    let (status, _, headers) = rpc(
        &format!("{base}/mcp"),
        None,
        &call(1, "ever_pay_list_pipes", json!({})),
    )
    .await;
    assert_eq!(status, 401);
    let www = headers
        .get("www-authenticate")
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    assert!(www.contains(PUBLIC), "{www}");
    assert!(!www.contains(api.trim_start_matches("http://")), "{www}");
    drop(stub);
    // an API that does not answer: a plain message, without its address
    let gone = serve(ever_pay_mcp::router(
        "http://127.0.0.1:1".to_string(),
        PUBLIC.to_string(),
    ))
    .await;
    let res = reqwest::Client::new()
        .post(format!("{gone}/mcp"))
        .bearer_auth("sk_test_x")
        .json(&call(2, "ever_pay_list_pipes", json!({})))
        .send()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let text = res.text().await.unwrap_or_default();
    assert!(text.contains("the Ever Pay API did not answer"), "{text}");
    assert!(!text.contains("127.0.0.1"), "{text}");
}
