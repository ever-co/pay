// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-mcp` — the MCP server of Ever Pay (spec 007 FR-043, doc 08 §8).
//!
//! Streamable HTTP, **stateless** (MCP revision `2026-07-28`): every request is a
//! `POST /mcp` carrying one JSON-RPC message and is answered with one JSON body; no session id, no
//! server-initiated stream (`GET /mcp` is `405`). Methods: `initialize` (for clients on earlier
//! revisions), `server/discover`, `ping`, `tools/list` (deterministic, with `ttlMs` and
//! `cacheScope`) and `tools/call`. The server holds no credential: each `tools/call` forwards the
//! caller's `Authorization: Bearer …` to the Ever Pay REST API, so a restricted agent key bound to
//! a mandate is enforced by the API exactly as for any REST call. A `403 confirmation_required`
//! comes back as a tool result with `resultType: "input_required"`, the `confirmation_url` and the
//! `approval` id: a person approves, the agent calls again with `approval_token`.
//!
//! Before a tool runs, the server asks the API what the key is (`GET /auth/me`, the answer kept for
//! 60 seconds per key, by its SHA-256): a live key runs tools only when it is an agent key bound
//! to a mandate; test keys always run. Every tool's arguments are checked against its declared
//! input schema first. A request body is at most 64 KiB; a batch holds at most ten messages and at
//! most one `tools/call`; the server never retries a call to the API.
//!
//! Mount with [`router`]: its routes are absolute (`/mcp` and
//! `/.well-known/oauth-protected-resource/mcp`), so `merge` it into a public router.

pub mod tools;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use ever_pay_client::{Client, Error as ApiError, RequestOptions};
use reqwest::Method;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// The protocol revision this server implements.
pub const PROTOCOL_VERSION: &str = "2026-07-28";
/// Revisions a client may ask for in `initialize` (oldest last).
pub const SUPPORTED_VERSIONS: &[&str] = &["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"];
/// How long a client may cache `tools/list`.
pub const TOOLS_TTL_MS: u64 = 3_600_000;

const INSTRUCTIONS: &str = "Ever Pay pays people and services by the second. A payee connects their own payment account; a payer saves a card or bank account once; a flow pays the payee at a rate while time passes, and the payer is charged for exactly the time used. Use a restricted agent key bound to a mandate, never a secret key. Quote before you open, set a cap, pause when work stops and close when it is done. When a call answers that a person must approve, show them the link and wait; then call again with approval_token.";

/// The largest `/mcp` request body: 64 KiB.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// The most messages one JSON-RPC batch may carry (and at most one of them a `tools/call`).
pub const MAX_BATCH: usize = 10;
/// How long the API's answer about a key (`GET /auth/me`) is reused.
pub const CREDENTIAL_TTL: Duration = Duration::from_secs(60);
/// Keys remembered at once; past this the expired ones go, then all of them.
const CREDENTIAL_CACHE_MAX: usize = 10_000;

/// Said for any failure to reach the API: never the API's address.
const API_UNREACHABLE: &str = "the Ever Pay API did not answer; try again in a moment";
/// Why a live key that is not an agent key bound to a mandate is refused.
const LIVE_NEEDS_MANDATE: &str = "a live key runs tools over MCP only when it is a restricted agent key bound to a mandate, and this one is not; the tool did not run. Create an agent key with a mandate in the dashboard (Developers, API keys), or use a test key";

/// What the API said a key is, by the key's SHA-256, with when it said it.
type CredentialCache = Arc<Mutex<HashMap<[u8; 32], (Instant, Value)>>>;

#[derive(Clone)]
struct McpState {
    /// Where the tools call the REST API (may be an internal loopback address; never shown).
    api_base: String,
    /// The public origin this MCP server is reached at (metadata and `WWW-Authenticate`).
    public_base: String,
    http: reqwest::Client,
    credentials: CredentialCache,
}

/// The MCP router. `api_base` is where the tools call the REST API (e.g. the loopback
/// `http://127.0.0.1:8790`); it is never shown to a caller. `public_base` is the origin callers
/// reach this server at (e.g. `https://pay-app.ever.co`): the protected-resource metadata and the
/// `WWW-Authenticate` challenge name it.
pub fn router(api_base: String, public_base: String) -> Router {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("ever-pay-mcp/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default();
    let state = McpState {
        api_base: api_base.trim_end_matches('/').to_string(),
        public_base: public_base.trim_end_matches('/').to_string(),
        http,
        credentials: Arc::default(),
    };
    Router::new()
        .route("/mcp", post(handle).get(not_allowed).delete(not_allowed))
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

async fn not_allowed() -> Response {
    let mut r = (
        StatusCode::METHOD_NOT_ALLOWED,
        "this MCP server is stateless: POST one JSON-RPC message to /mcp",
    )
        .into_response();
    r.headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    r
}

/// RFC 9728 protected-resource metadata. Rauthy's OAuth authorization server is not wired yet,
/// so the only accepted credential is an Ever Pay API key sent as a bearer header.
async fn protected_resource(State(s): State<McpState>) -> Response {
    axum::Json(json!({
        "resource": format!("{}/mcp", s.public_base),
        "authorization_servers": [],
        "bearer_methods_supported": ["header"],
        "scopes_supported": ["read", "flows:write", "money:write", "payouts:write", "admin"],
        "resource_name": "Ever Pay",
        "resource_documentation": "https://pay-app.ever.co/docs/mcp",
    }))
    .into_response()
}

fn rpc_result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn json_response(status: StatusCode, v: &Value) -> Response {
    let mut r = (status, axum::Json(v)).into_response();
    r.headers_mut().insert(
        "mcp-protocol-version",
        HeaderValue::from_static(PROTOCOL_VERSION),
    );
    r
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let k = v
        .strip_prefix("Bearer ")
        .or_else(|| v.strip_prefix("bearer "))?
        .trim();
    (!k.is_empty()).then(|| k.to_string())
}

fn unauthorized(s: &McpState, id: &Value, why: &str) -> Response {
    let mut r = json_response(StatusCode::UNAUTHORIZED, &rpc_error(id, -32001, why));
    let challenge = format!(
        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\"",
        s.public_base
    );
    if let Ok(h) = HeaderValue::from_str(&challenge) {
        r.headers_mut().insert(header::WWW_AUTHENTICATE, h);
    }
    r
}

async fn handle(State(s): State<McpState>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(v) = headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok())
        && !SUPPORTED_VERSIONS.contains(&v)
    {
        return json_response(
            StatusCode::BAD_REQUEST,
            &rpc_error(
                &Value::Null,
                -32600,
                &format!(
                    "unsupported MCP-Protocol-Version `{v}`; supported: {}",
                    SUPPORTED_VERSIONS.join(", ")
                ),
            ),
        );
    }
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                &rpc_error(&Value::Null, -32700, &format!("parse error: {e}")),
            );
        }
    };
    if let Value::Array(batch) = msg {
        // batches were removed from the protocol; answer a small one anyway, so nothing is lost,
        // but never let one request fan out into many calls to the API
        if batch.is_empty() || batch.len() > MAX_BATCH {
            return json_response(
                StatusCode::BAD_REQUEST,
                &rpc_error(
                    &Value::Null,
                    -32600,
                    &format!(
                        "a batch holds 1 to {MAX_BATCH} messages; send one message per request"
                    ),
                ),
            );
        }
        let calls = batch
            .iter()
            .filter(|m| m.get("method").and_then(Value::as_str) == Some("tools/call"))
            .count();
        if calls > 1 {
            return json_response(
                StatusCode::BAD_REQUEST,
                &rpc_error(
                    &Value::Null,
                    -32600,
                    "a batch may hold at most one tools/call; send each call in its own request",
                ),
            );
        }
        let mut out = vec![];
        for m in batch {
            match one(&s, &headers, m).await {
                Outcome::Reply(v) => out.push(v),
                Outcome::Http(r) => return r,
                Outcome::Accepted => {}
            }
        }
        return if out.is_empty() {
            StatusCode::ACCEPTED.into_response()
        } else {
            json_response(StatusCode::OK, &Value::Array(out))
        };
    }
    match one(&s, &headers, msg).await {
        Outcome::Reply(v) => json_response(StatusCode::OK, &v),
        Outcome::Http(r) => r,
        Outcome::Accepted => StatusCode::ACCEPTED.into_response(),
    }
}

enum Outcome {
    Reply(Value),
    Http(Response),
    Accepted,
}

fn server_info() -> Value {
    json!({ "name": "ever-pay-mcp", "title": "Ever Pay", "version": env!("CARGO_PKG_VERSION"), "websiteUrl": "https://pay-app.ever.co/docs/mcp" })
}

fn capabilities() -> Value {
    json!({ "tools": { "listChanged": false } })
}

async fn one(s: &McpState, headers: &HeaderMap, msg: Value) -> Outcome {
    let Some(method) = msg
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        // a response from the client (we never send requests to it): nothing to do
        return if msg.get("id").is_some()
            && (msg.get("result").is_some() || msg.get("error").is_some())
        {
            Outcome::Accepted
        } else {
            Outcome::Reply(rpc_error(
                msg.get("id").unwrap_or(&Value::Null),
                -32600,
                "invalid request: no method",
            ))
        };
    };
    let Some(id) = msg.get("id").cloned() else {
        // notifications (`notifications/initialized`, `notifications/cancelled`, …)
        return Outcome::Accepted;
    };
    if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Outcome::Reply(rpc_error(
            &id,
            -32600,
            "invalid request: jsonrpc must be \"2.0\"",
        ));
    }
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    match method.as_str() {
        "initialize" => {
            let asked = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION);
            let v = if SUPPORTED_VERSIONS.contains(&asked) {
                asked
            } else {
                PROTOCOL_VERSION
            };
            Outcome::Reply(rpc_result(
                &id,
                json!({ "protocolVersion": v, "capabilities": capabilities(), "serverInfo": server_info(), "instructions": INSTRUCTIONS }),
            ))
        }
        "server/discover" => Outcome::Reply(rpc_result(
            &id,
            json!({ "supportedVersions": SUPPORTED_VERSIONS, "capabilities": capabilities(), "serverInfo": server_info(), "instructions": INSTRUCTIONS }),
        )),
        "ping" => Outcome::Reply(rpc_result(&id, json!({}))),
        "tools/list" => Outcome::Reply(rpc_result(&id, tools_list())),
        "tools/call" => {
            let Some(key) = bearer(headers) else {
                return Outcome::Http(unauthorized(
                    s,
                    &id,
                    "send your Ever Pay API key as `Authorization: Bearer <key>` (a restricted agent key bound to a mandate)",
                ));
            };
            if key.starts_with("sk_live_") {
                return Outcome::Http(unauthorized(
                    s,
                    &id,
                    "a live secret key is never used over MCP: create a restricted agent key bound to a mandate",
                ));
            }
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Outcome::Reply(rpc_error(&id, -32602, "tools/call needs `name`"));
            };
            let Some(def) = tools::definitions().into_iter().find(|t| t.name == name) else {
                return Outcome::Reply(rpc_error(&id, -32602, &format!("unknown tool `{name}`")));
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            // the declared schema is enforced here, not only advertised
            if let Err(bad) = tools::validate(&def.input_schema, &args) {
                return Outcome::Reply(rpc_result(
                    &id,
                    tool_error(
                        &format!("Invalid arguments: {}. Nothing was sent.", bad.message),
                        json!({ "slug": "invalid_arguments", "param": bad.param, "detail": bad.message }),
                    ),
                ));
            }
            let approval = approval_from(&args, params.get("inputResponses"));
            // one attempt per call: a retry is the caller's decision, never a multiplier of theirs
            let client = match Client::with_http(s.http.clone(), key.clone(), s.api_base.clone()) {
                Ok(c) => c.with_max_retries(0),
                Err(_) => {
                    return Outcome::Reply(rpc_result(
                        &id,
                        tool_error(
                            "This MCP server is set up wrongly and cannot call Ever Pay.",
                            json!({ "slug": "client_config" }),
                        ),
                    ));
                }
            };
            if let Err(r) = check_credential(s, &key, &client, &id).await {
                return Outcome::Http(*r);
            }
            let result = call(&client, name, &args, approval.as_deref()).await;
            let failed = result
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let input_required = result.get("resultType").is_some();
            tracing::info!(tool = name, failed, input_required, "mcp tools/call");
            Outcome::Reply(rpc_result(&id, result))
        }
        other => Outcome::Reply(rpc_error(
            &id,
            -32601,
            &format!("method not found: {other}"),
        )),
    }
}

/// The `tools/list` result.
#[must_use]
pub fn tools_list() -> Value {
    let tools: Vec<Value> = tools::definitions()
        .iter()
        .map(tools::ToolDef::to_json)
        .collect();
    json!({ "tools": tools, "ttlMs": TOOLS_TTL_MS, "cacheScope": "server" })
}

/// Why a credential may not run tools over MCP (`None` when it may). `cred` is the `credential`
/// member of `GET /auth/me`: `{kind, livemode, agent, mandate, scopes}`. Test credentials always
/// may; a live one only as an agent key bound to a mandate. Anything the API did not describe is
/// treated as live.
fn refusal(cred: &Value) -> Option<&'static str> {
    if !cred.is_object() {
        return Some(
            "Ever Pay did not say what this key is, so it is not used over MCP; the tool did not run",
        );
    }
    if cred.get("livemode").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let agent = cred.get("agent").and_then(Value::as_bool) == Some(true);
    let mandate = cred
        .get("mandate")
        .and_then(Value::as_str)
        .is_some_and(|m| !m.trim().is_empty());
    if agent && mandate {
        None
    } else {
        Some(LIVE_NEEDS_MANDATE)
    }
}

fn remember(s: &McpState, digest: [u8; 32], cred: Value) {
    let mut map = s.credentials.lock().unwrap_or_else(PoisonError::into_inner);
    if map.len() >= CREDENTIAL_CACHE_MAX {
        map.retain(|_, (at, _)| at.elapsed() < CREDENTIAL_TTL);
        if map.len() >= CREDENTIAL_CACHE_MAX {
            map.clear();
        }
    }
    map.insert(digest, (Instant::now(), cred));
}

/// Ask the API what the caller's key is (or reuse its answer for up to [`CREDENTIAL_TTL`]) and
/// refuse a live key that is not an agent key bound to a mandate. The answer is kept by the key's
/// SHA-256, never by the key.
async fn check_credential(
    s: &McpState,
    key: &str,
    client: &Client,
    id: &Value,
) -> Result<(), Box<Response>> {
    let digest: [u8; 32] = Sha256::digest(key.as_bytes()).into();
    let cached = s
        .credentials
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&digest)
        .filter(|(at, _)| at.elapsed() < CREDENTIAL_TTL)
        .map(|(_, c)| c.clone());
    let cred = match cached {
        Some(c) => c,
        None => {
            let me = client.me().await.map_err(|e| {
                Box::new(match e.status() {
                Some(401 | 403) => unauthorized(
                    s,
                    id,
                    "Ever Pay did not accept this key: check it, or create a new one",
                ),
                Some(_) => json_response(
                    StatusCode::BAD_GATEWAY,
                    &rpc_error(
                        id,
                        -32603,
                        "Ever Pay could not say what this key is right now; try again in a moment",
                    ),
                ),
                None => json_response(
                    StatusCode::BAD_GATEWAY,
                    &rpc_error(id, -32603, API_UNREACHABLE),
                ),
                })
            })?;
            let cred = me.get("credential").cloned().unwrap_or(Value::Null);
            remember(s, digest, cred.clone());
            cred
        }
    };
    match refusal(&cred) {
        None => Ok(()),
        Some(why) => Err(Box::new(json_response(
            StatusCode::FORBIDDEN,
            &rpc_error(id, -32001, why),
        ))),
    }
}

/// The approval value: `arguments.approval_token`, or any `approval_token` inside the client's
/// `inputResponses` (the multi-round-trip retry).
fn approval_from(args: &Value, input: Option<&Value>) -> Option<String> {
    fn find(v: &Value) -> Option<String> {
        match v {
            Value::Object(m) => m
                .get("approval_token")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| m.values().find_map(find)),
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    args.get("approval_token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| input.and_then(find))
}

fn text_result(summary: &str, data: Value) -> Value {
    let pretty = serde_json::to_string_pretty(&data).unwrap_or_default();
    json!({ "content": [{ "type": "text", "text": format!("{summary}\n\n{pretty}") }], "structuredContent": data, "isError": false })
}

fn tool_error(summary: &str, data: Value) -> Value {
    let pretty = serde_json::to_string_pretty(&data).unwrap_or_default();
    json!({ "content": [{ "type": "text", "text": format!("{summary}\n\n{pretty}") }], "structuredContent": data, "isError": true })
}

/// Turn an API error into a tool result: a person's approval round trip, or an error the model
/// can read and act on.
fn from_api_error(e: &ApiError) -> Value {
    if e.is_confirmation_required() {
        let url = e.confirmation_url().unwrap_or_default().to_string();
        let approval = e.approval().unwrap_or_default().to_string();
        let detail = e.problem().map(|p| p.detail.clone()).unwrap_or_default();
        let data = json!({
            "status": "confirmation_required",
            "approval": approval,
            "confirmation_url": url,
            "detail": detail,
            "next": "Ask the person to open confirmation_url and approve. Then call the same tool again with the same arguments plus approval_token (the one-time value the approval shows).",
        });
        let message =
            format!("A person must approve this before it runs: {detail}. Open {url} to approve.");
        return json!({
            "resultType": "input_required",
            "inputRequests": {
                "approval": { "method": "elicitation/create", "params": { "mode": "url", "elicitationId": approval, "url": url, "message": message } }
            },
            "requestState": approval,
            "content": [{ "type": "text", "text": format!("{message}\nAfter approval, call again with approval_token.\n\n{}", serde_json::to_string_pretty(&data).unwrap_or_default()) }],
            "structuredContent": data,
            "isError": false,
        });
    }
    // a failure before an answer is described without the API's address (it may be internal)
    let problem = match e {
        ApiError::Api(p) => serde_json::to_value(p).unwrap_or_default(),
        ApiError::Connection(_) => json!({ "slug": "api_unreachable", "detail": API_UNREACHABLE }),
        ApiError::Decode(_) => json!({
            "slug": "api_answer_unreadable",
            "detail": "the Ever Pay API answered in a way this server could not read",
        }),
        other => json!({ "slug": other.slug(), "detail": other.to_string() }),
    };
    let detail = problem
        .get("detail")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let summary = if e.problem().is_some() {
        format!("Ever Pay refused: {} — {detail}", e.slug())
    } else {
        format!("The call did not complete: {detail}.")
    };
    tool_error(&summary, problem)
}

fn str_arg<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn required<'a>(args: &'a Value, k: &str) -> Result<&'a str, Value> {
    str_arg(args, k).ok_or_else(|| {
        tool_error(
            &format!("missing argument `{k}`"),
            json!({ "slug": "invalid_arguments", "param": k }),
        )
    })
}

/// Pick only the named members of `args` that are present.
fn pick(args: &Value, keys: &[&str]) -> Value {
    let mut m = Map::new();
    for k in keys {
        if let Some(v) = args.get(*k).filter(|v| !v.is_null()) {
            m.insert((*k).to_string(), v.clone());
        }
    }
    Value::Object(m)
}

/// The idempotency key of a write: the caller's, or a fresh one. A retry that carries an approval
/// uses a key of its own, so it is never answered with the stored refusal of the first attempt.
fn write_opts(args: &Value, approval: Option<&str>) -> RequestOptions {
    let base = str_arg(args, "idempotency_key").map(str::to_string);
    let key = match (base, approval) {
        (Some(b), Some(t)) => format!(
            "{b}-approved-{}",
            &hex::encode(Sha256::digest(t.as_bytes()))[..12]
        ),
        (Some(b), None) => b,
        (None, _) => ever_pay_client::new_idempotency_key(),
    };
    RequestOptions {
        idempotency_key: Some(key),
        approval_token: approval.map(str::to_string),
    }
}

async fn api(
    c: &Client,
    method: Method,
    path: &str,
    body: Option<&Value>,
    opts: &RequestOptions,
) -> Result<Value, Value> {
    c.request_value(method, path, &[], body, opts)
        .await
        .map_err(|e| from_api_error(&e))
}

async fn api_get(c: &Client, path: &str) -> Result<Value, Value> {
    api(c, Method::GET, path, None, &RequestOptions::default()).await
}

/// An id for a request path. One that is not an Ever Pay id is refused, never cleaned up into
/// another id.
fn seg<'a>(id: &'a str, param: &str) -> Result<&'a str, Value> {
    if ever_pay_client::is_valid_id(id) {
        Ok(id)
    } else {
        Err(tool_error(
            &format!(
                "`{param}` is not an Ever Pay id (lowercase letters, `_`, then letters and digits). Nothing was sent."
            ),
            json!({ "slug": "invalid_arguments", "param": param }),
        ))
    }
}

fn flow_summary(f: &Value) -> String {
    let rate = &f["rate"];
    let mut s = format!(
        "Flow {} is {}{} at {} {} per {}; accrued {} {}, charged {} {}.",
        f["id"].as_str().unwrap_or("?"),
        f["status"].as_str().unwrap_or("?"),
        f["paused_reason"]
            .as_str()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default(),
        rate["amount"].as_str().unwrap_or("?"),
        rate["currency"].as_str().unwrap_or(""),
        rate["per"].as_str().unwrap_or("?"),
        f["accrued"]["amount"].as_str().unwrap_or("0"),
        f["accrued"]["currency"].as_str().unwrap_or(""),
        f["charged"]["amount"].as_str().unwrap_or("0"),
        f["charged"]["currency"].as_str().unwrap_or(""),
    );
    if let Some(n) = f.get("next_charge").filter(|n| !n.is_null()) {
        s.push_str(&format!(
            " Next charge: up to {} {} at {}.",
            n["amount"]["amount"].as_str().unwrap_or("?"),
            n["amount"]["currency"].as_str().unwrap_or(""),
            n["at"].as_str().unwrap_or("?")
        ));
    }
    s.push_str(&format!(
        " Ever's fee: {} per second, {} per hour.",
        f["fees"]["ever"]["per_second"].as_str().unwrap_or("?"),
        f["fees"]["ever"]["per_hour"].as_str().unwrap_or("?")
    ));
    s
}

/// The longest `for` accepted: ten years, leap days included.
const MAX_FOR_SECONDS: i64 = 3_653 * 86_400;
const NOT_A_DURATION: &str = "is not an ISO 8601 duration like PT2H or P1DT30M";
const TOO_LONG: &str = "is longer than ten years";

/// The seconds in an ISO 8601 duration (`P1D`, `PT2H30M`, `PT90S`): more than zero and at most ten
/// years, with every step checked, so no input can overflow.
fn duration_seconds(iso: &str) -> Result<i64, &'static str> {
    fn add(total: i64, digits: &str, unit: i64) -> Result<i64, &'static str> {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(NOT_A_DURATION);
        }
        // all digits: a parse failure can only mean the number is too large
        let n: i64 = digits.parse().map_err(|_| TOO_LONG)?;
        n.checked_mul(unit)
            .and_then(|v| total.checked_add(v))
            .filter(|v| *v <= MAX_FOR_SECONDS)
            .ok_or(TOO_LONG)
    }
    let rest = iso.strip_prefix('P').ok_or(NOT_A_DURATION)?;
    let (days, time) = rest.split_once('T').unwrap_or((rest, ""));
    let mut secs: i64 = 0;
    if !days.is_empty() {
        secs = add(secs, days.strip_suffix('D').ok_or(NOT_A_DURATION)?, 86_400)?;
    }
    let mut num = String::new();
    for ch in time.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
            continue;
        }
        let unit = match ch {
            'H' => 3_600,
            'M' => 60,
            'S' => 1,
            _ => return Err(NOT_A_DURATION),
        };
        secs = add(secs, &num, unit)?;
        num.clear();
    }
    if !num.is_empty() || secs <= 0 {
        return Err(NOT_A_DURATION);
    }
    Ok(secs)
}

/// Now plus an ISO 8601 duration, as RFC 3339.
fn now_plus(iso: &str) -> Result<String, &'static str> {
    let secs = duration_seconds(iso)?;
    time::OffsetDateTime::now_utc()
        .checked_add(time::Duration::seconds(secs))
        .ok_or(TOO_LONG)?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| TOO_LONG)
}

/// Run one tool. Always answers a tool result (errors included); never a JSON-RPC error.
pub async fn call(c: &Client, name: &str, args: &Value, approval: Option<&str>) -> Value {
    match run(c, name, args, approval).await {
        Ok(v) | Err(v) => v,
    }
}

#[allow(clippy::too_many_lines)]
async fn run(c: &Client, name: &str, args: &Value, approval: Option<&str>) -> Result<Value, Value> {
    match name {
        "ever_pay_list_pipes" => {
            let v = api_get(c, "/v1/pipes").await?;
            let rows: Vec<Value> = v["data"].as_array().cloned().unwrap_or_default().iter().map(|p| json!({ "id": p["id"], "name": p["name"], "funding_shape": p["funding_shape"], "usable": p["usable"], "default": p["default"], "flags_required": p["flags_required"] })).collect();
            Ok(text_result(
                &format!("{} pipe(s).", rows.len()),
                json!({ "pipes": rows }),
            ))
        }
        "ever_pay_get_pipe_notes" => {
            let pipe = required(args, "pipe")?;
            let v = api_get(
                c,
                &format!("/v1/pipes/{}/compliance_notes", seg(pipe, "pipe")?),
            )
            .await?;
            Ok(text_result(
                &format!("The compliance notes of {pipe}, one per setting."),
                v,
            ))
        }
        "ever_pay_create_payee" => {
            required(args, "name")?;
            let v = api(
                c,
                Method::POST,
                "/v1/payees",
                Some(&pick(
                    args,
                    &["name", "email", "country", "kind", "external_id"],
                )),
                &write_opts(args, None),
            )
            .await?;
            Ok(text_result(
                &format!(
                    "Created payee {}. They cannot receive money until they connect their own payment account (ever_pay_connect_payee).",
                    v["id"].as_str().unwrap_or("?")
                ),
                v,
            ))
        }
        "ever_pay_connect_payee" => {
            let payee = required(args, "payee")?;
            let v = api(
                c,
                Method::POST,
                &format!("/v1/payees/{}/connect/sessions", seg(payee, "payee")?),
                Some(&pick(args, &["return_url"])),
                &write_opts(args, None),
            )
            .await?;
            Ok(text_result(
                &format!(
                    "Send the payee to {} to connect their own account (expires {}).",
                    v["url"].as_str().unwrap_or("?"),
                    v["expires_at"].as_str().unwrap_or("?")
                ),
                v,
            ))
        }
        "ever_pay_create_payer" => {
            required(args, "name")?;
            let v = api(
                c,
                Method::POST,
                "/v1/payers",
                Some(&pick(args, &["name", "email", "country", "external_id"])),
                &write_opts(args, None),
            )
            .await?;
            Ok(text_result(
                &format!(
                    "Created payer {}. Next, they save a payment method (ever_pay_save_payment_method).",
                    v["id"].as_str().unwrap_or("?")
                ),
                v,
            ))
        }
        "ever_pay_save_payment_method" => {
            let payer = required(args, "payer")?;
            let v = api(
                c,
                Method::POST,
                &format!(
                    "/v1/payers/{}/payment_methods/setup_session",
                    seg(payer, "payer")?
                ),
                Some(&pick(args, &["kind", "return_url"])),
                &write_opts(args, None),
            )
            .await?;
            Ok(text_result(
                &format!(
                    "Send the payer to {} to save a payment method (expires {}).",
                    v["url"].as_str().unwrap_or("?"),
                    v["expires_at"].as_str().unwrap_or("?")
                ),
                v,
            ))
        }
        "ever_pay_quote_flow" => {
            for k in ["payer", "payee"] {
                required(args, k)?;
            }
            let v = api(
                c,
                Method::POST,
                "/v1/flows/quote",
                Some(&pick(args, &["payer", "payee", "rate", "pipe"])),
                &RequestOptions::default(),
            )
            .await?;
            let fees = &v["fees"];
            Ok(text_result(
                &format!(
                    "Quote: Ever's fee is {} per second ({} per hour); the first charge is up to {} {}. Nothing opened.",
                    fees["ever"]["per_second"].as_str().unwrap_or("?"),
                    fees["ever"]["per_hour"].as_str().unwrap_or("?"),
                    v["first_charge"]["up_to"]["amount"].as_str().unwrap_or("?"),
                    v["first_charge"]["up_to"]["currency"]
                        .as_str()
                        .unwrap_or(""),
                ),
                v,
            ))
        }
        "ever_pay_open_flow" => {
            for k in ["payer", "payee"] {
                required(args, k)?;
            }
            let body = pick(
                args,
                &[
                    "payer",
                    "payee",
                    "rate",
                    "cap",
                    "starts_at",
                    "ends_at",
                    "time_source",
                    "pipe",
                    "reference",
                ],
            );
            let v = api(
                c,
                Method::POST,
                "/v1/flows",
                Some(&body),
                &write_opts(args, approval),
            )
            .await?;
            Ok(text_result(&format!("Opened. {}", flow_summary(&v)), v))
        }
        "ever_pay_pause_flow" | "ever_pay_resume_flow" | "ever_pay_close_flow" => {
            let flow = required(args, "flow")?;
            let verb = name
                .trim_start_matches("ever_pay_")
                .trim_end_matches("_flow");
            let v = api(
                c,
                Method::POST,
                &format!("/v1/flows/{}/{verb}", seg(flow, "flow")?),
                Some(&json!({})),
                &write_opts(args, None),
            )
            .await?;
            Ok(text_result(&flow_summary(&v), v))
        }
        "ever_pay_get_flow" => {
            let flow = required(args, "flow")?;
            let v = api_get(c, &format!("/v1/flows/{}", seg(flow, "flow")?)).await?;
            Ok(text_result(&flow_summary(&v), v))
        }
        "ever_pay_get_next_charge" => {
            if let Some(flow) = str_arg(args, "flow") {
                let v = api_get(c, &format!("/v1/flows/{}", seg(flow, "flow")?)).await?;
                let n = v.get("next_charge").cloned().unwrap_or(Value::Null);
                let summary = if n.is_null() {
                    format!(
                        "Flow {flow} has no charge coming ({}).",
                        v["status"].as_str().unwrap_or("?")
                    )
                } else {
                    format!(
                        "Next charge on {flow}: up to {} {} at {} ({}).",
                        n["amount"]["amount"].as_str().unwrap_or("?"),
                        n["amount"]["currency"].as_str().unwrap_or(""),
                        n["at"].as_str().unwrap_or("?"),
                        n["kind"].as_str().unwrap_or("?")
                    )
                };
                return Ok(text_result(
                    &summary,
                    json!({ "flow": flow, "status": v["status"], "next_charge": n, "charged": v["charged"], "accrued": v["accrued"] }),
                ));
            }
            let payer = required(args, "payer")?;
            let v = api_get(c, &format!("/v1/payers/{}", seg(payer, "payer")?)).await?;
            let ch = v.get("charges").cloned().unwrap_or(Value::Null);
            let n = &ch["next"];
            let summary = if n.is_null() {
                format!(
                    "{payer} has no charge coming. Charged today {} {}.",
                    ch["today"]["amount"].as_str().unwrap_or("0"),
                    ch["today"]["currency"].as_str().unwrap_or("")
                )
            } else {
                format!(
                    "Next charge for {payer}: up to {} {} at {}.",
                    n["amount"]["amount"].as_str().unwrap_or("?"),
                    n["amount"]["currency"].as_str().unwrap_or(""),
                    n["at"].as_str().unwrap_or("?")
                )
            };
            Ok(text_result(
                &summary,
                json!({ "payer": payer, "charges": ch }),
            ))
        }
        "ever_pay_get_receipts" => {
            let flow = required(args, "flow")?;
            let charges = api_get(c, &format!("/v1/flows/{}/charges", seg(flow, "flow")?)).await?;
            let checkpoints =
                api_get(c, &format!("/v1/flows/{}/checkpoints", seg(flow, "flow")?)).await?;
            let n_ch = charges["data"].as_array().map_or(0, Vec::len);
            let n_cp = checkpoints["data"].as_array().map_or(0, Vec::len);
            Ok(text_result(
                &format!("{flow}: {n_ch} charge(s), {n_cp} checkpoint(s)."),
                json!({ "flow": flow, "charges": charges["data"], "checkpoints": checkpoints["data"] }),
            ))
        }
        "ever_pay_pay_for" => {
            for k in ["payer", "payee", "description"] {
                required(args, k)?;
            }
            // never an uncapped flow: bounded work has a most it may cost
            let Some(cap) = args.get("max_amount").filter(|v| v.is_object()) else {
                return Err(tool_error(
                    "missing argument `max_amount`: say the most this work may cost. Nothing was sent.",
                    json!({ "slug": "invalid_arguments", "param": "max_amount" }),
                ));
            };
            let mut body = pick(args, &["payer", "payee", "rate"]);
            body["cap"] = cap.clone();
            body["reference"] = args["description"].clone();
            body["metadata"] = json!({ "opened_by": "ever_pay_pay_for" });
            if let Some(d) = str_arg(args, "for") {
                let end = now_plus(d).map_err(|why| {
                    tool_error(
                        &format!("`for` {why}. Nothing was sent."),
                        json!({ "slug": "invalid_arguments", "param": "for" }),
                    )
                })?;
                body["ends_at"] = json!(end);
            }
            let v = api(
                c,
                Method::POST,
                "/v1/flows",
                Some(&body),
                &write_opts(args, approval),
            )
            .await?;
            Ok(text_result(
                &format!(
                    "Paying for \"{}\": {} Close it with ever_pay_close_flow when the work is done.",
                    args["description"].as_str().unwrap_or(""),
                    flow_summary(&v)
                ),
                v,
            ))
        }
        "ever_pay_list_events" => {
            let mut q: Vec<(&str, String)> = vec![];
            if let Some(t) = str_arg(args, "type") {
                q.push(("type", t.to_string()));
            }
            if let Some(r) = str_arg(args, "related") {
                q.push(("related", r.to_string()));
            }
            q.push((
                "limit",
                args.get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(20)
                    .min(100)
                    .to_string(),
            ));
            let v = c
                .request_value(
                    Method::GET,
                    "/v1/events",
                    &q,
                    None,
                    &RequestOptions::default(),
                )
                .await
                .map_err(|e| from_api_error(&e))?;
            let rows: Vec<Value> = v["data"].as_array().cloned().unwrap_or_default().iter().map(|e| json!({ "id": e["id"], "type": e["type"], "created": e["created"], "related_object": e["related_object"] })).collect();
            Ok(text_result(
                &format!("{} event(s), newest first.", rows.len()),
                json!({ "events": rows, "has_more": v["has_more"] }),
            ))
        }
        other => Err(tool_error(
            &format!("unknown tool `{other}`"),
            json!({ "slug": "unknown_tool" }),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_parse() {
        assert!(now_plus("PT2H").is_ok());
        assert!(now_plus("P1DT30M").is_ok());
        assert!(now_plus("PT90S").is_ok());
        assert_eq!(duration_seconds("P1DT30M"), Ok(86_400 + 1_800));
        assert!(now_plus("P1M").is_err());
        assert!(now_plus("2h").is_err());
        assert!(now_plus("PT").is_err());
        assert!(now_plus("PT0S").is_err());
        assert!(now_plus("P+1D").is_err());
        assert!(now_plus("PT-5S").is_err());
    }

    #[test]
    fn huge_durations_are_an_error_not_a_panic() {
        // each of these overflows a naive duration sum: the handler must answer, not panic
        for d in [
            "PT9223372036854775807S",
            "P3000000D",
            "P106751991167300D",
            "PT99999999999999999999999H",
            "P1DT9223372036854775807S",
        ] {
            assert_eq!(now_plus(d), Err(TOO_LONG), "{d}");
        }
        assert!(now_plus("P3653D").is_ok(), "ten years is the limit");
        assert_eq!(now_plus("P3654D"), Err(TOO_LONG));
    }

    #[test]
    fn a_bad_id_is_refused_not_stripped() {
        assert!(seg("flow_01J", "flow").is_ok());
        for bad in ["flow_1/../x", "../api_keys", "flow_1?x", "flow-1", ""] {
            let e = seg(bad, "flow").err().unwrap_or_default();
            assert_eq!(e["isError"], true, "{bad}");
            assert_eq!(e["structuredContent"]["param"], "flow");
        }
    }

    #[test]
    fn transport_errors_never_show_the_api_address() {
        for e in [
            ApiError::Connection(
                "error sending request for url (http://127.0.0.1:8790/v1/flows)".into(),
            ),
            ApiError::Decode("/v1/flows: expected value at line 1".into()),
        ] {
            let v = from_api_error(&e);
            let text = v.to_string();
            assert!(!text.contains("127.0.0.1"), "{text}");
            assert!(!text.contains("/v1/flows"), "{text}");
            assert_eq!(v["isError"], true);
        }
    }

    #[test]
    fn live_credentials_need_an_agent_key_bound_to_a_mandate() {
        let ok = |c: Value| refusal(&c).is_none();
        assert!(ok(
            json!({ "kind": "secret", "livemode": false, "agent": false, "mandate": null })
        ));
        assert!(ok(
            json!({ "kind": "restricted", "livemode": true, "agent": true, "mandate": "mnd_1" })
        ));
        assert!(!ok(
            json!({ "kind": "restricted", "livemode": true, "agent": false, "mandate": null, "scopes": ["*"] })
        ));
        assert!(!ok(
            json!({ "kind": "restricted", "livemode": true, "agent": true, "mandate": null })
        ));
        assert!(!ok(
            json!({ "kind": "restricted", "livemode": true, "agent": false, "mandate": "mnd_1" })
        ));
        assert!(!ok(json!({ "kind": "session", "livemode": true })));
        assert!(!ok(json!({ "kind": "portal", "livemode": true })));
        assert!(
            !ok(json!({ "kind": "restricted", "agent": true })),
            "no livemode is live"
        );
        assert!(!ok(Value::Null));
    }

    #[test]
    fn approval_is_found_in_arguments_or_input_responses() {
        assert_eq!(
            approval_from(&json!({ "approval_token": "a" }), None).as_deref(),
            Some("a")
        );
        let input =
            json!({ "approval": { "action": "accept", "content": { "approval_token": "b" } } });
        assert_eq!(
            approval_from(&json!({}), Some(&input)).as_deref(),
            Some("b")
        );
        assert_eq!(approval_from(&json!({}), None), None);
    }

    #[test]
    fn a_retry_with_an_approval_gets_its_own_key() {
        let a = write_opts(&json!({ "idempotency_key": "k1" }), None);
        let b = write_opts(&json!({ "idempotency_key": "k1" }), Some("once"));
        assert_eq!(a.idempotency_key.as_deref(), Some("k1"));
        assert_ne!(b.idempotency_key, a.idempotency_key);
        assert_eq!(b.approval_token.as_deref(), Some("once"));
    }

    #[test]
    fn tools_are_sixteen_sorted_and_plain() {
        let defs = tools::definitions();
        assert_eq!(defs.len(), 16);
        let names: Vec<&str> = defs.iter().map(|t| t.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
        // vocab-ok: the list of words the tool descriptions must never use
        let banned = [
            "blockchain",     // vocab-ok
            " chain",         // vocab-ok
            "wallet",         // vocab-ok
            " token ",        // vocab-ok
            " gas ",          // vocab-ok
            "on-chain",       // vocab-ok
            "mint",           // vocab-ok
            "burn",           // vocab-ok
            "smart contract", // vocab-ok
            "address",        // vocab-ok
            "crypto",         // vocab-ok
            "percent",        // vocab-ok
            "%",              // vocab-ok
        ];
        for t in &defs {
            let d = t.description.to_lowercase();
            for b in banned {
                assert!(!d.contains(b), "{} says `{b}`", t.name);
            }
        }
    }
}
