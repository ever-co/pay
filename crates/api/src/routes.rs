// SPDX-License-Identifier: Apache-2.0
//! The route table. Every route is one row — method, path, summary, tag, auth — and one handler with
//! a uniform signature, so the router and the OpenAPI document are built from the same rows.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Query, RawPathParams, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{MethodFilter, get};
use serde_json::{Value, json};
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

use ever_pay_action::{
    Actor, App, SignInProvider, accounts, clocks, events, flows, mandates, parties, pipes, rails,
    statements,
};
use ever_pay_core::{EverPayError, Id, IdKind};
use ever_pay_rail_api::Endpoint;

use crate::{
    ApiResult, Problem, SESSION_COOKIE, authenticate, idempotent, json_body, ok, session_token,
};

/// Everything a handler receives.
pub struct Ctx {
    /// The app.
    pub app: App,
    /// Request headers.
    pub headers: HeaderMap,
    /// Path parameters.
    pub params: HashMap<String, String>,
    /// Query string.
    pub query: HashMap<String, String>,
    /// Raw body.
    pub body: Bytes,
    /// Client address.
    pub ip: Option<String>,
    /// The matched path template.
    pub path: &'static str,
}

impl Ctx {
    fn p(&self, k: &str) -> &str {
        self.params.get(k).map_or("", String::as_str)
    }
    fn q(&self, k: &str) -> Option<&str> {
        self.query.get(k).map(String::as_str)
    }
    fn limit(&self) -> i64 {
        self.q("limit").and_then(|v| v.parse().ok()).unwrap_or(25)
    }
    async fn actor(&self) -> Result<Actor, Problem> {
        authenticate(&self.app, &self.headers).await
    }
    fn json(&self) -> Result<Value, Problem> {
        json_body(&self.headers, &self.body)
    }
}

/// A boxed handler future.
pub type Fut = Pin<Box<dyn Future<Output = ApiResult> + Send>>;
/// A handler.
pub type Handler = fn(Ctx) -> Fut;

/// How a route authenticates (documentation and OpenAPI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// A key or a session.
    Key,
    /// No credential (hosted sessions are bearer-by-id; webhooks are signed).
    Public,
}

/// One route.
pub struct Route {
    /// HTTP method.
    pub method: &'static str,
    /// Path template (`/v1/flows/{id}`).
    pub path: &'static str,
    /// Summary.
    pub summary: &'static str,
    /// Tag.
    pub tag: &'static str,
    /// Auth.
    pub auth: Auth,
    /// The handler.
    pub handler: Handler,
}

fn get_json(v: ever_pay_core::Result<Value>) -> ApiResult {
    v.map(|v| ok(StatusCode::OK, v)).map_err(Problem)
}

macro_rules! r {
    ($m:literal, $p:literal, $s:literal, $t:literal, $a:ident, |$c:ident| $body:expr) => {
        Route {
            method: $m,
            path: $p,
            summary: $s,
            tag: $t,
            auth: Auth::$a,
            handler: |$c: Ctx| -> Fut {
                Box::pin(async move {
                    let _ = &$c;
                    $body
                })
            },
        }
    };
}

macro_rules! read {
    ($c:ident, |$a:ident| $call:expr) => {{
        let $a = $c.actor().await?;
        get_json($call.await)
    }};
}

macro_rules! write {
    ($c:ident, $status:expr, |$app:ident, $a:ident, $b:ident| $call:expr) => {{
        let actor = $c.actor().await?;
        let $b = $c.json()?;
        let path = $c.path.to_string() + &$c.params.values().cloned().collect::<Vec<_>>().join("/");
        let headers = $c.headers.clone();
        let raw = $c.body.clone();
        let $app = $c.app.clone();
        let app2 = $c.app.clone();
        let $a = actor.clone();
        idempotent(
            &app2,
            &actor,
            &headers,
            &path,
            &raw,
            $status,
            move || async move { $call.await },
        )
        .await
    }};
}

/// Every route of the public origin.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn table() -> Vec<Route> {
    vec![
        // ── meta and health
        r!("GET", "/healthz", "Liveness", "Meta", Public, |c| Ok(ok(
            StatusCode::OK,
            json!({ "ok": true })
        ))),
        r!(
            "GET",
            "/readyz",
            "Readiness: the database answers",
            "Meta",
            Public,
            |c| {
                sqlx::query("select 1")
                    .execute(&c.app.pool)
                    .await
                    .map_err(|e| Problem(EverPayError::Internal(e.to_string())))?;
                Ok(ok(StatusCode::OK, json!({ "ready": true })))
            }
        ),
        r!(
            "GET",
            "/v1/meta",
            "Version, plugins, rails and their economics, holding level, flags, shapes",
            "Meta",
            Public,
            |c| Ok(ok(StatusCode::OK, meta(&c.app)))
        ),
        r!(
            "GET",
            "/v1/openapi.json",
            "This API as OpenAPI 3.1",
            "Meta",
            Public,
            |c| Ok(ok(StatusCode::OK, crate::openapi::openapi()))
        ),
        // ── auth
        r!(
            "GET",
            "/auth/me",
            "The signed-in account, user or portal party",
            "Auth",
            Key,
            |c| read!(c, |a| accounts::me(&c.app, &a))
        ),
        r!(
            "POST",
            "/auth/dev-login",
            "Sign in with an e-mail only (EVER_PAY_DEV_LOGIN=1 only)",
            "Auth",
            Public,
            |c| {
                let b = c.json()?;
                let email = b
                    .get("email")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| Problem(EverPayError::invalid("email", "required")))?;
                let token = accounts::dev_login(&c.app, email).await.map_err(Problem)?;
                Ok(with_cookie(
                    ok(StatusCode::OK, json!({ "ok": true })),
                    &token,
                    &c.app,
                ))
            }
        ),
        r!(
            "GET",
            "/auth/login",
            "Start sign-in with the first offered provider (Ever ID by default)",
            "Auth",
            Public,
            |c| {
                let provider = c.app.cfg.default_login();
                sign_in_start(c, provider).await
            }
        ),
        r!(
            "GET",
            "/auth/login/ever-id",
            "Start Ever ID sign-in",
            "Auth",
            Public,
            |c| sign_in_start(c, SignInProvider::EverId).await
        ),
        r!(
            "GET",
            "/auth/login/rauthy",
            "Start Rauthy sign-in",
            "Auth",
            Public,
            |c| sign_in_start(c, SignInProvider::Rauthy).await
        ),
        r!(
            "GET",
            "/auth/callback/rauthy",
            "Rauthy sign-in return",
            "Auth",
            Public,
            |c| sign_in_return(c, SignInProvider::Rauthy).await
        ),
        r!(
            "GET",
            "/auth/callback/ever-id",
            "Ever ID sign-in return",
            "Auth",
            Public,
            |c| sign_in_return(c, SignInProvider::EverId).await
        ),
        r!("POST", "/auth/logout", "Sign out", "Auth", Public, |c| {
            if let Some(t) = session_token(&c.headers) {
                accounts::logout(&c.app, &t).await.map_err(Problem)?;
            }
            let mut r = ok(StatusCode::OK, json!({ "ok": true }));
            set_cookie(&mut r, SESSION_COOKIE, "", 0, &c.app);
            Ok(r)
        }),
        r!(
            "POST",
            "/auth/switch",
            "Move the session to the test or live twin",
            "Auth",
            Key,
            |c| {
                let a = c.actor().await?;
                let mode = c
                    .json()?
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("test")
                    .to_string();
                let token = accounts::switch(&c.app, &a, &mode).await.map_err(Problem)?;
                Ok(with_cookie(
                    ok(StatusCode::OK, json!({ "ok": true, "mode": mode })),
                    &token,
                    &c.app,
                ))
            }
        ),
        r!(
            "GET",
            "/p/portal",
            "A payee's or payer's own portal (sets the scoped session, then the dashboard renders)",
            "Auth",
            Public,
            |c| {
                let token = c
                    .q("token")
                    .ok_or_else(|| Problem(EverPayError::invalid("token", "required")))?
                    .to_string();
                accounts::portal_exchange(&c.app, &token)
                    .await
                    .map_err(Problem)?;
                Ok(with_cookie(
                    Redirect::to("/portal").into_response(),
                    &token,
                    &c.app,
                ))
            }
        ),
        r!(
            "GET",
            "/v1/portal/state",
            "The portal party's own state document",
            "Portal",
            Key,
            |c| read!(c, |a| parties::portal_state(&c.app, &a))
        ),
        // ── pipes
        r!(
            "POST",
            "/v1/pipes",
            "Create a pipe",
            "Pipes",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| pipes::create(
                &app, &a, &b
            ))
        ),
        r!("GET", "/v1/pipes", "List pipes", "Pipes", Key, |c| read!(
            c,
            |a| pipes::list_pipes(&c.app, &a)
        )),
        r!(
            "POST",
            "/v1/pipes/preview",
            "Compliance notes for settings, without creating a pipe",
            "Pipes",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(std::future::ready(pipes::preview(&c.app, &a, &c.json()?)).await)
            }
        ),
        r!(
            "GET",
            "/v1/pipes/{id}",
            "Read a pipe",
            "Pipes",
            Key,
            |c| read!(c, |a| pipes::get(&c.app, &a, c.p("id")))
        ),
        r!(
            "PATCH",
            "/v1/pipes/{id}",
            "Update a pipe (applies to flows opened afterwards)",
            "Pipes",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(pipes::update(&c.app, &a, c.p("id"), &c.json()?).await)
            }
        ),
        r!(
            "GET",
            "/v1/pipes/{id}/compliance_notes",
            "One plain-English note per setting, with the flags each needs",
            "Pipes",
            Key,
            |c| read!(c, |a| pipes::notes(&c.app, &a, c.p("id")))
        ),
        // ── payees
        r!(
            "POST",
            "/v1/payees",
            "Create a payee",
            "Payees",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| parties::create_payee(
                &app, &a, &b
            ))
        ),
        r!(
            "GET",
            "/v1/payees",
            "List payees",
            "Payees",
            Key,
            |c| read!(c, |a| parties::list_payees(
                &c.app,
                &a,
                c.q("external_id"),
                c.limit(),
                c.q("cursor")
            ))
        ),
        r!(
            "GET",
            "/v1/payees/{id}",
            "Read a payee",
            "Payees",
            Key,
            |c| read!(c, |a| parties::get_payee(&c.app, &a, c.p("id")))
        ),
        r!(
            "PATCH",
            "/v1/payees/{id}",
            "Update a payee",
            "Payees",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(parties::update_payee(&c.app, &a, c.p("id"), &c.json()?).await)
            }
        ),
        r!(
            "GET",
            "/v1/payees/{id}/standing",
            "can_receive | needs_connect | needs_attention | restricted",
            "Payees",
            Key,
            |c| read!(c, |a| parties::payee_standing(&c.app, &a, c.p("id")))
        ),
        r!(
            "GET",
            "/v1/payees/{id}/balance",
            "Earned, charged, and the payee's own provider balance",
            "Payees",
            Key,
            |c| read!(c, |a| parties::payee_balance(&c.app, &a, c.p("id")))
        ),
        r!(
            "GET",
            "/v1/payees/{id}/charges",
            "Charges made on this payee's account",
            "Payees",
            Key,
            |c| read!(c, |a| parties::party_charges(
                &c.app,
                &a,
                "payee",
                c.p("id"),
                c.limit()
            ))
        ),
        r!(
            "GET",
            "/v1/payees/{id}/payouts",
            "The payee's own payouts, mirrored read-only",
            "Payees",
            Key,
            |c| read!(c, |a| parties::payee_payouts(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/payees/{id}/payouts",
            "Payouts on a direct pipe are the payee's own (always 409 with the dashboard link)",
            "Payees",
            Key,
            |c| {
                let a = c.actor().await?;
                let p = parties::get_payee(&c.app, &a, c.p("id"))
                    .await
                    .map_err(Problem)?;
                Err(Problem(EverPayError::conflict_with(
                    "payouts_are_the_payees_own",
                    "on a direct pipe the payee's own provider schedule pays them out; Ever creates no payouts",
                    json!({ "dashboard_url": p["connect"]["dashboard_url"] }),
                )))
            }
        ),
        r!(
            "GET",
            "/v1/payees/{id}/state",
            "One document: standing, balance, flows, charges",
            "Payees",
            Key,
            |c| read!(c, |a| parties::payee_state(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/payees/{id}/connect/sessions",
            "Start connecting the payee's own provider account",
            "Payees",
            Key,
            |c| write!(
                c,
                StatusCode::CREATED,
                |app, a, b| parties::connect_session(&app, &a, c.p("id"), &b)
            )
        ),
        r!(
            "POST",
            "/v1/payees/{id}/connect/disconnect",
            "Revoke access; the payee's flows pause",
            "Payees",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                parties::disconnect(&app, &a, c.p("id"))
            })
        ),
        r!(
            "POST",
            "/v1/payees/{id}/portal_sessions",
            "A link that signs the payee in to their own view",
            "Payees",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| {
                let _ = b;
                accounts::portal_session(
                    &app,
                    &a,
                    "payee",
                    ever_pay_action::parse_id(IdKind::Payee, c.p("id")).unwrap_or_default(),
                )
            })
        ),
        r!(
            "POST",
            "/v1/payees/{id}/offboard",
            "Close flows, disconnect, keep the records",
            "Payees",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                parties::offboard(&app, &a, "payee", c.p("id"))
            })
        ),
        r!(
            "GET",
            "/v1/connect/callback",
            "The provider's OAuth return (stores the account id and dashboard link only)",
            "Payees",
            Public,
            |c| {
                let url = parties::connect_callback(
                    &c.app,
                    c.q("code").unwrap_or_default(),
                    c.q("state").unwrap_or_default(),
                )
                .await
                .map_err(Problem)?;
                Ok(Redirect::to(&url).into_response())
            }
        ),
        r!(
            "GET",
            "/v1/payees/{id}/statements",
            "A payee's statement for a month or a year (?window=2026-10)",
            "Payees",
            Key,
            |c| read!(c, |a| statements::payee_statement(
                &c.app,
                &a,
                c.p("id"),
                c.q("window").unwrap_or("2026")
            ))
        ),
        r!(
            "GET",
            "/v1/payers/{id}/statements",
            "A payer's statement by payee and instrument (?window=2026)",
            "Payers",
            Key,
            |c| read!(c, |a| statements::payer_statement(
                &c.app,
                &a,
                c.p("id"),
                c.q("window").unwrap_or("2026")
            ))
        ),
        // ── payers
        r!("POST", "/v1/payers", "Create a payer", "Payers", Key, |c| {
            let ip = c.ip.clone();
            write!(c, StatusCode::CREATED, |app, a, b| parties::create_payer(
                &app,
                &a,
                &b,
                ip.as_deref()
            ))
        }),
        r!(
            "GET",
            "/v1/payers",
            "List payers",
            "Payers",
            Key,
            |c| read!(c, |a| parties::list_payers(
                &c.app,
                &a,
                c.q("external_id"),
                c.q("email"),
                c.limit(),
                c.q("cursor")
            ))
        ),
        r!(
            "GET",
            "/v1/payers/{id}",
            "Read a payer",
            "Payers",
            Key,
            |c| read!(c, |a| parties::get_payer(&c.app, &a, c.p("id")))
        ),
        r!(
            "PATCH",
            "/v1/payers/{id}",
            "Update a payer",
            "Payers",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(parties::update_payer(&c.app, &a, c.p("id"), &c.json()?).await)
            }
        ),
        r!(
            "POST",
            "/v1/payers/{id}/payment_methods/setup_session",
            "A hosted page to save a card or a US bank account once",
            "Payers",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| parties::setup_session(
                &app,
                &a,
                c.p("id"),
                &b
            ))
        ),
        r!(
            "GET",
            "/v1/payers/{id}/payment_methods",
            "Saved payment methods",
            "Payers",
            Key,
            |c| read!(c, |a| parties::list_pms(&c.app, &a, c.p("id")))
        ),
        r!(
            "DELETE",
            "/v1/payers/{id}/payment_methods/{pm}",
            "Remove a payment method (flows using it pause)",
            "Payers",
            Key,
            |c| read!(c, |a| parties::remove_pm(&c.app, &a, c.p("id"), c.p("pm")))
        ),
        r!(
            "GET",
            "/v1/payers/{id}/charges",
            "What this payer has been charged",
            "Payers",
            Key,
            |c| read!(c, |a| parties::party_charges(
                &c.app,
                &a,
                "payer",
                c.p("id"),
                c.limit()
            ))
        ),
        r!(
            "GET",
            "/v1/payers/{id}/state",
            "One document: next charge, flows, charges, mandates",
            "Payers",
            Key,
            |c| read!(c, |a| parties::payer_state(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/payers/{id}/portal_sessions",
            "A link that signs the payer in to their own view",
            "Payers",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| {
                let _ = b;
                accounts::portal_session(
                    &app,
                    &a,
                    "payer",
                    ever_pay_action::parse_id(IdKind::Payer, c.p("id")).unwrap_or_default(),
                )
            })
        ),
        r!(
            "POST",
            "/v1/payers/{id}/offboard",
            "Close flows, release reservations, keep the records",
            "Payers",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                parties::offboard(&app, &a, "payer", c.p("id"))
            })
        ),
        r!(
            "POST",
            "/v1/payers/{id}/reservations/adopt",
            "Adopt an authorization already made on the payee's account",
            "Payers",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| rails::adopt(
                &app,
                &a,
                c.p("id"),
                &b
            ))
        ),
        r!(
            "GET",
            "/v1/payers/{id}/reservations",
            "Reservations of a payer",
            "Payers",
            Key,
            |c| read!(c, |a| rails::payer_reservations(&c.app, &a, c.p("id")))
        ),
        // ── hosted sessions (public; the id is the bearer)
        r!(
            "GET",
            "/v1/sessions/{id}",
            "A hosted connect or save-method session",
            "Sessions",
            Public,
            |c| get_json(parties::get_session(&c.app, c.p("id")).await)
        ),
        r!(
            "POST",
            "/v1/sessions/{id}/complete",
            "Finish a hosted session",
            "Sessions",
            Public,
            |c| get_json(parties::complete_session(&c.app, c.p("id"), &c.json()?).await)
        ),
        // ── flows
        r!(
            "POST",
            "/v1/flows/quote",
            "Fees per second and per hour, the first charge and the pipe's notes; nothing opens",
            "Flows",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(flows::quote(&c.app, &a, &c.json()?).await)
            }
        ),
        r!("POST", "/v1/flows", "Open a flow", "Flows", Key, |c| {
            let approval = c
                .headers
                .get("ever-pay-approval")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            write!(c, StatusCode::CREATED, |app, a, b| flows::open(
                &app,
                &a,
                &b,
                approval.as_deref()
            ))
        }),
        r!("GET", "/v1/flows", "List flows", "Flows", Key, |c| {
            let a = c.actor().await?;
            let f = flows::FlowFilter {
                payer: c.q("payer").map(str::to_string),
                payee: c.q("payee").map(str::to_string),
                pipe: c.q("pipe").map(str::to_string),
                status: c.q("status").map(str::to_string),
                reference: c.q("reference").map(str::to_string),
                limit: Some(c.limit()),
                cursor: c.q("cursor").map(str::to_string),
            };
            get_json(flows::list_flows(&c.app, &a, &f).await)
        }),
        r!(
            "GET",
            "/v1/flows/{id}",
            "Read a flow (expand[]=segments)",
            "Flows",
            Key,
            |c| {
                let seg = c
                    .query
                    .iter()
                    .any(|(k, v)| k.starts_with("expand") && v.contains("segments"));
                read!(c, |a| flows::get(&c.app, &a, c.p("id"), seg))
            }
        ),
        r!(
            "POST",
            "/v1/flows/{id}/pause",
            "Pause (a paused flow accrues nothing)",
            "Flows",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                flows::pause(&app, &a, c.p("id"))
            })
        ),
        r!(
            "POST",
            "/v1/flows/{id}/resume",
            "Resume (authorizes a new block when needed)",
            "Flows",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                flows::resume(&app, &a, c.p("id"))
            })
        ),
        r!(
            "POST",
            "/v1/flows/{id}/rate",
            "Change the rate (raising needs the payer's authority)",
            "Flows",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| flows::set_rate(
                &app,
                &a,
                c.p("id"),
                &b
            ))
        ),
        r!(
            "POST",
            "/v1/flows/{id}/close",
            "Close: the final checkpoint and the last capture",
            "Flows",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                flows::close(&app, &a, c.p("id"))
            })
        ),
        r!(
            "POST",
            "/v1/flows/{id}/heartbeat",
            "Heartbeat (time_source: heartbeat)",
            "Flows",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(flows::heartbeat(&c.app, &a, c.p("id")).await)
            }
        ),
        r!(
            "GET",
            "/v1/flows/{id}/segments",
            "The flow's segments",
            "Flows",
            Key,
            |c| read!(c, |a| flows::segments(&c.app, &a, c.p("id")))
        ),
        r!(
            "GET",
            "/v1/flows/{id}/checkpoints",
            "The flow's checkpoints",
            "Flows",
            Key,
            |c| read!(c, |a| flows::checkpoints(&c.app, &a, c.p("id")))
        ),
        r!(
            "GET",
            "/v1/flows/{id}/charges",
            "The flow's charges",
            "Flows",
            Key,
            |c| read!(c, |a| flows::charges(&c.app, &a, c.p("id")))
        ),
        // ── charges, disputes, reservations
        r!(
            "GET",
            "/v1/charges",
            "Every authorize, capture, charge and refund Ever instructed",
            "Charges",
            Key,
            |c| read!(c, |a| rails::list_charges(
                &c.app,
                &a,
                c.q("flow"),
                c.limit()
            ))
        ),
        r!(
            "GET",
            "/v1/charges/{id}",
            "Read a charge",
            "Charges",
            Key,
            |c| read!(c, |a| rails::get_charge(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/charges/{id}/refund",
            "Refund on the payee's account (Ever's fee reversed)",
            "Charges",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| rails::refund(
                &app,
                &a,
                c.p("id"),
                &b,
                c.headers
                    .get("idempotency-key")
                    .and_then(|v| v.to_str().ok())
            ))
        ),
        r!(
            "GET",
            "/v1/disputes",
            "Disputes (the payee is merchant of record)",
            "Disputes",
            Key,
            |c| read!(c, |a| rails::list_disputes(&c.app, &a))
        ),
        r!(
            "GET",
            "/v1/disputes/{id}",
            "Read a dispute",
            "Disputes",
            Key,
            |c| read!(c, |a| rails::get_dispute(&c.app, &a, c.p("id")))
        ),
        r!(
            "GET",
            "/v1/disputes/{id}/evidence",
            "The evidence pack",
            "Disputes",
            Key,
            |c| read!(c, |a| rails::evidence(&c.app, &a, c.p("id")))
        ),
        r!(
            "GET",
            "/v1/reservations/{id}",
            "Read a reservation",
            "Charges",
            Key,
            |c| read!(c, |a| rails::get_reservation(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/reservations/{id}/release",
            "Release an unused authorization",
            "Charges",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                rails::release_reservation(&app, &a, c.p("id"))
            })
        ),
        // ── mandates and approvals
        r!(
            "POST",
            "/v1/mandates",
            "Create a mandate",
            "Mandates",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| mandates::create(
                &app, &a, &b
            ))
        ),
        r!(
            "GET",
            "/v1/mandates",
            "List mandates",
            "Mandates",
            Key,
            |c| read!(c, |a| mandates::list_mandates(&c.app, &a, c.q("payer")))
        ),
        r!(
            "GET",
            "/v1/mandates/{id}",
            "Read a mandate",
            "Mandates",
            Key,
            |c| read!(c, |a| mandates::get(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/mandates/{id}/revoke",
            "Revoke (effective immediately)",
            "Mandates",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                mandates::revoke(&app, &a, c.p("id"))
            })
        ),
        r!(
            "GET",
            "/v1/approvals/{id}",
            "Read an approval",
            "Mandates",
            Key,
            |c| read!(c, |a| mandates::get_approval(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/approvals/{id}/approve",
            "Approve (a person signed in); returns the approval token once",
            "Mandates",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(mandates::approve(&c.app, &a, c.p("id")).await)
            }
        ),
        // ── keys
        r!(
            "POST",
            "/v1/api_keys",
            "Create an API key (shown once)",
            "Keys",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| accounts::create_key(
                &app, &a, &b
            ))
        ),
        r!(
            "GET",
            "/v1/api_keys",
            "List API keys",
            "Keys",
            Key,
            |c| read!(c, |a| accounts::list_keys(&c.app, &a))
        ),
        r!(
            "POST",
            "/v1/api_keys/{id}/roll",
            "Roll a key",
            "Keys",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                accounts::roll_key(&app, &a, c.p("id"))
            })
        ),
        r!(
            "DELETE",
            "/v1/api_keys/{id}",
            "Revoke a key",
            "Keys",
            Key,
            |c| read!(c, |a| accounts::revoke_key(&c.app, &a, c.p("id")))
        ),
        // ── events and webhooks
        r!(
            "GET",
            "/v1/events",
            "List events (30 days)",
            "Events",
            Key,
            |c| read!(c, |a| events::list_events(
                &c.app,
                &a,
                c.q("type"),
                c.q("related"),
                c.limit(),
                c.q("cursor")
            ))
        ),
        r!(
            "GET",
            "/v1/events/{id}",
            "Read an event",
            "Events",
            Key,
            |c| read!(c, |a| events::get_event(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/events/{id}/redeliver",
            "Redeliver an event",
            "Events",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                events::redeliver(&app, &a, c.p("id"))
            })
        ),
        r!(
            "POST",
            "/v1/webhook_endpoints",
            "Create a webhook endpoint (the secret is shown once)",
            "Events",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| events::create_endpoint(
                &app, &a, &b
            ))
        ),
        r!(
            "GET",
            "/v1/webhook_endpoints",
            "List webhook endpoints",
            "Events",
            Key,
            |c| read!(c, |a| events::list_endpoints(&c.app, &a))
        ),
        r!(
            "GET",
            "/v1/webhook_endpoints/{id}",
            "Read a webhook endpoint",
            "Events",
            Key,
            |c| read!(c, |a| events::get_endpoint(&c.app, &a, c.p("id")))
        ),
        r!(
            "PATCH",
            "/v1/webhook_endpoints/{id}",
            "Update a webhook endpoint",
            "Events",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(events::update_endpoint(&c.app, &a, c.p("id"), &c.json()?).await)
            }
        ),
        r!(
            "DELETE",
            "/v1/webhook_endpoints/{id}",
            "Disable a webhook endpoint",
            "Events",
            Key,
            |c| read!(c, |a| events::delete_endpoint(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/webhook_endpoints/{id}/rotate_secret",
            "Rotate the signing secret (the old one works for 24 h)",
            "Events",
            Key,
            |c| write!(c, StatusCode::OK, |app, a, b| {
                let _ = b;
                events::rotate_secret(&app, &a, c.p("id"))
            })
        ),
        r!(
            "GET",
            "/v1/webhook_endpoints/{id}/deliveries",
            "Delivery attempts",
            "Events",
            Key,
            |c| read!(c, |a| events::deliveries(&c.app, &a, c.p("id")))
        ),
        // ── test mode
        r!(
            "POST",
            "/v1/test_clocks",
            "Create a test clock",
            "Test mode",
            Key,
            |c| write!(c, StatusCode::CREATED, |app, a, b| clocks::create(
                &app, &a, &b
            ))
        ),
        r!(
            "GET",
            "/v1/test_clocks/{id}",
            "Read a test clock",
            "Test mode",
            Key,
            |c| read!(c, |a| clocks::get(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/test_clocks/{id}/advance",
            "Advance: runs every clock-bound job and fires every webhook",
            "Test mode",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(clocks::advance(&c.app, &a, c.p("id"), &c.json()?).await)
            }
        ),
        r!(
            "DELETE",
            "/v1/test_clocks/{id}",
            "Delete a test clock",
            "Test mode",
            Key,
            |c| read!(c, |a| clocks::delete(&c.app, &a, c.p("id")))
        ),
        r!(
            "POST",
            "/v1/simulations/charges/{id}/{action}",
            "succeed | fail | dispute a charge",
            "Test mode",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(clocks::simulate_charge(&c.app, &a, c.p("id"), c.p("action")).await)
            }
        ),
        r!(
            "POST",
            "/v1/simulations/reservations/{id}/decline_next_capture",
            "The next capture on this reservation is declined",
            "Test mode",
            Key,
            |c| {
                let a = c.actor().await?;
                get_json(clocks::decline_next_capture(&c.app, &a, c.p("id")).await)
            }
        ),
        // ── inbound provider notifications (signed)
        r!(
            "POST",
            "/hooks/stripe",
            "Stripe notifications about the platform account",
            "Hooks",
            Public,
            |c| hook(c, "stripe", Endpoint::Platform).await
        ),
        r!(
            "POST",
            "/hooks/stripe/connect",
            "Stripe notifications about connected (payee) accounts",
            "Hooks",
            Public,
            |c| hook(c, "stripe", Endpoint::Connect).await
        ),
        r!(
            "POST",
            "/hooks/fake",
            "Sandbox-rail notifications (test deployments)",
            "Hooks",
            Public,
            |c| hook(c, "fake", Endpoint::Connect).await
        ),
    ]
}

/// The sign-in state cookie: provider, state, PKCE verifier and return path, sealed.
const SIGN_IN_COOKIE: &str = "ever_pay_oidc";

async fn sign_in_start(c: Ctx, provider: SignInProvider) -> ApiResult {
    let (url, state) = accounts::oidc_start(&c.app, provider, c.q("return_to").unwrap_or("/"))
        .await
        .map_err(Problem)?;
    let mut r = Redirect::to(&url).into_response();
    set_cookie(&mut r, SIGN_IN_COOKIE, &state, 600, &c.app);
    Ok(r)
}

async fn sign_in_return(c: Ctx, provider: SignInProvider) -> ApiResult {
    let state_cookie = cookie(&c.headers, SIGN_IN_COOKIE).ok_or_else(|| {
        Problem(EverPayError::Unauthenticated(
            "sign-in state missing".into(),
        ))
    })?;
    let (token, ret) = accounts::oidc_finish(
        &c.app,
        provider,
        c.q("code").unwrap_or_default(),
        c.q("state").unwrap_or_default(),
        &state_cookie,
    )
    .await
    .map_err(Problem)?;
    Ok(with_cookie(
        Redirect::to(&ret).into_response(),
        &token,
        &c.app,
    ))
}

async fn hook(c: Ctx, rail: &str, endpoint: Endpoint) -> ApiResult {
    let headers: Vec<(String, String)> = c
        .headers
        .iter()
        .filter_map(|(k, v)| {
            v.to_str()
                .ok()
                .map(|v| (k.as_str().to_string(), v.to_string()))
        })
        .collect();
    get_json(rails::ingest(&c.app, rail, endpoint, &headers, &c.body).await)
}

fn meta(app: &App) -> Value {
    // fees are shown as money per second and per hour, never as a fraction (FR-038): the rails and
    // the methods they take, without their raw economics
    let rails: Vec<Value> = app.reg.rails.values().map(|r| json!({ "id": r.id(), "methods": r.methods().iter().map(|m| json!({ "method": m.as_str() })).collect::<Vec<_>>() })).collect();
    json!({
        "object": "meta",
        "version": env!("CARGO_PKG_VERSION"),
        "api_version": crate::API_VERSION,
        "plugins": app.reg.manifests,
        "rails": rails,
        "holding_level": app.cfg.holding.as_str(),
        "flags": app.cfg.flags.to_json(),
        "shapes": app.reg.shape_list(),
        "test_rail": app.cfg.test_rail,
        "live_rail": app.cfg.live_rail,
        "dev_login": app.cfg.dev_login,
        // one value for clients that predate `sign_in_providers`: the first offered provider
        "sign_in": app.cfg.sign_in(),
        // the buttons to show, in order (Ever ID first unless the switch says otherwise)
        "sign_in_providers": accounts::sign_in_providers(&app.cfg),
        // the operator's own pages, for the sign-in page to link (null: the operator names none)
        "terms_url": app.cfg.terms_url,
        "privacy_url": app.cfg.privacy_url,
    })
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|c| c.split(';'))
        .find_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            (k == name).then(|| v.to_string())
        })
}

fn set_cookie(r: &mut Response, name: &str, value: &str, max_age: i64, app: &App) {
    let secure = if app.cfg.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let v = format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}");
    if let Ok(h) = HeaderValue::from_str(&v) {
        r.headers_mut().append(header::SET_COOKIE, h);
    }
}

fn with_cookie(mut r: Response, token: &str, app: &App) -> Response {
    set_cookie(
        &mut r,
        SESSION_COOKIE,
        token,
        accounts::SESSION_DAYS * 86_400,
        app,
    );
    r
}

fn method_filter(m: &str) -> MethodFilter {
    match m {
        "POST" => MethodFilter::POST,
        "PATCH" => MethodFilter::PATCH,
        "DELETE" => MethodFilter::DELETE,
        "PUT" => MethodFilter::PUT,
        _ => MethodFilter::GET,
    }
}

fn mount(mut router: Router<App>, routes: Vec<Route>) -> Router<App> {
    let mut by_path: std::collections::BTreeMap<&'static str, Vec<Route>> =
        std::collections::BTreeMap::new();
    for r in routes {
        by_path.entry(r.path).or_default().push(r);
    }
    for (path, rs) in by_path {
        let mut mr = axum::routing::MethodRouter::<App>::new();
        for r in rs {
            let h = r.handler;
            let tpl = r.path;
            let method = r.method;
            mr = mr.on(
                method_filter(r.method),
                move |State(app): State<App>,
                      ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
                      headers: HeaderMap,
                      raw: RawPathParams,
                      Query(query): Query<HashMap<String, String>>,
                      body: Bytes| async move {
                    let params: HashMap<String, String> = raw
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect();
                    let ip = crate::limit::client_ip(&headers, Some(addr));
                    if !tpl.starts_with("/healthz")
                        && !tpl.starts_with("/readyz")
                        && let Err(retry) = crate::limit::LIMITER.check(&headers, ip.as_deref())
                    {
                        return crate::limit::too_many(retry);
                    }
                    // a signed-in browser's write must come from this site: SameSite=Lax lets
                    // every page on a sibling subdomain send the session cookie
                    if !matches!(method, "GET" | "HEAD" | "OPTIONS")
                        && !headers.contains_key(header::AUTHORIZATION)
                        && crate::session_token(&headers).is_some()
                        && !crate::same_site_request(&app.cfg.public_url, &headers)
                    {
                        return Problem(EverPayError::Forbidden(
                            "a signed-in write must come from this site".into(),
                        ))
                        .into_response();
                    }
                    match h(Ctx {
                        app,
                        headers,
                        params,
                        query,
                        body,
                        ip,
                        path: tpl,
                    })
                    .await
                    {
                        Ok(r) => r,
                        Err(p) => p.into_response(),
                    }
                },
            );
        }
        router = router.route(path, mr);
    }
    router
}

/// The public origin.
pub fn public(app: App, dashboard: Option<PathBuf>, docs: Option<PathBuf>) -> Router {
    let mut router = mount(Router::new(), table()).route("/v1/live", get(crate::live::sse));
    let cors = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            "idempotency-key".parse().unwrap_or(header::ACCEPT),
            "ever-pay-version".parse().unwrap_or(header::ACCEPT),
            "last-event-id".parse().unwrap_or(header::ACCEPT),
            "ever-pay-approval".parse().unwrap_or(header::ACCEPT),
        ])
        .allow_origin(tower_http::cors::Any);
    if let Some(dir) = docs {
        let index = dir.join("index.html");
        router = router.nest_service("/docs", ServeDir::new(dir).fallback(ServeFile::new(index)));
    }
    if let Some(dir) = dashboard {
        let index = dir.join("index.html");
        router = router.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)));
    }
    router.layer(cors).with_state(app)
}

/// The admin origin (staff only).
pub fn admin(app: App, admin_dir: Option<PathBuf>) -> Router {
    let routes = vec![
        r!(
            "GET",
            "/admin/v1/overview",
            "Accounts, flows, charges, cases at a glance",
            "Admin",
            Key,
            |c| admin_read(c, |app| async move { admin_overview(&app).await }).await
        ),
        r!("GET", "/admin/v1/accounts", "Accounts", "Admin", Key, |c| {
            admin_read(c, |app| async move { admin_rows(&app, "select id, name, mode, ever_fee_ppm, created_at from ever_pay_account order by created_at desc limit 200").await }).await
        }),
        r!(
            "GET",
            "/admin/v1/reconciliation_cases",
            "Reconciliation cases",
            "Admin",
            Key,
            |c| {
                admin_read(c, |app| async move { admin_rows(&app, "select id, rail, position, as_of, ledger_minor, rail_minor, currency, status, opened_at from ever_pay_reconciliation_case order by opened_at desc limit 200").await }).await
            }
        ),
        r!("GET", "/admin/v1/disputes", "Disputes", "Admin", Key, |c| {
            admin_read(c, |app| async move { admin_rows(&app, "select id, account_id, charge_id, payee_id, amount_minor, status, outcome, opened_at, evidence_due_at from ever_pay_dispute order by opened_at desc limit 200").await }).await
        }),
        r!(
            "GET",
            "/admin/v1/audit",
            "The audit log",
            "Admin",
            Key,
            |c| {
                admin_read(c, |app| async move { admin_rows(&app, "select id, account_id, actor, action, object_type, object_id, decision, at from ever_pay_audit order by at desc limit 200").await }).await
            }
        ),
        r!(
            "GET",
            "/admin/v1/plugins",
            "Plugin state",
            "Admin",
            Key,
            |c| {
                admin_read(c, |app| async move { Ok(json!({ "object": "list", "data": app.reg.manifests, "flags": app.cfg.flags.to_json(), "holding_level": app.cfg.holding.as_str() })) }).await
            }
        ),
        r!(
            "GET",
            "/admin/v1/pipes/notes",
            "The notes catalogue for every shape",
            "Admin",
            Key,
            |c| {
                admin_read(c, |app| async move { Ok(json!({ "object": "list", "notes_version": ever_pay_pipe_api::NOTES_VERSION, "data": app.reg.shape_list() })) }).await
            }
        ),
        r!(
            "POST",
            "/admin/v1/verify-ledger",
            "Walk every shard: sequences, hash chain, zero-sum, running totals",
            "Admin",
            Key,
            |c| admin_read(c, |app| async move {
                ever_pay_ledger::verify(&app.pool)
                    .await
                    .map(|r| serde_json::to_value(r).unwrap_or_default())
            })
            .await
        ),
        r!(
            "POST",
            "/admin/v1/mirror-check",
            "Run the mirror check now",
            "Admin",
            Key,
            |c| admin_read(c, |app| async move {
                rails::mirror_check(&app)
                    .await
                    .map(|n| json!({ "cases_opened": n }))
            })
            .await
        ),
        r!("GET", "/healthz", "Liveness", "Meta", Public, |c| Ok(ok(
            StatusCode::OK,
            json!({ "ok": true })
        ))),
    ];
    let mut router = mount(Router::new(), routes);
    if let Some(dir) = admin_dir {
        let index = dir.join("index.html");
        router = router.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)));
    }
    router.with_state(app)
}

async fn admin_read<F, Fu>(c: Ctx, f: F) -> ApiResult
where
    F: FnOnce(App) -> Fu,
    Fu: Future<Output = ever_pay_core::Result<Value>>,
{
    let allowed = match c
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        Some(t)
            if c.app
                .cfg
                .admin_token
                .as_deref()
                .is_some_and(|a| a.len() >= 32 && subtle_eq(a, t)) =>
        {
            true
        }
        _ => match authenticate(&c.app, &c.headers).await {
            Ok(a) => accounts::is_admin(&c.app, &a),
            Err(_) => false,
        },
    };
    if !allowed {
        return Err(Problem(EverPayError::Forbidden("staff only".into())));
    }
    get_json(f(c.app.clone()).await)
}

fn subtle_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0_u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

async fn admin_rows(app: &App, sql: &'static str) -> ever_pay_core::Result<Value> {
    let rows: Vec<Value> = sqlx::query_scalar::<_, Value>(sqlx::AssertSqlSafe(format!(
        "select to_jsonb(t) from ({sql}) t"
    )))
    .fetch_all(&app.pool)
    .await
    .map_err(|e| EverPayError::Internal(e.to_string()))?;
    Ok(json!({ "object": "list", "data": rows }))
}

async fn admin_overview(app: &App) -> ever_pay_core::Result<Value> {
    let v: Value = sqlx::query_scalar(
        "select jsonb_build_object(
           'accounts', (select count(*) from ever_pay_account),
           'payees', (select count(*) from ever_pay_payee),
           'payers', (select count(*) from ever_pay_payer),
           'flows_active', (select count(*) from ever_pay_flow where status = 'active'),
           'flows_paused', (select count(*) from ever_pay_flow where status = 'paused'),
           'charges_succeeded_minor', (select coalesce(sum(amount_minor),0) from ever_pay_charge where status = 'succeeded' and kind in ('capture','charge')),
           'application_fees_minor', (select coalesce(sum(application_fee_minor),0) from ever_pay_charge where status = 'succeeded' and kind in ('capture','charge')),
           'open_cases', (select count(*) from ever_pay_reconciliation_case where status = 'open'),
           'open_disputes', (select count(*) from ever_pay_dispute where status = 'open'),
           'ledger_entries', (select count(*) from ever_pay_ledger_entry))",
    )
    .fetch_one(&app.pool)
    .await
    .map_err(|e| EverPayError::Internal(e.to_string()))?;
    Ok(json!({ "object": "admin_overview", "counts": v }))
}

/// Silence an unused import on some feature sets.
#[allow(dead_code)]
fn _unused(_: Id) {}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// An app that reaches no database: `GET /v1/meta` reads the configuration and the registry.
    fn offline_app(env: &'static [(&'static str, &'static str)]) -> App {
        let get = |k: &str| {
            env.iter()
                .find(|(name, _)| *name == k)
                .map(|(_, v)| (*v).to_string())
        };
        App {
            pool: sqlx::postgres::PgPoolOptions::new()
                .connect_lazy("postgres://nobody:nothing@127.0.0.1:9/none")
                .expect("lazy pool"),
            cfg: Arc::new(ever_pay_action::Config::from_lookup(get).expect("config")),
            reg: Arc::new(ever_pay_plugin_host::Registry::build(Vec::new()).expect("registry")),
            ids: Arc::new(ever_pay_core::SystemProvider),
            hub: ever_pay_realtime::Hub::new(),
            secrets: ever_pay_auth::SecretBox::new("unit-tests-only-secret-000000000000000000")
                .expect("secret box"),
            http: reqwest::Client::new(),
        }
    }

    #[tokio::test]
    async fn meta_names_the_operators_terms_and_privacy_policy() {
        let named = meta(&offline_app(&[
            ("EVER_PAY_TERMS_URL", "https://example.com/terms"),
            ("EVER_PAY_PRIVACY_URL", "https://example.com/privacy"),
        ]));
        assert_eq!(named["terms_url"], "https://example.com/terms");
        assert_eq!(named["privacy_url"], "https://example.com/privacy");

        let unnamed = meta(&offline_app(&[]));
        assert_eq!(unnamed["terms_url"], Value::Null);
        assert_eq!(unnamed["privacy_url"], Value::Null);
    }
}
