// SPDX-License-Identifier: Apache-2.0
//! Payers and payees, the payee's own provider account (connect), payment methods saved once on
//! Ever's platform customer, hosted sessions, balances and state documents (specs 004, 005).
//!
//! On `stripe_direct` Ever stores only the payee's account id and dashboard link (spec 004 US8:
//! asserted — no token, no balance beyond the mirror, no document), and only the payment method's
//! reference, brand, last four, expiry, funding and country (SAQ A).

use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, Row};
use uuid::Uuid;

use ever_pay_core::{
    Currency, EventType, EverPayError, IdKind, Instant, Money, NANO_PER_MINOR, Result,
};
use ever_pay_db::db_err;
use ever_pay_policy_api::{RiskContext, RiskDecision};
use ever_pay_rail_api::{MethodKind, RailError};

use crate::actor::{Actor, Need, audit};
use crate::events::{Related, emit};
use crate::render::{ChargeRow, charge, id, list, money, oid, ts};
use crate::{App, parse_id};

/// Hosted sessions live this long (spec 004: 30 minutes; a new one is a call away).
pub const SESSION_TTL_S: i64 = 30 * 60;

/// Map a rail error to the domain error.
#[must_use]
pub fn rail_err(e: RailError) -> EverPayError {
    match e {
        RailError::NeedsPayer { code, url, .. } => EverPayError::conflict_with(
            "payer_action_required",
            format!("the payer must act: {code}"),
            json!({ "next_action_url": url }),
        ),
        RailError::Declined { code } => EverPayError::conflict_with(
            "charge_declined",
            format!("declined: {code}"),
            json!({ "decline_code": code }),
        ),
        RailError::PayeeUnavailable(m) => EverPayError::conflict("payee_unavailable", m),
        RailError::Invalid(m) => EverPayError::Rail(format!("rail refused the request: {m}")),
        RailError::Transient(m) => EverPayError::Rail(m),
        RailError::NotConfigured(m) => EverPayError::conflict("rail_not_configured", m),
    }
}

// ── Rows ───────────────────────────────────────────────────────────────────────────────────────

/// A payer row.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct PayerRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub external_id: Option<String>,
    pub tier: i16,
    pub country: Option<String>,
    pub funding_policy: Value,
    pub default_pipe_id: Option<Uuid>,
    pub platform_customer_ref: Option<String>,
    pub standing: String,
    pub created_ip: Option<String>,
    pub metadata: Value,
    pub offboarded_at: Option<time::OffsetDateTime>,
    pub test_clock_id: Option<Uuid>,
    pub created_at: time::OffsetDateTime,
}

/// A payee row.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct PayeeRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub external_id: Option<String>,
    pub country: Option<String>,
    pub kind: String,
    pub connect_provider: Option<String>,
    pub provider_account_ref: Option<String>,
    pub connect_status: String,
    pub requirements_url: Option<String>,
    pub dashboard_url: Option<String>,
    pub connected_at: Option<time::OffsetDateTime>,
    pub disconnected_at: Option<time::OffsetDateTime>,
    pub provider_balance_available_minor: Option<i64>,
    pub provider_balance_pending_minor: Option<i64>,
    pub provider_balance_as_of: Option<time::OffsetDateTime>,
    pub payout_policy: Value,
    pub link: Option<String>,
    pub tier: i16,
    pub metadata: Value,
    pub offboarded_at: Option<time::OffsetDateTime>,
    pub created_at: time::OffsetDateTime,
}

/// A saved payment method.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct PmRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub payer_id: Uuid,
    pub rail: String,
    pub kind: String,
    pub rail_ref: String,
    pub brand: Option<String>,
    pub last4: Option<String>,
    pub exp_month: Option<i16>,
    pub exp_year: Option<i16>,
    pub funding: Option<String>,
    pub issuer_country: Option<String>,
    pub mandate_accepted_at: Option<time::OffsetDateTime>,
    pub mandate_text: Option<String>,
    pub first_use_done: bool,
    pub status: String,
    pub created_at: time::OffsetDateTime,
}

/// Load a payer of the account.
pub async fn load_payer(conn: &mut PgConnection, account: Uuid, payer: Uuid) -> Result<PayerRow> {
    sqlx::query_as::<_, PayerRow>("select * from ever_pay_payer where id = $1 and account_id = $2")
        .bind(payer)
        .bind(account)
        .fetch_optional(conn)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("payer"))
}

/// Load a payee of the account.
pub async fn load_payee(conn: &mut PgConnection, account: Uuid, payee: Uuid) -> Result<PayeeRow> {
    sqlx::query_as::<_, PayeeRow>("select * from ever_pay_payee where id = $1 and account_id = $2")
        .bind(payee)
        .bind(account)
        .fetch_optional(conn)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("payee"))
}

/// The payee's standing (doc 08 §3).
#[must_use]
pub fn standing(p: &PayeeRow) -> &'static str {
    match p.connect_status.as_str() {
        "connected" => "can_receive",
        "needs_attention" => "needs_attention",
        "disconnected" => "restricted",
        _ => "needs_connect",
    }
}

/// Render a payee.
#[must_use]
pub fn render_payee(p: &PayeeRow, livemode: bool) -> Value {
    json!({
        "id": id(IdKind::Payee, p.id),
        "object": "payee",
        "livemode": livemode,
        "name": p.name,
        "email": p.email,
        "external_id": p.external_id,
        "country": p.country,
        "kind": p.kind,
        "connect": { "provider": p.connect_provider, "account_id": p.provider_account_ref, "status": p.connect_status, "dashboard_url": p.dashboard_url, "requirements_url": p.requirements_url, "connected_at": p.connected_at.map(ts) },
        "standing": standing(p),
        "link": p.link,
        "metadata": p.metadata,
        "created": ts(p.created_at),
    })
}

/// Render a payment method.
#[must_use]
pub fn render_pm(m: &PmRow, livemode: bool, usable_on: &[Uuid]) -> Value {
    json!({
        "id": id(IdKind::PaymentMethod, m.id),
        "object": "payment_method",
        "livemode": livemode,
        "payer": id(IdKind::Payer, m.payer_id),
        "kind": m.kind,
        "brand": m.brand,
        "last4": m.last4,
        "exp_month": m.exp_month,
        "exp_year": m.exp_year,
        "funding": m.funding,
        "mandate": { "accepted_at": m.mandate_accepted_at.map(ts), "text": m.mandate_text },
        "status": m.status,
        "usable_on": usable_on.iter().map(|u| id(IdKind::Payee, *u)).collect::<Vec<_>>(),
        "created": ts(m.created_at),
    })
}

async fn payer_pms(conn: &mut PgConnection, payer: Uuid) -> Result<Vec<PmRow>> {
    sqlx::query_as::<_, PmRow>("select * from ever_pay_payment_method where payer_id = $1 and status = 'active' order by created_at desc").bind(payer).fetch_all(conn).await.map_err(db_err)
}

async fn usable_on(conn: &mut PgConnection, payer: Uuid) -> Result<Vec<Uuid>> {
    sqlx::query_scalar("select payee_id from ever_pay_pipe_party where payer_id = $1")
        .bind(payer)
        .fetch_all(conn)
        .await
        .map_err(db_err)
}

/// The payer's charges summary: next charge, today, this week (direct pipes, doc 08 §2).
pub async fn payer_charges_summary(
    conn: &mut PgConnection,
    app: &App,
    p: &PayerRow,
) -> Result<Value> {
    let now = app.now_for(p.test_clock_id).await?;
    let day = 86_400_000_000_000_i64;
    let today_start = now.ns() - now.ns().rem_euclid(day);
    let week_start = today_start - 6 * day;
    let r = sqlx::query(
        "select coalesce(sum(amount_minor) filter (where succeeded_at >= $2), 0)::bigint as today,
                coalesce(sum(amount_minor) filter (where succeeded_at >= $3), 0)::bigint as week
         from ever_pay_charge where payer_id = $1 and status = 'succeeded' and kind in ('capture','charge')",
    )
    .bind(p.id)
    .bind(Instant(today_start).to_datetime()?)
    .bind(Instant(week_start).to_datetime()?)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let next = sqlx::query("select id, block_through_ns, due_minor, funding_mode, rate_num, rate_den, settled_through_ns, block_from_ns, currency from ever_pay_flow where payer_id = $1 and status in ('active','paused') and block_through_ns is not null order by block_through_ns limit 1")
        .bind(p.id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?;
    let cur = Currency::Usd;
    let next = match next {
        Some(n) => {
            let bt: i64 = n.try_get("block_through_ns").map_err(db_err)?;
            let due: i64 = n.try_get("due_minor").map_err(db_err)?;
            let num: i64 = n.try_get("rate_num").map_err(db_err)?;
            let den: i64 = n.try_get("rate_den").map_err(db_err)?;
            let st: i64 = n.try_get("settled_through_ns").map_err(db_err)?;
            let rate = ever_pay_core::Rate::from_parts(
                i128::from(num),
                u64::try_from(den).unwrap_or(1),
                cur,
            )?;
            let more = rate.accrue(bt - st)? / NANO_PER_MINOR;
            json!({ "at": Instant(bt).to_rfc3339(), "amount": money(due + i64::try_from(more).unwrap_or(0), cur), "kind": if n.try_get::<String, _>("funding_mode").map_err(db_err)? == "reserve" { "capture" } else { "charge" }, "flow": id(IdKind::Flow, n.try_get("id").map_err(db_err)?) })
        }
        None => Value::Null,
    };
    Ok(
        json!({ "next": next, "today": money(r.try_get("today").map_err(db_err)?, cur), "this_week": money(r.try_get("week").map_err(db_err)?, cur) }),
    )
}

/// Render a payer (with its payment methods and charges summary).
pub async fn render_payer(
    conn: &mut PgConnection,
    app: &App,
    p: &PayerRow,
    livemode: bool,
) -> Result<Value> {
    let pms = payer_pms(conn, p.id).await?;
    let on = usable_on(conn, p.id).await?;
    Ok(json!({
        "id": id(IdKind::Payer, p.id),
        "object": "payer",
        "livemode": livemode,
        "name": p.name,
        "email": p.email,
        "external_id": p.external_id,
        "country": p.country,
        "tier": p.tier,
        "default_pipe": oid(IdKind::Pipe, p.default_pipe_id),
        "payment_methods": pms.iter().map(|m| render_pm(m, livemode, &on)).collect::<Vec<_>>(),
        "charges": payer_charges_summary(conn, app, p).await?,
        "test_clock": oid(IdKind::TestClock, p.test_clock_id),
        "metadata": p.metadata,
        "created": ts(p.created_at),
    }))
}

fn str_field<'a>(b: &'a Value, k: &str) -> Option<&'a str> {
    b.get(k).and_then(|v| v.as_str())
}

/// Run the risk gates; the first refusal wins.
pub fn gate(app: &App, ctx: &RiskContext) -> Result<()> {
    for g in &app.reg.risk_gates {
        match g.check(ctx) {
            RiskDecision::Allow => {}
            RiskDecision::Refuse { slug, detail } => {
                return Err(EverPayError::Conflict {
                    slug,
                    detail,
                    extra: json!({ "gate": g.id() }),
                });
            }
            RiskDecision::Confirm { detail } => {
                return Err(EverPayError::ConfirmationRequired {
                    detail,
                    extra: json!({ "gate": g.id() }),
                });
            }
        }
    }
    Ok(())
}

// ── Payers ─────────────────────────────────────────────────────────────────────────────────────

/// `POST /v1/payers`.
pub async fn create_payer(
    app: &App,
    actor: &Actor,
    body: &Value,
    ip: Option<&str>,
) -> Result<Value> {
    actor.require(Need::Write, "payers")?;
    let name = str_field(body, "name").ok_or_else(|| EverPayError::invalid("name", "required"))?;
    let clock = str_field(body, "test_clock")
        .map(|c| parse_id(IdKind::TestClock, c))
        .transpose()?;
    if clock.is_some() && actor.livemode {
        return Err(EverPayError::invalid(
            "test_clock",
            "test clocks exist in test mode only",
        ));
    }
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    // the per-address cap guards self-serve sign-ups in live mode; an integrator's server (secret
    // or restricted key) creates payers for many people from one address, and test mode is free
    if let Some(ip) = ip.filter(|_| actor.livemode && !actor.is_server_key()) {
        let n: i64 = sqlx::query_scalar("select count(*) from ever_pay_payer where account_id = $2 and created_ip = $1 and created_at > now() - interval '1 day'").bind(ip).bind(actor.account_id).fetch_one(&mut *tx).await.map_err(db_err)?;
        gate(
            app,
            &RiskContext {
                action: "create_payer".into(),
                new_payers_from_ip_today: u32::try_from(n + 1).unwrap_or(u32::MAX),
                ..RiskContext::default()
            },
        )?;
    }
    let default_pipe = str_field(body, "default_pipe")
        .map(|p| parse_id(IdKind::Pipe, p))
        .transpose()?;
    if let Some(dp) = default_pipe {
        crate::pipes::load(&mut tx, actor.account_id, dp).await?;
    }
    let p = sqlx::query_as::<_, PayerRow>(
        "insert into ever_pay_payer (id, account_id, name, email, external_id, country, funding_policy, default_pipe_id, created_ip, metadata, test_clock_id)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) returning *",
    )
    .bind(app.new_id())
    .bind(actor.account_id)
    .bind(name)
    .bind(str_field(body, "email"))
    .bind(str_field(body, "external_id"))
    .bind(str_field(body, "country"))
    .bind(body.get("funding_policy").cloned().unwrap_or_else(|| json!({})))
    .bind(default_pipe)
    .bind(ip)
    .bind(body.get("metadata").cloned().unwrap_or_else(|| json!({})))
    .bind(clock)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => EverPayError::conflict("external_id_taken", "a payer with this external_id exists"),
        other => db_err(other),
    })?;
    let out = render_payer(&mut tx, app, &p, actor.livemode).await?;
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::PayerCreated,
        Related {
            kind: IdKind::Payer,
            id: p.id,
        },
        &out,
        &[],
        None,
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(out)
}

/// `GET /v1/payers/{id}`.
pub async fn get_payer(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "payers")?;
    let id = parse_id(IdKind::Payer, pid)?;
    actor.require_party("payer", id)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = load_payer(&mut conn, actor.account_id, id).await?;
    render_payer(&mut conn, app, &p, actor.livemode).await
}

/// `GET /v1/payers` (`?external_id=`, `?email=`).
pub async fn list_payers(
    app: &App,
    actor: &Actor,
    external_id: Option<&str>,
    email: Option<&str>,
    limit: i64,
    cursor: Option<&str>,
) -> Result<Value> {
    actor.require(Need::Read, "payers")?;
    actor.deny_portal()?;
    let limit = limit.clamp(1, 100);
    let before = cursor.map(|c| parse_id(IdKind::Payer, c)).transpose()?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let rows = sqlx::query_as::<_, PayerRow>(
        "select * from ever_pay_payer where account_id = $1 and ($2::text is null or external_id = $2) and ($3::text is null or email = $3) and ($4::uuid is null or id < $4) order by id desc limit $5",
    )
    .bind(actor.account_id)
    .bind(external_id)
    .bind(email)
    .bind(before)
    .bind(limit + 1)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let n = usize::try_from(limit).unwrap_or(100);
    let has_more = rows.len() > n;
    let mut data = vec![];
    for p in rows.iter().take(n) {
        data.push(render_payer(&mut conn, app, p, actor.livemode).await?);
    }
    let next = if has_more {
        rows.get(n - 1).map(|p| id(IdKind::Payer, p.id))
    } else {
        None
    };
    Ok(list(data, has_more, next))
}

/// `PATCH /v1/payers/{id}`.
pub async fn update_payer(app: &App, actor: &Actor, pid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Write, "payers")?;
    let pid = parse_id(IdKind::Payer, pid)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    load_payer(&mut tx, actor.account_id, pid).await?;
    let dp = str_field(body, "default_pipe")
        .map(|p| parse_id(IdKind::Pipe, p))
        .transpose()?;
    if let Some(dp) = dp {
        crate::pipes::load(&mut tx, actor.account_id, dp).await?;
    }
    sqlx::query("update ever_pay_payer set name = coalesce($2, name), email = coalesce($3, email), default_pipe_id = coalesce($4, default_pipe_id), metadata = coalesce($5, metadata), funding_policy = coalesce($6, funding_policy) where id = $1")
        .bind(pid)
        .bind(str_field(body, "name"))
        .bind(str_field(body, "email"))
        .bind(dp)
        .bind(body.get("metadata"))
        .bind(body.get("funding_policy"))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let p = load_payer(&mut tx, actor.account_id, pid).await?;
    let out = render_payer(&mut tx, app, &p, actor.livemode).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(out)
}

/// `GET /v1/payers/{id}/payment_methods`.
pub async fn list_pms(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "payers")?;
    let pid = parse_id(IdKind::Payer, pid)?;
    actor.require_party("payer", pid)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    load_payer(&mut conn, actor.account_id, pid).await?;
    let on = usable_on(&mut conn, pid).await?;
    let pms = payer_pms(&mut conn, pid).await?;
    Ok(list(
        pms.iter()
            .map(|m| render_pm(m, actor.livemode, &on))
            .collect(),
        false,
        None,
    ))
}

/// `DELETE /v1/payers/{id}/payment_methods/{pm}` — running flows that use it pause with
/// `payer_has_no_payment_method` (spec 005 US2.3).
pub async fn remove_pm(app: &App, actor: &Actor, pid: &str, pm: &str) -> Result<Value> {
    actor.require(Need::Write, "payers")?;
    let pid = parse_id(IdKind::Payer, pid)?;
    let pmid = parse_id(IdKind::PaymentMethod, pm)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let r = sqlx::query("update ever_pay_payment_method set status = 'removed' where id = $1 and payer_id = $2 and account_id = $3").bind(pmid).bind(pid).bind(actor.account_id).execute(&mut *tx).await.map_err(db_err)?;
    if r.rows_affected() == 0 {
        return Err(EverPayError::NotFound("payment_method"));
    }
    emit(&mut tx, app, actor.account_id, actor.livemode, EventType::PayerPaymentMethodRemoved, Related { kind: IdKind::Payer, id: pid }, &json!({ "payer": id(IdKind::Payer, pid), "payment_method": id(IdKind::PaymentMethod, pmid) }), &[], None).await?;
    let flows: Vec<Uuid> = sqlx::query_scalar(
        "select id from ever_pay_flow where payment_method_id = $1 and status <> 'closed'",
    )
    .bind(pmid)
    .fetch_all(&mut *tx)
    .await
    .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    for f in flows {
        if let Err(e) = crate::flows::system_pause(app, f, "payer_has_no_payment_method").await {
            tracing::warn!(flow = %f, error = %e, "pause after method removal failed");
        }
    }
    Ok(
        json!({ "id": id(IdKind::PaymentMethod, pmid), "object": "payment_method", "status": "removed" }),
    )
}

// ── Payees ─────────────────────────────────────────────────────────────────────────────────────

/// `POST /v1/payees`.
pub async fn create_payee(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Write, "payees")?;
    let name = str_field(body, "name").ok_or_else(|| EverPayError::invalid("name", "required"))?;
    let kind = str_field(body, "kind").unwrap_or("human");
    if !matches!(kind, "human" | "software" | "agent_operator") {
        return Err(EverPayError::invalid(
            "kind",
            "human | software | agent_operator",
        ));
    }
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let p = sqlx::query_as::<_, PayeeRow>(
        "insert into ever_pay_payee (id, account_id, name, email, external_id, country, kind, payout_policy, metadata) values ($1,$2,$3,$4,$5,$6,$7,$8,$9) returning *",
    )
    .bind(app.new_id())
    .bind(actor.account_id)
    .bind(name)
    .bind(str_field(body, "email"))
    .bind(str_field(body, "external_id"))
    .bind(str_field(body, "country"))
    .bind(kind)
    .bind(body.get("payout_policy").cloned().unwrap_or_else(|| json!({})))
    .bind(body.get("metadata").cloned().unwrap_or_else(|| json!({})))
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => EverPayError::conflict("external_id_taken", "a payee with this external_id exists"),
        other => db_err(other),
    })?;
    let out = render_payee(&p, actor.livemode);
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::PayeeCreated,
        Related {
            kind: IdKind::Payee,
            id: p.id,
        },
        &out,
        &[],
        None,
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(out)
}

/// `GET /v1/payees/{id}`.
pub async fn get_payee(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "payees")?;
    let pid = parse_id(IdKind::Payee, pid)?;
    actor.require_party("payee", pid)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    Ok(render_payee(
        &load_payee(&mut conn, actor.account_id, pid).await?,
        actor.livemode,
    ))
}

/// `GET /v1/payees`.
pub async fn list_payees(
    app: &App,
    actor: &Actor,
    external_id: Option<&str>,
    limit: i64,
    cursor: Option<&str>,
) -> Result<Value> {
    actor.require(Need::Read, "payees")?;
    actor.deny_portal()?;
    let limit = limit.clamp(1, 100);
    let before = cursor.map(|c| parse_id(IdKind::Payee, c)).transpose()?;
    let rows = sqlx::query_as::<_, PayeeRow>("select * from ever_pay_payee where account_id = $1 and ($2::text is null or external_id = $2) and ($3::uuid is null or id < $3) order by id desc limit $4")
        .bind(actor.account_id)
        .bind(external_id)
        .bind(before)
        .bind(limit + 1)
        .fetch_all(&app.pool)
        .await
        .map_err(db_err)?;
    let n = usize::try_from(limit).unwrap_or(100);
    let has_more = rows.len() > n;
    let next = if has_more {
        rows.get(n - 1).map(|p| id(IdKind::Payee, p.id))
    } else {
        None
    };
    Ok(list(
        rows.iter()
            .take(n)
            .map(|p| render_payee(p, actor.livemode))
            .collect(),
        has_more,
        next,
    ))
}

/// `PATCH /v1/payees/{id}`.
pub async fn update_payee(app: &App, actor: &Actor, pid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Write, "payees")?;
    let pid = parse_id(IdKind::Payee, pid)?;
    sqlx::query("update ever_pay_payee set name = coalesce($3, name), email = coalesce($4, email), payout_policy = coalesce($5, payout_policy), metadata = coalesce($6, metadata) where id = $1 and account_id = $2")
        .bind(pid)
        .bind(actor.account_id)
        .bind(str_field(body, "name"))
        .bind(str_field(body, "email"))
        .bind(body.get("payout_policy"))
        .bind(body.get("metadata"))
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    get_payee(app, actor, &id(IdKind::Payee, pid)).await
}

/// `GET /v1/payees/{id}/standing`.
pub async fn payee_standing(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    let p = get_payee(app, actor, pid).await?;
    Ok(
        json!({ "object": "standing", "payee": p["id"], "standing": p["standing"], "connect": p["connect"] }),
    )
}

// ── Hosted sessions ────────────────────────────────────────────────────────────────────────────

/// A hosted session row.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct SessionRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub kind: String,
    pub party_id: Uuid,
    pub rail: String,
    pub method_kind: Option<String>,
    pub status: String,
    pub state_nonce: String,
    pub setup: Option<Value>,
    pub mandate_text: Option<String>,
    pub return_url: Option<String>,
    pub result_id: Option<Uuid>,
    pub expires_at: time::OffsetDateTime,
    pub completed_at: Option<time::OffsetDateTime>,
    pub created_at: time::OffsetDateTime,
}

fn render_session(s: &SessionRow, url: &str, livemode: bool) -> Value {
    json!({
        "id": id(IdKind::Session, s.id),
        "object": if s.kind == "connect" { "connect_session" } else { "setup_session" },
        "livemode": livemode,
        "kind": s.kind,
        "rail": s.rail,
        "url": url,
        "status": s.status,
        "return_url": s.return_url,
        "expires_at": ts(s.expires_at),
    })
}

/// The merchant-initiated card terms recorded verbatim with the method (spec 005 US2).
#[must_use]
pub fn card_terms(payer: &str, block_hours: &str) -> String {
    format!(
        "I, {payer}, authorize Ever Pay, on behalf of the people I pay through it, to charge this card for a series of payments for time worked at the agreed rate multiplied by the seconds worked. Time is billed in blocks of up to {block_hours}: the first block is authorized on my card before it runs and only the time actually worked is captured at the end of each block; the rest of each authorization is released. Charges are made on the payee's own account and appear under the payee's name. I can stop future charges at any time by pausing or closing the flow; time already worked remains payable. A change of card brand needs a new agreement."
    )
}

/// The ACH debit mandate.
#[must_use]
pub fn ach_terms(payer: &str) -> String {
    format!(
        "I, {payer}, authorize Ever Pay and the payees I pay through it to debit this bank account for time worked at the agreed rates, once per billing window (daily by default). This authorization extends to the connected accounts of the payees I pay on Ever Pay. Each debit is the rate multiplied by the seconds worked in the window, so amounts vary; you will see each window's amount before it is debited as the next charge. You will get at least 7 calendar days' notice before the timing of debits changes. I can revoke this authorization by pausing or closing my flows or by removing this bank account. A US bank debit can be returned for up to 60 days."
    )
}

/// `POST /v1/payees/{id}/connect/sessions {return_url?}`.
pub async fn connect_session(app: &App, actor: &Actor, pid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Write, "payees")?;
    let pid = parse_id(IdKind::Payee, pid)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = load_payee(&mut conn, actor.account_id, pid).await?;
    let rail_id = app.rail_for_mode(actor.livemode);
    let rail = app.rail(&rail_id)?;
    let sid = app.new_id();
    let nonce = ever_pay_auth::new_session_token();
    let return_url = str_field(body, "return_url").map(str::to_string);
    let state = if rail_id == "fake" {
        id(IdKind::Session, sid)
    } else {
        nonce.clone()
    };
    let start = rail
        .connect_start(
            &state,
            return_url.as_deref().unwrap_or(&app.cfg.public_url),
            p.email.as_deref(),
        )
        .await
        .map_err(rail_err)?;
    let s = sqlx::query_as::<_, SessionRow>(
        "insert into ever_pay_hosted_session (id, account_id, kind, party_id, rail, state_nonce, return_url, expires_at) values ($1,$2,'connect',$3,$4,$5,$6, now() + ($7::bigint * interval '1 second')) returning *",
    )
    .bind(sid)
    .bind(actor.account_id)
    .bind(pid)
    .bind(&rail_id)
    .bind(&state)
    .bind(&return_url)
    .bind(SESSION_TTL_S)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(render_session(&s, &start.url, actor.livemode))
}

/// `POST /v1/payers/{id}/payment_methods/setup_session {kind?, return_url?}`.
pub async fn setup_session(app: &App, actor: &Actor, pid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Write, "payers")?;
    let pid = parse_id(IdKind::Payer, pid)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let payer = load_payer(&mut conn, actor.account_id, pid).await?;
    let kind = MethodKind::parse(str_field(body, "kind").unwrap_or("card"))
        .ok_or_else(|| EverPayError::invalid("kind", "card | us_bank_account"))?;
    let rail_id = app.rail_for_mode(actor.livemode);
    let rail = app.rail(&rail_id)?;
    let terms = if kind == MethodKind::Card {
        card_terms(
            &payer.name,
            "one hour (longer for low rates, never more than 4 days)",
        )
    } else {
        ach_terms(&payer.name)
    };
    let sid = app.new_id();
    let setup = rail
        .setup_start(
            payer.platform_customer_ref.as_deref(),
            kind,
            payer.email.as_deref(),
            &terms,
            &format!("setup:{sid}"),
        )
        .await
        .map_err(rail_err)?;
    if payer.platform_customer_ref.is_none() {
        sqlx::query("update ever_pay_payer set platform_customer_ref = $2 where id = $1")
            .bind(pid)
            .bind(&setup.platform_customer_ref)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
    }
    let s = sqlx::query_as::<_, SessionRow>(
        "insert into ever_pay_hosted_session (id, account_id, kind, party_id, rail, method_kind, state_nonce, setup, mandate_text, return_url, expires_at)
         values ($1,$2,'save_method',$3,$4,$5,$6,$7,$8,$9, now() + ($10::bigint * interval '1 second')) returning *",
    )
    .bind(sid)
    .bind(actor.account_id)
    .bind(pid)
    .bind(&rail_id)
    .bind(kind.as_str())
    .bind(ever_pay_auth::new_session_token())
    .bind(serde_json::to_value(&setup).map_err(EverPayError::internal)?)
    .bind(&terms)
    .bind(str_field(body, "return_url"))
    .bind(SESSION_TTL_S)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let url = format!(
        "{}/p/save-method/{}",
        app.cfg.public_url.trim_end_matches('/'),
        id(IdKind::Session, sid)
    );
    Ok(render_session(&s, &url, actor.livemode))
}

async fn load_session(app: &App, sid: &str) -> Result<SessionRow> {
    let id = parse_id(IdKind::Session, sid)?;
    sqlx::query_as::<_, SessionRow>("select * from ever_pay_hosted_session where id = $1")
        .bind(id)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("session"))
}

/// `GET /v1/sessions/{id}` — public (the id is the bearer of the hosted page).
pub async fn get_session(app: &App, sid: &str) -> Result<Value> {
    let s = load_session(app, sid).await?;
    let livemode: bool =
        sqlx::query_scalar("select mode = 'live' from ever_pay_account where id = $1")
            .bind(s.account_id)
            .fetch_one(&app.pool)
            .await
            .map_err(db_err)?;
    let expired = s.status == "open" && s.expires_at < time::OffsetDateTime::now_utc();
    let party_name: Option<String> = if s.kind == "connect" {
        sqlx::query_scalar("select name from ever_pay_payee where id = $1")
            .bind(s.party_id)
            .fetch_optional(&app.pool)
            .await
            .map_err(db_err)?
    } else {
        sqlx::query_scalar("select name from ever_pay_payer where id = $1")
            .bind(s.party_id)
            .fetch_optional(&app.pool)
            .await
            .map_err(db_err)?
    };
    let stripe = s.setup.as_ref().filter(|_| s.rail == "stripe").map(|st| json!({ "publishable_key": st.get("publishable_key"), "client_secret": st.get("client_secret") }));
    Ok(json!({
        "id": id(IdKind::Session, s.id),
        "object": "hosted_session",
        "livemode": livemode,
        "kind": s.kind,
        "method_kind": s.method_kind,
        "rail": s.rail,
        "status": if expired { "expired" } else { s.status.as_str() },
        "party": { "name": party_name },
        "return_url": s.return_url,
        "mandate_text": s.mandate_text,
        "stripe": stripe,
        "expires_at": ts(s.expires_at),
    }))
}

/// `POST /v1/sessions/{id}/complete` — finish a hosted session (fake rail: the test instrument;
/// Stripe: the SetupIntent the page confirmed).
pub async fn complete_session(app: &App, sid: &str, body: &Value) -> Result<Value> {
    let s = load_session(app, sid).await?;
    if s.status != "open" || s.expires_at < time::OffsetDateTime::now_utc() {
        return Err(EverPayError::conflict(
            "session_not_open",
            "this session is complete or expired",
        ));
    }
    let livemode: bool =
        sqlx::query_scalar("select mode = 'live' from ever_pay_account where id = $1")
            .bind(s.account_id)
            .fetch_one(&app.pool)
            .await
            .map_err(db_err)?;
    let actor = Actor::system(s.account_id, livemode);
    match s.kind.as_str() {
        "connect" => {
            let code = str_field(body, "code")
                .map_or_else(|| format!("fake_code_{}", s.party_id), str::to_string);
            finish_connect(app, &actor, &s, &code).await?;
        }
        _ => finish_setup(app, &actor, &s, body).await?,
    }
    get_session(app, sid).await
}

/// `GET /v1/connect/callback?code=&state=` — Stripe's OAuth return. Stores the account id and the
/// dashboard link only. Returns the URL to redirect the payee to.
pub async fn connect_callback(app: &App, code: &str, state: &str) -> Result<String> {
    let s = sqlx::query_as::<_, SessionRow>(
        "select * from ever_pay_hosted_session where state_nonce = $1 and kind = 'connect' and status = 'open' and expires_at > now()",
    )
    .bind(state)
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?
    // a used or expired link can never re-point the payee to another provider account
    .ok_or(EverPayError::NotFound("connect session"))?;
    let livemode: bool =
        sqlx::query_scalar("select mode = 'live' from ever_pay_account where id = $1")
            .bind(s.account_id)
            .fetch_one(&app.pool)
            .await
            .map_err(db_err)?;
    finish_connect(app, &Actor::system(s.account_id, livemode), &s, code).await?;
    Ok(s.return_url.clone().unwrap_or_else(|| {
        format!(
            "{}/payees/{}?connected=1",
            app.cfg.public_url.trim_end_matches('/'),
            id(IdKind::Payee, s.party_id)
        )
    }))
}

async fn finish_connect(app: &App, actor: &Actor, s: &SessionRow, code: &str) -> Result<()> {
    let rail = app.rail(&s.rail)?;
    let acct = rail.connect_finish(code).await.map_err(rail_err)?;
    if acct.controlled_elsewhere {
        return Err(EverPayError::conflict(
            "account_controlled_elsewhere",
            "this provider account is controlled by another platform",
        ));
    }
    let status = if acct.charges_enabled {
        "connected"
    } else {
        "needs_attention"
    };
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let taken: Option<Uuid> = sqlx::query_scalar("select id from ever_pay_payee where connect_provider = $1 and provider_account_ref = $2 and connect_status <> 'disconnected' and id <> $3")
        .bind(provider_of(&s.rail))
        .bind(&acct.account_ref)
        .bind(s.party_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
    if taken.is_some() {
        return Err(EverPayError::conflict(
            "account_already_connected",
            "this provider account is already connected to another payee",
        ));
    }
    sqlx::query(
        "update ever_pay_payee set connect_provider = $2, provider_account_ref = $3, connect_status = $4, dashboard_url = $5, requirements_url = $6, connected_at = now(), disconnected_at = null where id = $1",
    )
    .bind(s.party_id)
    .bind(provider_of(&s.rail))
    .bind(&acct.account_ref)
    .bind(status)
    .bind(&acct.dashboard_url)
    .bind(&acct.requirements_url)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    sqlx::query("update ever_pay_hosted_session set status = 'complete', completed_at = now(), result_id = $2 where id = $1").bind(s.id).bind(s.party_id).execute(&mut *tx).await.map_err(db_err)?;
    let p = load_payee(&mut tx, s.account_id, s.party_id).await?;
    let out = render_payee(&p, actor.livemode);
    let ev = if acct.charges_enabled {
        EventType::PayeeConnected
    } else {
        EventType::PayeeRestricted
    };
    emit(
        &mut tx,
        app,
        s.account_id,
        actor.livemode,
        ev,
        Related {
            kind: IdKind::Payee,
            id: p.id,
        },
        &out,
        &[],
        None,
    )
    .await?;
    audit(
        &mut tx,
        app,
        actor,
        "payee.connect",
        Some(("payee", p.id)),
        "allowed",
        json!({ "rail": s.rail }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// The connect provider recorded for a rail id.
#[must_use]
pub fn provider_of(rail: &str) -> &'static str {
    match rail {
        "stripe" => "stripe",
        "polar" => "polar",
        _ => "fake",
    }
}

async fn finish_setup(app: &App, actor: &Actor, s: &SessionRow, body: &Value) -> Result<()> {
    let rail = app.rail(&s.rail)?;
    let setup: ever_pay_rail_api::SetupStart =
        serde_json::from_value(s.setup.clone().unwrap_or_default())
            .map_err(EverPayError::internal)?;
    let saved = rail.setup_finish(&setup, body).await.map_err(rail_err)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    if saved.kind == MethodKind::Card {
        let n: i64 = sqlx::query_scalar("select count(*) from ever_pay_payment_method where payer_id = $1 and kind = 'card' and created_at > now() - interval '1 day'").bind(s.party_id).fetch_one(&mut *tx).await.map_err(db_err)?;
        gate(
            app,
            &RiskContext {
                action: "save_method".into(),
                cards_saved_today: u32::try_from(n + 1).unwrap_or(u32::MAX),
                card_funding: saved.funding.clone(),
                ..RiskContext::default()
            },
        )?;
    }
    let pm = sqlx::query_as::<_, PmRow>(
        "insert into ever_pay_payment_method (id, account_id, payer_id, rail, kind, rail_ref, brand, last4, exp_month, exp_year, funding, issuer_country, mandate_accepted_at, mandate_text)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12, now(), $13) returning *",
    )
    .bind(app.new_id())
    .bind(s.account_id)
    .bind(s.party_id)
    .bind(&s.rail)
    .bind(saved.kind.as_str())
    .bind(&saved.method_ref)
    .bind(&saved.brand)
    .bind(&saved.last4)
    .bind(saved.exp_month.map(i16::from))
    .bind(saved.exp_year.and_then(|y| i16::try_from(y).ok()))
    .bind(&saved.funding)
    .bind(&saved.country)
    .bind(&s.mandate_text)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    sqlx::query("update ever_pay_hosted_session set status = 'complete', completed_at = now(), result_id = $2 where id = $1").bind(s.id).bind(pm.id).execute(&mut *tx).await.map_err(db_err)?;
    let out = render_pm(&pm, actor.livemode, &[]);
    let mut data = out.clone();
    data["payer"] = json!(id(IdKind::Payer, s.party_id));
    emit(
        &mut tx,
        app,
        s.account_id,
        actor.livemode,
        EventType::PayerPaymentMethodSaved,
        Related {
            kind: IdKind::Payer,
            id: s.party_id,
        },
        &data,
        &[],
        None,
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// `POST /v1/payees/{id}/connect/disconnect` — revoke access; flows to the payee pause with
/// `payee_unavailable`.
pub async fn disconnect(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Write, "payees")?;
    let pid = parse_id(IdKind::Payee, pid)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = load_payee(&mut conn, actor.account_id, pid).await?;
    if let (Some(acct), Some(prov)) = (&p.provider_account_ref, &p.connect_provider) {
        let rail_id = if prov == "fake" {
            "fake".to_string()
        } else {
            prov.clone()
        };
        if let Ok(rail) = app.rail(&rail_id)
            && let Err(e) = rail.disconnect(acct).await
        {
            tracing::warn!(error = %e, "provider disconnect failed; marking disconnected anyway");
        }
    }
    drop(conn);
    mark_disconnected(app, actor.account_id, actor.livemode, pid).await?;
    get_payee(app, actor, &id(IdKind::Payee, pid)).await
}

/// Mark a payee disconnected and pause its flows (also used by the deauthorization event).
pub async fn mark_disconnected(
    app: &App,
    account: Uuid,
    livemode: bool,
    payee: Uuid,
) -> Result<()> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    sqlx::query("update ever_pay_payee set connect_status = 'disconnected', disconnected_at = now() where id = $1").bind(payee).execute(&mut *tx).await.map_err(db_err)?;
    let p = load_payee(&mut tx, account, payee).await?;
    emit(
        &mut tx,
        app,
        account,
        livemode,
        EventType::PayeeDisconnected,
        Related {
            kind: IdKind::Payee,
            id: payee,
        },
        &render_payee(&p, livemode),
        &[],
        None,
    )
    .await?;
    let flows: Vec<Uuid> = sqlx::query_scalar(
        "select id from ever_pay_flow where payee_id = $1 and status in ('active','scheduled')",
    )
    .bind(payee)
    .fetch_all(&mut *tx)
    .await
    .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    for f in flows {
        if let Err(e) = crate::flows::system_pause(app, f, "payee_unavailable").await {
            tracing::warn!(flow = %f, error = %e, "pause after disconnect failed");
        }
    }
    Ok(())
}

// ── Balances and state documents ───────────────────────────────────────────────────────────────

/// `GET /v1/payees/{id}/balance` (direct pipes): `earned` (live accrual, net of fees, rounded
/// down), `charged`, and the payee's own provider balance mirrored with `as_of`.
pub async fn payee_balance(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "payees")?;
    let pid = parse_id(IdKind::Payee, pid)?;
    actor.require_party("payee", pid)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = load_payee(&mut conn, actor.account_id, pid).await?;
    let cur = Currency::Usd;
    let flows = sqlx::query_as::<_, ever_pay_engine::pg::FlowRow>(
        "select * from ever_pay_flow where payee_id = $1 and status <> 'closed'",
    )
    .bind(pid)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut earned_nano: i128 = 0;
    let mut syncs = vec![];
    let mut rate_total: Option<ever_pay_core::Rate> = None;
    for f in &flows {
        let now = app.now_for(f.test_clock_id).await?;
        let s = ever_pay_engine::pg::sync_state(&mut conn, f).await?;
        earned_nano += ever_pay_engine::math::earned_at(&s, now.ns())?;
        if s.accruing {
            rate_total = Some(match rate_total {
                Some(r) => r.checked_add(&s.rate)?,
                None => s.rate,
            });
        }
        syncs.push(crate::render::sync(
            f.id,
            &s,
            cur,
            now,
            f.paused_reason.as_deref(),
            f.is_closed(),
        ));
    }
    let closed: i64 = sqlx::query_scalar("select coalesce(sum(settled_minor),0)::bigint from ever_pay_flow where payee_id = $1 and status = 'closed'").bind(pid).fetch_one(&mut *conn).await.map_err(db_err)?;
    let earned_gross = i64::try_from(earned_nano / NANO_PER_MINOR).unwrap_or(i64::MAX) + closed;
    let charged: i64 = sqlx::query_scalar("select coalesce(sum(amount_minor),0)::bigint from ever_pay_charge where payee_id = $1 and status = 'succeeded' and kind in ('capture','charge')").bind(pid).fetch_one(&mut *conn).await.map_err(db_err)?;
    let refunded: i64 = sqlx::query_scalar("select coalesce(sum(amount_minor),0)::bigint from ever_pay_charge where payee_id = $1 and status = 'succeeded' and kind = 'refund'").bind(pid).fetch_one(&mut *conn).await.map_err(db_err)?;
    let mirror = ever_pay_ledger::balance(
        &mut conn,
        &format!(
            "mirror:{}:{}",
            p.connect_provider.as_deref().unwrap_or("fake"),
            pid
        ),
        false,
    )
    .await?;
    let provider_balance = match (p.provider_balance_available_minor, p.provider_balance_as_of) {
        (Some(a), Some(at)) => {
            json!({ "available": money(a, cur), "pending": money(p.provider_balance_pending_minor.unwrap_or(0), cur), "as_of": ts(at), "source": "provider" })
        }
        _ if p.connect_status == "connected" => {
            json!({ "available": money(0, cur), "pending": money(mirror, cur), "as_of": Instant(app.now().ns()).to_rfc3339(), "source": "ledger_mirror" })
        }
        _ => Value::Null,
    };
    Ok(json!({
        "object": "payee_balance",
        "payee": id(IdKind::Payee, pid),
        "earned": money(earned_gross, cur),
        "charged": money(charged - refunded, cur),
        "provider_balance": provider_balance,
        "earning_rate": rate_total.map(|r| json!({ "per_hour": r.display_per(3_600_000_000_000, 2).unwrap_or_default(), "per_second": r.display_per(1_000_000_000, 6).unwrap_or_default(), "currency": "USD", "rate_exact": r.exact_json() })),
        "live": syncs,
        "labels": { "earned": "earned", "charged": "billed to payers so far", "provider_balance": "in your Stripe balance" },
    }))
}

/// `GET /v1/payees/{id}/charges` and `GET /v1/payers/{id}/charges`.
pub async fn party_charges(
    app: &App,
    actor: &Actor,
    kind: &str,
    pid: &str,
    limit: i64,
) -> Result<Value> {
    actor.require(
        Need::Read,
        if kind == "payee" { "payees" } else { "payers" },
    )?;
    let id_kind = if kind == "payee" {
        IdKind::Payee
    } else {
        IdKind::Payer
    };
    let pid = parse_id(id_kind, pid)?;
    actor.require_party(kind, pid)?;
    let col = if kind == "payee" {
        "payee_id"
    } else {
        "payer_id"
    };
    let rows = sqlx::query_as::<_, ChargeRow>(sqlx::AssertSqlSafe(format!("select * from ever_pay_charge where {col} = $1 and account_id = $2 order by created_at desc limit $3")))
        .bind(pid)
        .bind(actor.account_id)
        .bind(limit.clamp(1, 100))
        .fetch_all(&app.pool)
        .await
        .map_err(db_err)?;
    Ok(list(
        rows.iter().map(|c| charge(c, actor.livemode)).collect(),
        false,
        None,
    ))
}

/// `GET /v1/payees/{id}/payouts` — the payee's own payouts, mirrored read-only.
pub async fn payee_payouts(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "payees")?;
    let pid = parse_id(IdKind::Payee, pid)?;
    actor.require_party("payee", pid)?;
    let rows = sqlx::query("select id, amount_minor, currency, status, rail_ref, arrives_by, paid_at, created_at from ever_pay_payout where payee_id = $1 and account_id = $2 order by created_at desc limit 100")
        .bind(pid)
        .bind(actor.account_id)
        .fetch_all(&app.pool)
        .await
        .map_err(db_err)?;
    let mut data = vec![];
    for r in rows {
        let cur: Currency = r
            .try_get::<String, _>("currency")
            .map_err(db_err)?
            .parse()
            .unwrap_or(Currency::Usd);
        data.push(json!({
            "id": id(IdKind::Payout, r.try_get("id").map_err(db_err)?),
            "object": "payout",
            "mirrored": true,
            "amount": money(r.try_get("amount_minor").map_err(db_err)?, cur),
            "status": r.try_get::<String, _>("status").map_err(db_err)?,
            "provider_ref": r.try_get::<Option<String>, _>("rail_ref").map_err(db_err)?,
            "arrives_by": r.try_get::<Option<time::OffsetDateTime>, _>("arrives_by").map_err(db_err)?.map(ts),
            "created": ts(r.try_get("created_at").map_err(db_err)?),
        }));
    }
    Ok(list(data, false, None))
}

/// `GET /v1/payees/{id}/state` — one document: standing, balance, flows, recent charges.
pub async fn payee_state(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    let payee = get_payee(app, actor, pid).await?;
    let balance = payee_balance(app, actor, pid).await?;
    let flows = crate::flows::list_flows(
        app,
        actor,
        &crate::flows::FlowFilter {
            payee: Some(pid.to_string()),
            ..Default::default()
        },
    )
    .await?;
    let charges = party_charges(app, actor, "payee", pid, 20).await?;
    Ok(
        json!({ "object": "payee_state", "payee": payee, "standing": payee["standing"], "balance": balance, "flows": flows["data"], "charges": charges["data"] }),
    )
}

/// `GET /v1/payers/{id}/state`.
pub async fn payer_state(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    let payer = get_payer(app, actor, pid).await?;
    let flows = crate::flows::list_flows(
        app,
        actor,
        &crate::flows::FlowFilter {
            payer: Some(pid.to_string()),
            ..Default::default()
        },
    )
    .await?;
    let charges = party_charges(app, actor, "payer", pid, 20).await?;
    let mandates = crate::mandates::list_mandates(app, actor, Some(pid)).await?;
    let has_method = payer["payment_methods"]
        .as_array()
        .is_some_and(|a| !a.is_empty());
    Ok(
        json!({ "object": "payer_state", "payer": payer, "standing": if has_method { "ok" } else { "needs_payment_method" }, "next_charge": payer["charges"]["next"], "flows": flows["data"], "charges": charges["data"], "mandates": mandates["data"] }),
    )
}

/// `GET /v1/portal/state` — the portal session's own party.
pub async fn portal_state(app: &App, actor: &Actor) -> Result<Value> {
    match &actor.cred {
        crate::actor::Credential::Portal {
            party_kind,
            party_id,
        } if party_kind == "payee" => payee_state(app, actor, &id(IdKind::Payee, *party_id)).await,
        crate::actor::Credential::Portal { party_id, .. } => {
            payer_state(app, actor, &id(IdKind::Payer, *party_id)).await
        }
        _ => Err(EverPayError::Forbidden("not a portal session".into())),
    }
}

/// `POST /v1/payees/{id}/offboard` / `POST /v1/payers/{id}/offboard` — close flows, keep records.
pub async fn offboard(app: &App, actor: &Actor, kind: &str, pid: &str) -> Result<Value> {
    actor.require(
        Need::Money,
        if kind == "payee" { "payees" } else { "payers" },
    )?;
    let id_kind = if kind == "payee" {
        IdKind::Payee
    } else {
        IdKind::Payer
    };
    let pid = parse_id(id_kind, pid)?;
    let col = if kind == "payee" {
        "payee_id"
    } else {
        "payer_id"
    };
    let flows: Vec<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "select id from ever_pay_flow where {col} = $1 and account_id = $2 and status <> 'closed'"
    )))
    .bind(pid)
    .bind(actor.account_id)
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    for f in &flows {
        crate::flows::close(app, actor, &id(IdKind::Flow, *f)).await?;
    }
    let table = if kind == "payee" {
        "ever_pay_payee"
    } else {
        "ever_pay_payer"
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "update {table} set offboarded_at = now() where id = $1"
    )))
    .bind(pid)
    .execute(&app.pool)
    .await
    .map_err(db_err)?;
    if kind == "payee" {
        let _ = disconnect(app, actor, &id(IdKind::Payee, pid)).await;
    }
    Ok(json!({ "object": "offboarding", "party": id(id_kind, pid), "flows_closed": flows.len() }))
}

/// Mark the method's first use done after its first successful authorization (3DS once per card).
pub async fn mark_first_use(conn: &mut PgConnection, pm: Uuid) -> Result<()> {
    sqlx::query("update ever_pay_payment_method set first_use_done = true where id = $1")
        .bind(pm)
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// The payer's active method of a kind (cards first).
pub async fn active_method(
    conn: &mut PgConnection,
    payer: Uuid,
    prefer: Option<Uuid>,
) -> Result<Option<PmRow>> {
    if let Some(p) = prefer
        && let Some(m) = sqlx::query_as::<_, PmRow>("select * from ever_pay_payment_method where id = $1 and payer_id = $2 and status = 'active'").bind(p).bind(payer).fetch_optional(&mut *conn).await.map_err(db_err)? {
            return Ok(Some(m));
        }
    sqlx::query_as::<_, PmRow>("select * from ever_pay_payment_method where payer_id = $1 and status = 'active' order by (kind = 'card') desc, created_at desc limit 1")
        .bind(payer)
        .fetch_optional(conn)
        .await
        .map_err(db_err)
}

/// Money helper for callers.
#[must_use]
pub fn m(minor: i64) -> Money {
    Money::from_minor(minor, Currency::Usd)
}
