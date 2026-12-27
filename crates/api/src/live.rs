// SPDX-License-Identifier: Apache-2.0
//! `GET /v1/live?topics=…` — the live stream (constitution V, spec 004 US3). A `sync` per flow on
//! connect, then `event` frames (the public projection) and fresh `sync`s on every transition; a
//! comment every 15 s keeps proxies open. Topics are limited to the caller's own objects. Money
//! actions never ride the stream; the stream is never a dependency.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures::stream::{self, Stream, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio_stream::wrappers::BroadcastStream;
use uuid::Uuid;

use ever_pay_action::App;
use ever_pay_action::actor::Credential;
use ever_pay_core::IdKind;

use crate::{Problem, authenticate};

/// The SSE handler.
pub async fn sse(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> axum::response::Response {
    match open(app, headers, q).await {
        Ok(s) => s.into_response(),
        Err(p) => p.into_response(),
    }
}

async fn open(
    app: App,
    headers: HeaderMap,
    q: HashMap<String, String>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Problem> {
    let actor = authenticate(&app, &headers).await?;
    actor
        .require(ever_pay_action::actor::Need::Read, "live")
        .map_err(Problem)?;
    let mut topics: Vec<String> = q
        .get("topics")
        .map(|t| {
            t.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if let Credential::Portal {
        party_kind,
        party_id,
    } = &actor.cred
    {
        let own = format!(
            "{}:{}",
            party_kind,
            ever_pay_core::Id(*party_id).display(if party_kind == "payee" {
                IdKind::Payee
            } else {
                IdKind::Payer
            })
        );
        // a portal follows its own party and only the flows that party is on
        let mut conn = app
            .pool
            .acquire()
            .await
            .map_err(|e| Problem(ever_pay_core::EverPayError::Internal(e.to_string())))?;
        let mut kept = vec![];
        for t in topics {
            if t == own {
                kept.push(t);
            } else if let Some(fid) = t
                .strip_prefix("flow:")
                .and_then(|f| ever_pay_action::parse_id(IdKind::Flow, f).ok())
            {
                let column = if party_kind == "payee" {
                    "payee_id"
                } else {
                    "payer_id"
                };
                let sql = format!(
                    "select exists(select 1 from ever_pay_flow where id = $1 and account_id = $2 and {column} = $3)"
                );
                let mine: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                    .bind(fid)
                    .bind(actor.account_id)
                    .bind(party_id)
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap_or(false);
                if mine {
                    kept.push(t);
                }
            }
        }
        topics = kept;
        if topics.is_empty() {
            topics.push(own);
        }
    }
    if matches!(
        actor.cred,
        Credential::Key {
            kind: ever_pay_auth::KeyKind::Publishable,
            ..
        }
    ) {
        // a publishable key drives public tickers: named flows only, never the whole account
        topics.retain(|t| t.starts_with("flow:"));
        if topics.is_empty() {
            return Err(Problem(ever_pay_core::EverPayError::invalid(
                "topics",
                "a publishable key streams named flows only (`topics=flow:flw_…`)",
            )));
        }
    }
    if topics.is_empty() {
        topics.push("account".into());
    }
    // initial syncs for the flows the topics name
    let mut initial: Vec<Value> = vec![];
    let mut conn = app
        .pool
        .acquire()
        .await
        .map_err(|e| Problem(ever_pay_core::EverPayError::Internal(e.to_string())))?;
    for t in &topics {
        let (kind, idv) = t.split_once(':').unwrap_or((t.as_str(), ""));
        let flows: Vec<Uuid> = match kind {
            "flow" => ever_pay_action::parse_id(IdKind::Flow, idv).ok().into_iter().collect(),
            "payee" => match ever_pay_action::parse_id(IdKind::Payee, idv) {
                Ok(p) => sqlx::query_scalar("select id from ever_pay_flow where payee_id = $1 and account_id = $2 and status <> 'closed'").bind(p).bind(actor.account_id).fetch_all(&mut *conn).await.unwrap_or_default(),
                Err(_) => vec![],
            },
            "payer" => match ever_pay_action::parse_id(IdKind::Payer, idv) {
                Ok(p) => sqlx::query_scalar("select id from ever_pay_flow where payer_id = $1 and account_id = $2 and status <> 'closed'").bind(p).bind(actor.account_id).fetch_all(&mut *conn).await.unwrap_or_default(),
                Err(_) => vec![],
            },
            _ => vec![],
        };
        for f in flows {
            if let Ok(v) = ever_pay_action::flows::get(
                &app,
                &actor,
                &ever_pay_core::Id(f).display(IdKind::Flow),
                false,
            )
            .await
            {
                initial.push(v["sync"].clone());
            }
        }
    }
    drop(conn);
    let account = actor.account_id;
    let want = topics.clone();
    let first = stream::iter(
        initial
            .into_iter()
            .map(|s| Ok::<Event, Infallible>(Event::default().event("sync").data(s.to_string()))),
    );
    let hello = stream::once(async move {
        Ok::<Event, Infallible>(
            Event::default()
                .event("ready")
                .data(json!({ "topics": want }).to_string()),
        )
    });
    let rx = BroadcastStream::new(app.hub.subscribe());
    let live = rx.filter_map(move |m| {
        let topics = topics.clone();
        async move {
            match m {
                Ok(m)
                    if m.account_id == Some(account)
                        && m.topics.iter().any(|t| {
                            topics.contains(t) || topics.iter().any(|w| w == "account")
                        }) =>
                {
                    let mut out = vec![];
                    if let Some(s) = m.public.get("sync").filter(|s| !s.is_null()) {
                        out.push(Ok(Event::default()
                            .event("sync")
                            .id(m.seq.to_string())
                            .data(s.to_string())));
                    }
                    let mut e = m.public.clone();
                    if let Value::Object(map) = &mut e {
                        map.remove("sync");
                    }
                    out.push(Ok(Event::default()
                        .event("event")
                        .id(m.seq.to_string())
                        .data(e.to_string())));
                    Some(stream::iter(out))
                }
                // a lagging subscriber is told to re-sync rather than buffered without bound
                Err(_) => Some(stream::iter(vec![Ok(Event::default()
                    .event("resync")
                    .data("{}"))])),
                _ => None,
            }
        }
    });
    let s = hello.chain(first).chain(live.flatten());
    Ok(Sse::new(s).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    ))
}
