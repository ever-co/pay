// SPDX-License-Identifier: Apache-2.0
//! Events, the outbox dispatcher, webhooks and notifications (spec 004 US2–US3, FR-033).
//!
//! Every fact writes its event row and outbox row **in the same transaction**. After commit the
//! outbox row reaches the realtime hub of every node (`NOTIFY`), and one dispatcher claims it for
//! webhook deliveries and event-driven notices. Deliveries carry Standard Webhooks headers plus the
//! `Ever-Pay-Signature` mirror, and are retried for about 72 hours (ten attempts; three in test mode)
//! before the endpoint is disabled.

use serde_json::{Value, json};
use sqlx::postgres::PgListener;
use sqlx::{FromRow, PgConnection, Row};
use std::time::Duration as StdDuration;
use uuid::Uuid;

use ever_pay_auth::{ever_pay_signature, new_webhook_secret, standard_webhooks_signature};
use ever_pay_core::{EventType, EverPayError, IdKind, Instant, Result};
use ever_pay_db::{Job, db_err};
use ever_pay_notify_api::Notice;
use ever_pay_realtime::{HubMessage, public_projection};

use crate::actor::{Actor, Need, audit};
use crate::render::{id, list, ts};
use crate::{App, parse_id};

/// Retry schedule in seconds after each failed attempt (≈ 72 h over ten attempts).
pub const RETRY_S: &[i64] = &[
    60, 300, 1_800, 7_200, 18_000, 36_000, 36_000, 43_200, 43_200, 72_000,
];
/// Consecutive failed attempts (no success in between) after which an endpoint is disabled.
pub const DISABLE_AFTER_FAILURES: i32 = 33;
/// Attempts in test mode.
pub const TEST_ATTEMPTS: i32 = 3;

/// The related object of an event.
#[derive(Debug, Clone, Copy)]
pub struct Related {
    /// Its kind.
    pub kind: IdKind,
    /// Its id.
    pub id: Uuid,
}

fn object_name(kind: IdKind) -> &'static str {
    match kind {
        IdKind::Flow => "flow",
        IdKind::Payer => "payer",
        IdKind::Payee => "payee",
        IdKind::Pipe => "pipe",
        IdKind::Charge => "charge",
        IdKind::Dispute => "dispute",
        IdKind::Mandate => "mandate",
        IdKind::Approval => "approval",
        IdKind::TestClock => "test_clock",
        IdKind::Payout => "payout",
        IdKind::ReconciliationCase => "reconciliation_case",
        _ => "object",
    }
}

#[cfg(test)]
mod address_tests {
    use super::is_public_ip;

    #[test]
    fn private_and_reserved_addresses_are_not_public() {
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.180",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "240.0.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
        ] {
            assert!(!is_public_ip(a.parse().expect("ip")), "{a}");
        }
        for a in ["1.1.1.1", "93.184.216.34", "2606:4700:4700::1111"] {
            assert!(is_public_ip(a.parse().expect("ip")), "{a}");
        }
    }
}

fn url_path(kind: IdKind) -> &'static str {
    match kind {
        IdKind::Flow => "flows",
        IdKind::Payer => "payers",
        IdKind::Payee => "payees",
        IdKind::Pipe => "pipes",
        IdKind::Charge => "charges",
        IdKind::Dispute => "disputes",
        IdKind::Mandate => "mandates",
        IdKind::Approval => "approvals",
        IdKind::TestClock => "test_clocks",
        IdKind::Payout => "payouts",
        _ => "objects",
    }
}

/// Emit an event inside the caller's transaction. `topics` add to the object's own topic
/// (`flow:flow_…`) and `account`; `sync` rides the stream for flow events.
pub async fn emit(
    conn: &mut PgConnection,
    app: &App,
    account_id: Uuid,
    livemode: bool,
    event: EventType,
    related: Related,
    data: &Value,
    extra_topics: &[String],
    sync: Option<&Value>,
) -> Result<Uuid> {
    let event_id = app.new_id();
    let created = app.now();
    sqlx::query("insert into ever_pay_event (id, account_id, type, livemode, related_type, related_id, data) values ($1,$2,$3,$4,$5,$6,$7)")
        .bind(event_id)
        .bind(account_id)
        .bind(event.as_str())
        .bind(livemode)
        .bind(object_name(related.kind))
        .bind(related.id)
        .bind(data)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    let mut topics = vec![
        format!(
            "{}:{}",
            object_name(related.kind),
            id(related.kind, related.id)
        ),
        "account".to_string(),
    ];
    topics.extend(extra_topics.iter().cloned());
    let thin = json!({
        "id": id(IdKind::Event, event_id),
        "object": "event",
        "type": event.as_str(),
        "created": created.to_rfc3339(),
        "livemode": livemode,
        "related_object": { "id": id(related.kind, related.id), "type": object_name(related.kind), "url": format!("/v1/{}/{}", url_path(related.kind), id(related.kind, related.id)) },
    });
    let payload =
        json!({ "event_id": event_id, "topics": topics, "public": public_projection(&thin, sync) });
    ever_pay_db::outbox(
        conn,
        app.new_id(),
        Some(account_id),
        &topics[0],
        event.as_str(),
        &payload,
    )
    .await?;
    Ok(event_id)
}

#[derive(Debug, FromRow)]
#[allow(dead_code)]
struct EventRow {
    id: Uuid,
    account_id: Uuid,
    #[sqlx(rename = "type")]
    kind: String,
    livemode: bool,
    related_type: String,
    related_id: Uuid,
    data: Value,
    created_at: time::OffsetDateTime,
}

fn related_kind(t: &str) -> IdKind {
    match t {
        "flow" => IdKind::Flow,
        "payer" => IdKind::Payer,
        "payee" => IdKind::Payee,
        "pipe" => IdKind::Pipe,
        "charge" => IdKind::Charge,
        "dispute" => IdKind::Dispute,
        "mandate" => IdKind::Mandate,
        "approval" => IdKind::Approval,
        "test_clock" => IdKind::TestClock,
        "payout" => IdKind::Payout,
        _ => IdKind::Event,
    }
}

fn render_event(e: &EventRow, with_data: bool) -> Value {
    let k = related_kind(&e.related_type);
    let mut v = json!({
        "id": id(IdKind::Event, e.id),
        "object": "event",
        "type": e.kind,
        "created": ts(e.created_at),
        "livemode": e.livemode,
        "related_object": { "id": id(k, e.related_id), "type": e.related_type, "url": format!("/v1/{}/{}", url_path(k), id(k, e.related_id)) },
    });
    if with_data {
        v["data"] = json!({ "object": e.data });
    }
    v
}

/// `GET /v1/events`.
pub async fn list_events(
    app: &App,
    actor: &Actor,
    kind: Option<&str>,
    related: Option<&str>,
    limit: i64,
    cursor: Option<&str>,
) -> Result<Value> {
    actor.require(Need::Read, "events")?;
    let limit = limit.clamp(1, 100);
    let before: Option<Uuid> = cursor.map(|c| parse_id(IdKind::Event, c)).transpose()?;
    let rel: Option<Uuid> = related
        .and_then(|r| r.split_once('_').map(|(_, b)| b))
        .and_then(|b| ulid::Ulid::from_string(b).ok())
        .map(Uuid::from);
    let rows = sqlx::query_as::<_, EventRow>(
        "select id, account_id, type, livemode, related_type, related_id, data, created_at from ever_pay_event
         where account_id = $1 and ($2::text is null or type = $2) and ($3::uuid is null or related_id = $3) and ($4::uuid is null or id < $4)
           and created_at > now() - interval '30 days'
         order by id desc limit $5",
    )
    .bind(actor.account_id)
    .bind(kind)
    .bind(rel)
    .bind(before)
    .bind(limit + 1)
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    let has_more = rows.len() > usize::try_from(limit).unwrap_or(100);
    let data: Vec<Value> = rows
        .iter()
        .take(usize::try_from(limit).unwrap_or(100))
        .map(|e| render_event(e, true))
        .collect();
    let next = if has_more {
        rows.get(usize::try_from(limit - 1).unwrap_or(0))
            .map(|e| id(IdKind::Event, e.id))
    } else {
        None
    };
    Ok(list(data, has_more, next))
}

/// `GET /v1/events/{id}`.
pub async fn get_event(app: &App, actor: &Actor, event: &str) -> Result<Value> {
    actor.require(Need::Read, "events")?;
    let eid = parse_id(IdKind::Event, event)?;
    let e = sqlx::query_as::<_, EventRow>("select id, account_id, type, livemode, related_type, related_id, data, created_at from ever_pay_event where id = $1 and account_id = $2")
        .bind(eid)
        .bind(actor.account_id)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("event"))?;
    Ok(render_event(&e, true))
}

// ── Webhook endpoints ────────────────────────────────────────────────────────────────────────

#[derive(Debug, FromRow)]
#[allow(dead_code)]
struct EndpointRow {
    id: Uuid,
    account_id: Uuid,
    url: String,
    description: Option<String>,
    enabled_events: Vec<String>,
    secret_enc: Vec<u8>,
    status: String,
    consecutive_failures: i32,
    include_snapshot: bool,
    created_at: time::OffsetDateTime,
}

fn render_endpoint(e: &EndpointRow, livemode: bool, secret: Option<&str>) -> Value {
    let mut v = json!({
        "id": id(IdKind::WebhookEndpoint, e.id),
        "object": "webhook_endpoint",
        "livemode": livemode,
        "url": e.url,
        "description": e.description,
        "enabled_events": e.enabled_events,
        "include_snapshot": e.include_snapshot,
        "status": e.status,
        "consecutive_failures": e.consecutive_failures,
        "created": ts(e.created_at),
    });
    if let Some(s) = secret {
        v["secret"] = json!(s);
    }
    v
}

fn validate_events(events: &[String]) -> Result<()> {
    for e in events {
        if e != "*" && EventType::parse(e).is_none() {
            return Err(EverPayError::invalid(
                "enabled_events",
                format!("unknown event type `{e}`"),
            ));
        }
    }
    Ok(())
}

/// Whether an address is on the public internet (webhooks never go to private, loopback,
/// link-local, shared, documentation, benchmarking, multicast or reserved ranges).
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || v.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 shared
                || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
                || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15 benchmarking
                || o[0] >= 240)
        }
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let s = v.segments();
            !(v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local
                || (s[0] & 0xffc0) == 0xfe80 // link-local
                || (s[0] == 0x64 && s[1] == 0xff9b) // NAT64
                || s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        }
    }
}

/// Resolve an endpoint's host to the address delivery will connect to — refused when any address
/// it resolves to is not public (unless the deployment allows private endpoints).
async fn pinned_address(u: &url::Url, allow_private: bool) -> Result<std::net::SocketAddr> {
    let host = u
        .host_str()
        .ok_or_else(|| EverPayError::invalid("url", "no host"))?;
    let port = u.port_or_known_default().unwrap_or(443);
    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| EverPayError::Rail(format!("cannot resolve the endpoint's host: {e}")))?
        .collect();
    let first = *addrs
        .first()
        .ok_or_else(|| EverPayError::Rail("the endpoint's host has no address".into()))?;
    if !allow_private && addrs.iter().any(|a| !is_public_ip(a.ip())) {
        return Err(EverPayError::invalid(
            "url",
            "the endpoint resolves to a private or reserved address",
        ));
    }
    Ok(first)
}

/// Whether this endpoint may resolve to a private address: the deployment allows any, or names
/// the endpoint's host exactly.
fn private_ok(app: &App, url: &str) -> bool {
    app.cfg.webhook_allow_private
        || url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .is_some_and(|h| {
                app.cfg
                    .webhook_allow_hosts
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(&h))
            })
}

fn validate_url(url: &str, livemode: bool, allow_private: bool) -> Result<()> {
    let u = url::Url::parse(url).map_err(|_| EverPayError::invalid("url", "not a URL"))?;
    if !allow_private {
        let literal = match u.host() {
            Some(url::Host::Ipv4(v)) => Some(std::net::IpAddr::V4(v)),
            Some(url::Host::Ipv6(v)) => Some(std::net::IpAddr::V6(v)),
            _ => None,
        };
        let local_name = u.host_str().is_some_and(|h| {
            h == "localhost"
                || h.ends_with(".localhost")
                || h.ends_with(".local")
                || h.ends_with(".svc")
                || h.ends_with(".internal")
        });
        if local_name || literal.is_some_and(|ip| !is_public_ip(ip)) {
            return Err(EverPayError::invalid(
                "url",
                "webhook endpoints must be on the public internet",
            ));
        }
    }
    if livemode && u.scheme() != "https" {
        return Err(EverPayError::invalid(
            "url",
            "live endpoints must use https",
        ));
    }
    if !matches!(u.scheme(), "https" | "http") {
        return Err(EverPayError::invalid("url", "http or https only"));
    }
    Ok(())
}

/// `POST /v1/webhook_endpoints` — the secret is returned once.
pub async fn create_endpoint(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Admin, "webhook_endpoints")?;
    let url = body
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::invalid("url", "required"))?;
    validate_url(url, actor.livemode, private_ok(app, url))?;
    let events: Vec<String> = body
        .get("enabled_events")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_else(|| vec!["*".into()]);
    validate_events(&events)?;
    let secret = new_webhook_secret();
    let sealed = app.secrets.seal(secret.as_bytes())?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let row = sqlx::query_as::<_, EndpointRow>(
        "insert into ever_pay_webhook_endpoint (id, account_id, url, description, enabled_events, secret_enc, include_snapshot) values ($1,$2,$3,$4,$5,$6,$7)
         returning id, account_id, url, description, enabled_events, secret_enc, status, consecutive_failures, include_snapshot, created_at",
    )
    .bind(app.new_id())
    .bind(actor.account_id)
    .bind(url)
    .bind(body.get("description").and_then(|v| v.as_str()))
    .bind(&events)
    .bind(sealed)
    .bind(body.get("include_snapshot").and_then(Value::as_bool).unwrap_or(false))
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    audit(
        &mut tx,
        app,
        actor,
        "webhook_endpoint.create",
        Some(("webhook_endpoint", row.id)),
        "allowed",
        json!({ "url": url }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(render_endpoint(&row, actor.livemode, Some(&secret)))
}

async fn load_endpoint(app: &App, actor: &Actor, eid: &str) -> Result<EndpointRow> {
    let id = parse_id(IdKind::WebhookEndpoint, eid)?;
    sqlx::query_as::<_, EndpointRow>(
        "select id, account_id, url, description, enabled_events, secret_enc, status, consecutive_failures, include_snapshot, created_at from ever_pay_webhook_endpoint where id = $1 and account_id = $2",
    )
    .bind(id)
    .bind(actor.account_id)
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?
    .ok_or(EverPayError::NotFound("webhook_endpoint"))
}

/// `GET /v1/webhook_endpoints`.
pub async fn list_endpoints(app: &App, actor: &Actor) -> Result<Value> {
    actor.require(Need::Read, "webhook_endpoints")?;
    let rows = sqlx::query_as::<_, EndpointRow>(
        "select id, account_id, url, description, enabled_events, secret_enc, status, consecutive_failures, include_snapshot, created_at from ever_pay_webhook_endpoint where account_id = $1 order by created_at desc",
    )
    .bind(actor.account_id)
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    Ok(list(
        rows.iter()
            .map(|r| render_endpoint(r, actor.livemode, None))
            .collect(),
        false,
        None,
    ))
}

/// `GET /v1/webhook_endpoints/{id}`.
pub async fn get_endpoint(app: &App, actor: &Actor, eid: &str) -> Result<Value> {
    actor.require(Need::Read, "webhook_endpoints")?;
    Ok(render_endpoint(
        &load_endpoint(app, actor, eid).await?,
        actor.livemode,
        None,
    ))
}

/// `PATCH /v1/webhook_endpoints/{id}` (url, events, status enabled|disabled, description).
pub async fn update_endpoint(app: &App, actor: &Actor, eid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Admin, "webhook_endpoints")?;
    let e = load_endpoint(app, actor, eid).await?;
    let url = body
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or(&e.url)
        .to_string();
    validate_url(&url, actor.livemode, private_ok(app, &url))?;
    let events: Vec<String> = body
        .get("enabled_events")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or(e.enabled_events.clone());
    validate_events(&events)?;
    let status = body
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or(&e.status)
        .to_string();
    if !matches!(status.as_str(), "enabled" | "disabled") {
        return Err(EverPayError::invalid("status", "enabled | disabled"));
    }
    sqlx::query("update ever_pay_webhook_endpoint set url = $2, enabled_events = $3, status = $4, description = coalesce($5, description), consecutive_failures = case when $4 = 'enabled' then 0 else consecutive_failures end where id = $1")
        .bind(e.id)
        .bind(&url)
        .bind(&events)
        .bind(&status)
        .bind(body.get("description").and_then(|v| v.as_str()))
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    get_endpoint(app, actor, eid).await
}

/// `DELETE /v1/webhook_endpoints/{id}` — disables (the no-removal rule keeps the record).
pub async fn delete_endpoint(app: &App, actor: &Actor, eid: &str) -> Result<Value> {
    actor.require(Need::Admin, "webhook_endpoints")?;
    let e = load_endpoint(app, actor, eid).await?;
    sqlx::query("update ever_pay_webhook_endpoint set status = 'disabled', disabled_at = now() where id = $1").bind(e.id).execute(&app.pool).await.map_err(db_err)?;
    Ok(
        json!({ "id": id(IdKind::WebhookEndpoint, e.id), "object": "webhook_endpoint", "deleted": true }),
    )
}

/// `POST /v1/webhook_endpoints/{id}/rotate_secret` — the old secret stays valid for 24 h
/// (dual-key rotation).
pub async fn rotate_secret(app: &App, actor: &Actor, eid: &str) -> Result<Value> {
    actor.require(Need::Admin, "webhook_endpoints")?;
    let e = load_endpoint(app, actor, eid).await?;
    let secret = new_webhook_secret();
    sqlx::query("update ever_pay_webhook_endpoint set previous_secret_enc = secret_enc, previous_until = now() + interval '24 hours', secret_enc = $2 where id = $1")
        .bind(e.id)
        .bind(app.secrets.seal(secret.as_bytes())?)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    let e = load_endpoint(app, actor, eid).await?;
    Ok(render_endpoint(&e, actor.livemode, Some(&secret)))
}

/// `GET /v1/webhook_endpoints/{id}/deliveries`.
pub async fn deliveries(app: &App, actor: &Actor, eid: &str) -> Result<Value> {
    actor.require(Need::Read, "webhook_endpoints")?;
    let e = load_endpoint(app, actor, eid).await?;
    let rows = sqlx::query("select id, event_id, attempt, status, at, next_at, response_excerpt from ever_pay_webhook_delivery where endpoint_id = $1 order by at desc limit 100")
        .bind(e.id)
        .fetch_all(&app.pool)
        .await
        .map_err(db_err)?;
    let mut data = vec![];
    for r in rows {
        data.push(json!({
            "object": "webhook_delivery",
            "event": id(IdKind::Event, r.try_get("event_id").map_err(db_err)?),
            "attempt": r.try_get::<i32, _>("attempt").map_err(db_err)?,
            "status": r.try_get::<Option<i32>, _>("status").map_err(db_err)?,
            "at": ts(r.try_get("at").map_err(db_err)?),
            "next_at": r.try_get::<Option<time::OffsetDateTime>, _>("next_at").map_err(db_err)?.map(ts),
            "response_excerpt": r.try_get::<Option<String>, _>("response_excerpt").map_err(db_err)?,
        }));
    }
    Ok(list(data, false, None))
}

/// `POST /v1/events/{id}/redeliver` — to every enabled endpoint that wants it.
pub async fn redeliver(app: &App, actor: &Actor, event: &str) -> Result<Value> {
    actor.require(Need::Admin, "webhook_endpoints")?;
    let eid = parse_id(IdKind::Event, event)?;
    let row = sqlx::query("select type from ever_pay_event where id = $1 and account_id = $2")
        .bind(eid)
        .bind(actor.account_id)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("event"))?;
    let t: String = row.try_get("type").map_err(db_err)?;
    let n = enqueue_deliveries(app, actor.account_id, eid, &t, true).await?;
    Ok(json!({ "object": "redelivery", "event": event, "endpoints": n }))
}

async fn enqueue_deliveries(
    app: &App,
    account: Uuid,
    event_id: Uuid,
    event_type: &str,
    fresh: bool,
) -> Result<usize> {
    let eps: Vec<Uuid> = sqlx::query_scalar("select id from ever_pay_webhook_endpoint where account_id = $1 and status = 'enabled' and ('*' = any(enabled_events) or $2 = any(enabled_events))")
        .bind(account)
        .bind(event_type)
        .fetch_all(&app.pool)
        .await
        .map_err(db_err)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    for ep in &eps {
        let subject = format!(
            "{ep}:{event_id}{}",
            if fresh {
                format!(":{}", app.new_id().simple())
            } else {
                String::new()
            }
        );
        ever_pay_db::schedule(
            &mut conn,
            app.new_id(),
            "webhook_delivery",
            &subject,
            app.now().ns(),
            None,
            &json!({ "endpoint": ep, "event": event_id, "attempt": 1 }),
        )
        .await?;
    }
    Ok(eps.len())
}

/// Deliver one webhook attempt (the `webhook_delivery` job). Returns the next run instant on failure.
pub async fn deliver(app: &App, job: &Job) -> Result<Option<i64>> {
    let ep_id: Uuid = job
        .payload
        .get("endpoint")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| EverPayError::Internal("delivery without endpoint".into()))?;
    let ev_id: Uuid = job
        .payload
        .get("event")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| EverPayError::Internal("delivery without event".into()))?;
    let attempt = job
        .payload
        .get("attempt")
        .and_then(Value::as_i64)
        .and_then(|a| i32::try_from(a).ok())
        .unwrap_or(1);
    let Some(ep) = sqlx::query_as::<_, EndpointRow>(
        "select id, account_id, url, description, enabled_events, secret_enc, status, consecutive_failures, include_snapshot, created_at from ever_pay_webhook_endpoint where id = $1",
    )
    .bind(ep_id)
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?
    else {
        return Ok(None);
    };
    if ep.status != "enabled" {
        return Ok(None);
    }
    let ev = sqlx::query_as::<_, EventRow>("select id, account_id, type, livemode, related_type, related_id, data, created_at from ever_pay_event where id = $1")
        .bind(ev_id)
        .fetch_one(&app.pool)
        .await
        .map_err(db_err)?;
    let body = serde_json::to_vec(&render_event(&ev, ep.include_snapshot))
        .map_err(EverPayError::internal)?;
    let secret =
        String::from_utf8(app.secrets.open(&ep.secret_enc)?).map_err(EverPayError::internal)?;
    let now_s = app.now().ns() / 1_000_000_000;
    let msg_id = id(IdKind::Event, ev.id);
    // connect to the address checked here (no second lookup to rebind) and never follow a
    // redirect: a 3xx is an answer, not a new destination
    let target = url::Url::parse(&ep.url).map_err(EverPayError::internal)?;
    let client = match pinned_address(&target, private_ok(app, &ep.url)).await {
        Ok(addr) => reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .resolve(target.host_str().unwrap_or_default(), addr)
            .build()
            .map_err(EverPayError::internal),
        Err(e) => Err(e),
    };
    let resp = match client {
        Ok(c) => Ok(c
            .post(&ep.url)
            .timeout(StdDuration::from_secs(10))
            .header("content-type", "application/json")
            .header("user-agent", "Ever-Pay-Webhooks/1")
            .header("webhook-id", &msg_id)
            .header("webhook-timestamp", now_s.to_string())
            .header(
                "webhook-signature",
                standard_webhooks_signature(&secret, &msg_id, now_s, &body)?,
            )
            .header(
                "ever-pay-signature",
                ever_pay_signature(&secret, now_s, &body)?,
            )
            .body(body)
            .send()
            .await),
        Err(e) => Err(e),
    };
    let (status, excerpt, ok) = match resp {
        Err(e) => (None, e.to_string().chars().take(500).collect(), false),
        Ok(Err(e)) => (None, e.to_string().chars().take(500).collect(), false),
        Ok(Ok(r)) => {
            let s = r.status().as_u16();
            let text = r.text().await.unwrap_or_default();
            (
                Some(i32::from(s)),
                text.chars().take(500).collect::<String>(),
                (200..300).contains(&s),
            )
        }
    };
    // the first attempt plus one per step of the ladder (≈ 72 h)
    let max_attempts = if ev.livemode {
        i32::try_from(RETRY_S.len() + 1).unwrap_or(11)
    } else {
        TEST_ATTEMPTS
    };
    let next = if ok || attempt >= max_attempts {
        None
    } else {
        let wait = RETRY_S
            .get(usize::try_from(attempt - 1).unwrap_or(0))
            .copied()
            .unwrap_or(72_000);
        Some(app.now().ns() + wait * 1_000_000_000)
    };
    sqlx::query("insert into ever_pay_webhook_delivery (id, endpoint_id, event_id, attempt, status, next_at, response_excerpt) values ($1,$2,$3,$4,$5,$6,$7)")
        .bind(app.new_id())
        .bind(ep.id)
        .bind(ev.id)
        .bind(attempt)
        .bind(status)
        .bind(next.and_then(|n| Instant(n).to_datetime().ok()))
        .bind(&excerpt)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    if ok {
        sqlx::query("update ever_pay_webhook_endpoint set consecutive_failures = 0 where id = $1")
            .bind(ep.id)
            .execute(&app.pool)
            .await
            .map_err(db_err)?;
        return Ok(None);
    }
    let failures: i32 = sqlx::query_scalar("update ever_pay_webhook_endpoint set consecutive_failures = consecutive_failures + 1 where id = $1 returning consecutive_failures").bind(ep.id).fetch_one(&app.pool).await.map_err(db_err)?;
    // one event running out of attempts is not enough: the endpoint is disabled only after a run of
    // failures with no success in between (three events' worth)
    if next.is_none() && failures >= DISABLE_AFTER_FAILURES {
        tracing::warn!(endpoint = %ep.id, "webhook endpoint disabled after exhausting retries");
        sqlx::query("update ever_pay_webhook_endpoint set status = 'disabled', disabled_at = now() where id = $1").bind(ep.id).execute(&app.pool).await.map_err(db_err)?;
        return Ok(None);
    }
    if let Some(n) = next {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        ever_pay_db::schedule(
            &mut conn,
            app.new_id(),
            "webhook_delivery",
            &job.subject,
            n,
            None,
            &json!({ "endpoint": ep.id, "event": ev.id, "attempt": attempt + 1 }),
        )
        .await?;
    }
    Ok(next)
}

// ── The dispatcher ───────────────────────────────────────────────────────────────────────────

/// Claim committed outbox rows once: enqueue webhook deliveries and send event-driven notices.
pub async fn dispatch_once(app: &App) -> Result<usize> {
    let rows = sqlx::query(
        "update ever_pay_outbox set dispatched_at = now() where id in
           (select id from ever_pay_outbox where dispatched_at is null order by seq limit 200 for update skip locked)
         returning account_id, type, payload",
    )
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    for r in &rows {
        let account: Option<Uuid> = r.try_get("account_id").map_err(db_err)?;
        let t: String = r.try_get("type").map_err(db_err)?;
        let payload: Value = r.try_get("payload").map_err(db_err)?;
        let Some(account) = account else { continue };
        if let Some(ev) = payload
            .get("event_id")
            .and_then(|v| v.as_str())
            .and_then(|s| Uuid::parse_str(s).ok())
        {
            enqueue_deliveries(app, account, ev, &t, false).await?;
            if let Err(e) = notify(app, ev).await {
                tracing::warn!(error = %e, "notice not sent");
            }
        }
    }
    Ok(rows.len())
}

/// Listen for committed outbox rows and publish them to this node's hub. Reconnects forever.
pub async fn run_hub_listener(app: App) {
    loop {
        match PgListener::connect_with(&app.pool).await {
            Ok(mut l) => {
                if let Err(e) = l.listen("ever_pay_outbox").await {
                    tracing::warn!(error = %e, "listen failed");
                } else {
                    loop {
                        match l.recv().await {
                            Ok(n) => {
                                if let Ok(id) = Uuid::parse_str(n.payload())
                                    && let Err(e) = publish_row(&app, id).await
                                {
                                    tracing::warn!(error = %e, "hub publish failed");
                                }
                            }
                            Err(e) => {
                                tracing::warn!(error = %e, "listener lost; reconnecting");
                                break;
                            }
                        }
                    }
                }
            }
            Err(e) => tracing::warn!(error = %e, "cannot listen; retrying"),
        }
        tokio::time::sleep(StdDuration::from_secs(2)).await;
    }
}

async fn publish_row(app: &App, outbox_id: Uuid) -> Result<()> {
    let Some(r) =
        sqlx::query("select seq, account_id, type, payload from ever_pay_outbox where id = $1")
            .bind(outbox_id)
            .fetch_optional(&app.pool)
            .await
            .map_err(db_err)?
    else {
        return Ok(());
    };
    let payload: Value = r.try_get("payload").map_err(db_err)?;
    let topics: Vec<String> = payload
        .get("topics")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    app.hub.publish(HubMessage {
        seq: r.try_get("seq").map_err(db_err)?,
        account_id: r.try_get("account_id").map_err(db_err)?,
        topics,
        event_type: r.try_get("type").map_err(db_err)?,
        public: payload.get("public").cloned().unwrap_or(Value::Null),
    });
    Ok(())
}

// ── Event-driven notices (doc 10 §2: no engagement notices) ────────────────────────────────────

async fn notify(app: &App, event_id: Uuid) -> Result<()> {
    if app.reg.notifiers.is_empty() {
        return Ok(());
    }
    let ev = sqlx::query_as::<_, EventRow>("select id, account_id, type, livemode, related_type, related_id, data, created_at from ever_pay_event where id = $1")
        .bind(event_id)
        .fetch_one(&app.pool)
        .await
        .map_err(db_err)?;
    let wanted = [
        "charge.failed",
        "flow.paused",
        "flow.resumed",
        "flow.rate_changed",
        "payee.disconnected",
        "payee.restricted",
        "dispute.opened",
    ];
    if !wanted.contains(&ev.kind.as_str()) {
        return Ok(());
    }
    let d = &ev.data;
    let payer = d.get("payer").and_then(|v| v.as_str()).map(str::to_string);
    let payee = d.get("payee").and_then(|v| v.as_str()).map(str::to_string);
    let mut to: Vec<String> = vec![];
    for (table, pid) in [("ever_pay_payer", payer), ("ever_pay_payee", payee)] {
        let Some(pid) = pid
            .and_then(|p| p.split_once('_').map(|(_, b)| b.to_string()))
            .and_then(|b| ulid::Ulid::from_string(&b).ok())
            .map(Uuid::from)
        else {
            continue;
        };
        let q = format!("select email from {table} where id = $1");
        if let Some(e) = sqlx::query_scalar::<_, Option<String>>(sqlx::AssertSqlSafe(q))
            .bind(pid)
            .fetch_optional(&app.pool)
            .await
            .map_err(db_err)?
            .flatten()
        {
            to.push(e);
        }
    }
    if ev.related_type == "payee"
        && let Some(e) = d.get("email").and_then(|v| v.as_str())
    {
        to.push(e.to_string());
    }
    let (subject, body) = match ev.kind.as_str() {
        "charge.failed" => (
            "A charge failed and the flow is paused",
            "A charge for time worked could not be made. The flow is paused until the payment method is fixed and the flow is resumed. Nothing more is billed meanwhile.",
        ),
        "flow.paused" => (
            "A flow paused",
            "A flow paused. No time is billed while it is paused.",
        ),
        "flow.resumed" => (
            "A flow resumed",
            "A flow resumed. Time is billed again from now.",
        ),
        "flow.rate_changed" => (
            "A rate changed",
            "The rate of a flow changed. The new rate applies from the change onward.",
        ),
        "payee.disconnected" => (
            "Your payment account is disconnected",
            "Your payment account was disconnected. Flows to you are paused until you connect again.",
        ),
        "payee.restricted" => (
            "Your payment account needs attention",
            "Your payment provider asks for more information before charges can continue.",
        ),
        _ => (
            "A charge was disputed",
            "A payer disputed a charge. The evidence pack is ready in your dashboard.",
        ),
    };
    for addr in to {
        let n = Notice {
            to: addr,
            event_type: ev.kind.clone(),
            subject: subject.into(),
            body: body.into(),
        };
        for notifier in &app.reg.notifiers {
            if let Err(e) = notifier.send(&n).await {
                tracing::warn!(notifier = notifier.id(), error = %e, "notice failed");
            }
        }
    }
    Ok(())
}
