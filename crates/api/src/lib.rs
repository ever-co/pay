// SPDX-License-Identifier: Apache-2.0
#![recursion_limit = "512"]
//! `ever-pay-api` — the HTTP surface (spec 004). A thin projection of the action layer: every route
//! authenticates, applies the `Idempotency-Key` contract on `POST`, calls exactly one action and
//! renders RFC 9457 problems. The route table is also the OpenAPI document (`openapi()`), so the
//! two cannot drift.

pub mod limit;
pub mod live;
pub mod openapi;
pub mod routes;

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use ever_pay_action::{Actor, App};
use ever_pay_core::EverPayError;

pub use openapi::openapi;

/// The API version this build serves (doc 08 §1).
pub const API_VERSION: &str = "2026-10-31";
/// The session cookie.
pub const SESSION_COOKIE: &str = "ever_pay_session";

/// An error rendered as `application/problem+json`.
#[derive(Debug)]
pub struct Problem(pub EverPayError);

impl From<EverPayError> for Problem {
    fn from(e: EverPayError) -> Self {
        Self(e)
    }
}

/// The problem document for an error.
#[must_use]
pub fn problem_json(e: &EverPayError) -> (u16, Value) {
    let status = e.status();
    let slug = e.slug().to_string();
    let detail = match e {
        EverPayError::Internal(d) => {
            tracing::error!(detail = %d, "internal error");
            "something went wrong on our side; the request can be retried with the same Idempotency-Key".to_string()
        }
        other => other.to_string(),
    };
    let mut body = json!({
        "type": format!("https://pay-app.ever.co/errors/{slug}"),
        "title": slug.replace('_', " "),
        "status": status,
        "detail": detail,
        "slug": slug,
    });
    match e {
        EverPayError::Invalid { param, .. } => body["param"] = json!(param),
        EverPayError::Conflict {
            extra: Value::Object(m),
            ..
        }
        | EverPayError::ConfirmationRequired {
            extra: Value::Object(m),
            ..
        } => {
            for (k, v) in m {
                body[k] = v.clone();
            }
        }
        _ => {}
    }
    (status, body)
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let (status, body) = problem_json(&self.0);
        let mut r = (
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            axum::Json(body),
        )
            .into_response();
        r.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        r
    }
}

/// The result type of handlers.
pub type ApiResult = Result<Response, Problem>;

/// A JSON response with the API version header.
#[must_use]
pub fn ok(status: StatusCode, v: Value) -> Response {
    let mut r = (status, axum::Json(v)).into_response();
    r.headers_mut()
        .insert("ever-pay-version", HeaderValue::from_static(API_VERSION));
    r
}

/// Read the session token from the cookie header.
#[must_use]
pub fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|c| c.split(';'))
        .find_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            (k == SESSION_COOKIE).then(|| v.to_string())
        })
}

/// Authenticate a request: a bearer key, else the session cookie.
pub async fn authenticate(app: &App, headers: &HeaderMap) -> Result<Actor, Problem> {
    if let Some(a) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let key = a
            .strip_prefix("Bearer ")
            .or_else(|| a.strip_prefix("bearer "))
            .unwrap_or(a)
            .trim();
        return ever_pay_action::actor::from_key(app, key)
            .await
            .map_err(Problem);
    }
    if let Some(t) = session_token(headers) {
        return ever_pay_action::actor::from_session(app, &t)
            .await
            .map_err(Problem);
    }
    Err(Problem(EverPayError::Unauthenticated(
        "send `Authorization: Bearer <key>` or sign in".into(),
    )))
}

/// Whether a cookie-authenticated write comes from this deployment's own pages: the browser's
/// `Sec-Fetch-Site` says same-origin (or a typed URL), else `Origin` is the public origin; a client
/// sending neither (not a browser) must send JSON, which a cross-site page cannot without a
/// preflight this server never grants.
#[must_use]
pub fn same_site_request(public_url: &str, headers: &HeaderMap) -> bool {
    let get = |k: &str| headers.get(k).and_then(|v| v.to_str().ok());
    if let Some(site) = get("sec-fetch-site") {
        return matches!(site, "same-origin" | "none");
    }
    if let Some(origin) = get("origin") {
        let own = url::Url::parse(public_url)
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_default();
        return origin.trim_end_matches('/') == own;
    }
    get("content-type").is_some_and(|c| c.starts_with("application/json"))
}

/// Run a `POST` under the idempotency contract.
pub async fn idempotent<F, Fut>(
    app: &App,
    actor: &Actor,
    headers: &HeaderMap,
    path: &str,
    body: &Bytes,
    status: StatusCode,
    f: F,
) -> ApiResult
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ever_pay_core::Result<Value>>,
{
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if let Some(k) = &key
        && let Some(stored) =
            ever_pay_action::idempotency::claim(app, actor.account_id, k, "POST", path, body)
                .await
                .map_err(Problem)?
    {
        let mut r = ok(
            StatusCode::from_u16(stored.status).unwrap_or(StatusCode::OK),
            stored.body,
        );
        r.headers_mut()
            .insert("idempotent-replayed", HeaderValue::from_static("true"));
        return Ok(r);
    }
    let result = f().await;
    let (code, mut v) = match &result {
        Ok(v) => (status.as_u16(), v.clone()),
        Err(e) => problem_json(e),
    };
    if let Some(k) = &key
        && result
            .as_ref()
            .is_err_and(|e| !e.is_kept_under_idempotency_key())
    {
        if let Err(e) = ever_pay_action::idempotency::release(app, actor.account_id, k).await {
            tracing::warn!(error = %e, "idempotency release failed");
        }
    } else if let Some(k) = &key {
        if let Value::Object(m) = &mut v
            && code < 300
        {
            m.insert("idempotency_key".into(), json!(k));
        }
        if let Err(e) = ever_pay_action::idempotency::store(
            app,
            actor.account_id,
            k,
            "POST",
            path,
            body,
            code,
            &v,
        )
        .await
        {
            tracing::warn!(error = %e, "idempotency store failed");
        }
    }
    match result {
        Ok(_) => Ok(ok(StatusCode::from_u16(code).unwrap_or(StatusCode::OK), v)),
        Err(e) => Err(Problem(e)),
    }
}

/// Parse a JSON body (empty = `{}`); form encoding is not accepted.
pub fn json_body(headers: &HeaderMap, body: &Bytes) -> Result<Value, Problem> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct.starts_with("application/x-www-form-urlencoded") {
        return Err(Problem(EverPayError::invalid(
            "body",
            "request bodies are JSON; form encoding is not accepted",
        )));
    }
    serde_json::from_slice(body)
        .map_err(|e| Problem(EverPayError::invalid("body", format!("not JSON: {e}"))))
}

/// The full router (the public origin): `/v1`, `/auth`, `/hooks`, the SSE stream, health, and the
/// dashboard's static files when `dashboard_dir` is set.
pub fn router(
    app: App,
    dashboard_dir: Option<std::path::PathBuf>,
    docs_dir: Option<std::path::PathBuf>,
) -> Router {
    routes::public(app, dashboard_dir, docs_dir)
}

/// The admin router (a separate listener and origin, `pay-admin.ever.co`).
pub fn admin_router(app: App, admin_dir: Option<std::path::PathBuf>) -> Router {
    routes::admin(app, admin_dir)
}
