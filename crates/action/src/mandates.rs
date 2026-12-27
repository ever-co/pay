// SPDX-License-Identifier: Apache-2.0
//! Mandates — bounded standing permission for platforms and agents (doc 08 §7, spec 004 US6). A
//! key bound to a mandate may open flows only to allowed payees, at or below `max_rate`, within the
//! flow total and `max_per_interval`; above `requires_confirmation_above` the answer is `403
//! confirmation_required` with one approval object and one expiry. Every decision is an audit row.

use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use ever_pay_auth::{hash_token, new_session_token};
use ever_pay_core::{
    Currency, Duration, EventType, EverPayError, IdKind, Money, NANO_PER_MINOR, Rate, RateSpec,
    Result,
};
use ever_pay_db::db_err;
use ever_pay_engine::pg::FlowRow;

use crate::actor::{Actor, Need, audit};
use crate::events::{Related, emit};
use crate::parties::{PayeeRow, PayerRow};
use crate::render::{id, list, money, oid, ts};
use crate::{App, parse_id};

/// Approvals expire after this long.
pub const APPROVAL_TTL_HOURS: i32 = 24;

#[derive(Debug, Clone, FromRow)]
#[allow(dead_code)]
struct MandateRow {
    id: Uuid,
    account_id: Uuid,
    payer_id: Uuid,
    grantee_key_id: Option<Uuid>,
    allowed_payees: Option<Vec<Uuid>>,
    max_rate_num: Option<i64>,
    max_rate_den: Option<i64>,
    currency: String,
    max_per_interval_minor: Option<i64>,
    interval: Option<String>,
    anchor_ns: Option<i64>,
    max_flow_total_minor: Option<i64>,
    confirm_above_minor: Option<i64>,
    expires_at: Option<time::OffsetDateTime>,
    revoked_at: Option<time::OffsetDateTime>,
    created_at: time::OffsetDateTime,
}

fn render(m: &MandateRow, livemode: bool) -> Result<Value> {
    let cur: Currency = m.currency.parse()?;
    let max_rate = match (m.max_rate_num, m.max_rate_den) {
        (Some(n), Some(d)) => {
            let r = Rate::from_parts(i128::from(n), u64::try_from(d).unwrap_or(1), cur)?;
            json!({ "per_hour": r.display_per(3_600_000_000_000, 2)?, "currency": cur.code(), "rate_exact": r.exact_json() })
        }
        _ => Value::Null,
    };
    Ok(json!({
        "id": id(IdKind::Mandate, m.id),
        "object": "mandate",
        "livemode": livemode,
        "payer": id(IdKind::Payer, m.payer_id),
        "grantee": { "key": oid(IdKind::ApiKey, m.grantee_key_id) },
        "allowed_payees": m.allowed_payees.as_ref().map(|v| v.iter().map(|p| id(IdKind::Payee, *p)).collect::<Vec<_>>()),
        "max_rate": max_rate,
        "max_per_interval": m.max_per_interval_minor.map(|a| json!({ "amount": money(a, cur), "interval": m.interval })),
        "max_flow_total": m.max_flow_total_minor.map(|a| money(a, cur)),
        "requires_confirmation_above": m.confirm_above_minor.map(|a| money(a, cur)),
        "expires_at": m.expires_at.map(ts),
        "status": if m.revoked_at.is_some() { "revoked" } else { "active" },
        "created": ts(m.created_at),
    }))
}

fn money_field(body: &Value, k: &str) -> Result<Option<i64>> {
    body.get(k)
        .filter(|v| !v.is_null())
        .map(|v| {
            let a = v
                .get("amount")
                .and_then(|x| x.as_str())
                .or_else(|| v.as_str())
                .ok_or_else(|| EverPayError::invalid(k, "an amount"))?;
            Money::parse(a, Currency::Usd).map(|m| m.minor)
        })
        .transpose()
}

/// `POST /v1/mandates`.
pub async fn create(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Admin, "mandates")?;
    let payer = parse_id(
        IdKind::Payer,
        body.get("payer")
            .and_then(|v| v.as_str())
            .ok_or_else(|| EverPayError::invalid("payer", "required"))?,
    )?;
    let allowed: Option<Vec<Uuid>> = body
        .get("allowed_payees")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|s| parse_id(IdKind::Payee, s))
                .collect::<Result<_>>()
        })
        .transpose()?;
    let max_rate = body
        .get("max_rate")
        .filter(|v| !v.is_null())
        .map(|v| {
            serde_json::from_value::<RateSpec>(v.clone())
                .map_err(|e| EverPayError::invalid("max_rate", e.to_string()))
                .and_then(|s| Rate::parse(&s))
        })
        .transpose()?;
    let (per_minor, interval) = match body.get("max_per_interval").filter(|v| !v.is_null()) {
        Some(v) => {
            let iv = v
                .get("interval")
                .and_then(|x| x.as_str())
                .ok_or_else(|| EverPayError::invalid("max_per_interval.interval", "required"))?;
            if iv.contains('M') && !iv.contains('T') || iv.contains('Y') {
                return Err(EverPayError::invalid(
                    "max_per_interval.interval",
                    "a calendar month or year is not a fixed span; use P30D or P7D",
                ));
            }
            Duration::parse_iso(iv)?;
            (
                Some(
                    Money::parse(
                        v.get("amount").and_then(|x| x.as_str()).ok_or_else(|| {
                            EverPayError::invalid("max_per_interval.amount", "required")
                        })?,
                        Currency::Usd,
                    )?
                    .minor,
                ),
                Some(iv.to_string()),
            )
        }
        None => (None, None),
    };
    let grantee = body
        .get("grantee_key")
        .and_then(|v| v.as_str())
        .map(|k| parse_id(IdKind::ApiKey, k))
        .transpose()?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    crate::parties::load_payer(&mut tx, actor.account_id, payer).await?;
    let m = sqlx::query_as::<_, MandateRow>(
        "insert into ever_pay_mandate (id, account_id, payer_id, grantee_key_id, allowed_payees, max_rate_num, max_rate_den, currency, max_per_interval_minor, interval, anchor_ns,
           max_flow_total_minor, confirm_above_minor, expires_at)
         values ($1,$2,$3,$4,$5,$6,$7,'USD',$8,$9,$10,$11,$12,$13) returning *",
    )
    .bind(app.new_id())
    .bind(actor.account_id)
    .bind(payer)
    .bind(grantee)
    .bind(&allowed)
    .bind(max_rate.map(|r| i64::try_from(r.num()).unwrap_or(i64::MAX)))
    .bind(max_rate.map(|r| i64::try_from(r.den()).unwrap_or(1)))
    .bind(per_minor)
    .bind(&interval)
    .bind(app.now().ns())
    .bind(money_field(body, "max_flow_total")?)
    .bind(money_field(body, "requires_confirmation_above")?)
    .bind(body.get("expires_at").and_then(|v| v.as_str()).map(ever_pay_core::Instant::parse_rfc3339).transpose()?.map(|i| i.to_datetime()).transpose()?)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    let out = render(&m, actor.livemode)?;
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::MandateCreated,
        Related {
            kind: IdKind::Mandate,
            id: m.id,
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
        "mandate.create",
        Some(("mandate", m.id)),
        "allowed",
        body.clone(),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(out)
}

/// `GET /v1/mandates`.
pub async fn list_mandates(app: &App, actor: &Actor, payer: Option<&str>) -> Result<Value> {
    actor.require(Need::Read, "mandates")?;
    let payer = payer.map(|p| parse_id(IdKind::Payer, p)).transpose()?;
    let rows = sqlx::query_as::<_, MandateRow>("select * from ever_pay_mandate where account_id = $1 and ($2::uuid is null or payer_id = $2) order by created_at desc").bind(actor.account_id).bind(payer).fetch_all(&app.pool).await.map_err(db_err)?;
    Ok(list(
        rows.iter()
            .map(|m| render(m, actor.livemode))
            .collect::<Result<_>>()?,
        false,
        None,
    ))
}

async fn load(conn: &mut PgConnection, account: Uuid, mid: Uuid) -> Result<MandateRow> {
    sqlx::query_as::<_, MandateRow>(
        "select * from ever_pay_mandate where id = $1 and account_id = $2",
    )
    .bind(mid)
    .bind(account)
    .fetch_optional(conn)
    .await
    .map_err(db_err)?
    .ok_or(EverPayError::NotFound("mandate"))
}

/// `GET /v1/mandates/{id}`.
pub async fn get(app: &App, actor: &Actor, mid: &str) -> Result<Value> {
    actor.require(Need::Read, "mandates")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    render(
        &load(&mut conn, actor.account_id, parse_id(IdKind::Mandate, mid)?).await?,
        actor.livemode,
    )
}

/// `POST /v1/mandates/{id}/revoke` — effective immediately.
pub async fn revoke(app: &App, actor: &Actor, mid: &str) -> Result<Value> {
    actor.require(Need::Admin, "mandates")?;
    let mid = parse_id(IdKind::Mandate, mid)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    sqlx::query("update ever_pay_mandate set revoked_at = coalesce(revoked_at, now()) where id = $1 and account_id = $2").bind(mid).bind(actor.account_id).execute(&mut *tx).await.map_err(db_err)?;
    let m = load(&mut tx, actor.account_id, mid).await?;
    let out = render(&m, actor.livemode)?;
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::MandateRevoked,
        Related {
            kind: IdKind::Mandate,
            id: mid,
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
        "mandate.revoke",
        Some(("mandate", mid)),
        "allowed",
        json!({}),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    // the kill switch: every running flow opened under the mandate stops now (spec 002 US7)
    let flows: Vec<Uuid> = sqlx::query_scalar(
        "select id from ever_pay_flow where mandate_id = $1 and account_id = $2 and status <> 'closed'",
    )
    .bind(mid)
    .bind(actor.account_id)
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    for f in flows {
        crate::flows::system_pause(app, f, "mandate_revoked").await?;
    }
    Ok(out)
}

/// Enforce the mandate on `open`: the actor's bound mandate (agent keys) or one named in the body.
/// Returns the mandate the flow runs under.
#[allow(clippy::too_many_arguments)]
pub async fn enforce_open(
    conn: &mut PgConnection,
    app: &App,
    actor: &Actor,
    payer: &PayerRow,
    payee: &PayeeRow,
    rate: &Rate,
    cap_minor: Option<i64>,
    block_ns: i64,
    body: &Value,
    approval: Option<&str>,
) -> Result<Option<Uuid>> {
    let named = body
        .get("mandate")
        .and_then(|v| v.as_str())
        .map(|m| parse_id(IdKind::Mandate, m))
        .transpose()?;
    let Some(mid) = actor.mandate().or(named) else {
        return Ok(None);
    };
    let m = load(conn, actor.account_id, mid).await?;
    let refuse = |detail: &str| {
        EverPayError::Forbidden(format!("mandate {}: {detail}", id(IdKind::Mandate, m.id)))
    };
    if m.revoked_at.is_some()
        || m.expires_at
            .is_some_and(|e| e < time::OffsetDateTime::now_utc())
    {
        return Err(refuse("revoked or expired"));
    }
    if m.payer_id != payer.id {
        return Err(refuse("does not cover this payer"));
    }
    if m.allowed_payees
        .as_ref()
        .is_some_and(|a| !a.contains(&payee.id))
    {
        return Err(refuse("does not allow this payee"));
    }
    if let (Some(n), Some(d)) = (m.max_rate_num, m.max_rate_den)
        && rate.num() * i128::from(d) > i128::from(n) * i128::from(rate.den())
    {
        return Err(refuse("the rate is above the mandate's max_rate"));
    }
    if let Some(total) = m.max_flow_total_minor {
        match cap_minor {
            Some(c) if c <= total => {}
            _ => {
                return Err(refuse(
                    "a flow under this mandate needs a cap at or below max_flow_total",
                ));
            }
        }
    }
    let first_block = i64::try_from(rate.accrue(block_ns)? / NANO_PER_MINOR).unwrap_or(i64::MAX);
    if let (Some(limit), Some(iv)) = (m.max_per_interval_minor, m.interval.as_deref()) {
        let span = Duration::parse_iso(iv)?.ns();
        let anchor = m.anchor_ns.unwrap_or(0);
        let now = app.now().ns();
        let window_start = anchor + (now - anchor).div_euclid(span) * span;
        let spent: i64 = sqlx::query_scalar("select coalesce(sum(c.amount_minor),0)::bigint from ever_pay_charge c join ever_pay_flow f on f.id = c.flow_id where f.mandate_id = $1 and c.kind in ('capture','charge') and c.status = 'succeeded' and c.succeeded_at >= $2")
            .bind(m.id)
            .bind(ever_pay_core::Instant(window_start).to_datetime()?)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
        if spent + first_block > limit {
            return Err(refuse(
                "max_per_interval would be exceeded in the current interval",
            ));
        }
    }
    let amount = cap_minor.unwrap_or(first_block);
    if let Some(above) = m.confirm_above_minor
        && amount > above
    {
        if let Some(token) = approval {
            // an approval is spent only on what was approved: no more than its amount, the same payee
            let used = sqlx::query("update ever_pay_approval set used_at = now() where mandate_id = $1 and token_hash = $2 and approved_at is not null and used_at is null and expires_at > now()
                    and amount_minor >= $3 and (request->>'payee') is not distinct from $4")
                    .bind(m.id)
                    .bind(hash_token(token))
                    .bind(amount)
                    .bind(body.get("payee").and_then(Value::as_str))
                    .execute(&mut *conn)
                    .await
                    .map_err(db_err)?
                    .rows_affected();
            if used == 1 {
                audit(
                    conn,
                    app,
                    actor,
                    "mandate.approved_use",
                    Some(("mandate", m.id)),
                    "allowed",
                    json!({ "amount": amount }),
                )
                .await?;
                return Ok(Some(m.id));
            }
            return Err(EverPayError::Forbidden(
                "the approval token is unknown, used or expired".into(),
            ));
        }
        // the open is refused and its transaction rolls back; the approval it hands out is
        // written in a transaction of its own so the approver can find it
        let _ = &conn;
        let aid = app.new_id();
        let mut own = app.pool.begin().await.map_err(db_err)?;
        let conn: &mut sqlx::PgConnection = &mut own;
        sqlx::query("insert into ever_pay_approval (id, account_id, mandate_id, action, request, amount_minor, currency, requested_by, expires_at) values ($1,$2,$3,'flow.open',$4,$5,'USD',$6, now() + make_interval(hours => $7))")
                .bind(aid)
                .bind(actor.account_id)
                .bind(m.id)
                .bind(body)
                .bind(amount)
                .bind(actor.audit_json())
                .bind(APPROVAL_TTL_HOURS)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
        emit(conn, app, actor.account_id, actor.livemode, EventType::ApprovalRequested, Related { kind: IdKind::Approval, id: aid }, &json!({ "id": id(IdKind::Approval, aid), "mandate": id(IdKind::Mandate, m.id), "amount": money(amount, Currency::Usd) }), &[], None).await?;
        audit(
            conn,
            app,
            actor,
            "mandate.confirmation_required",
            Some(("mandate", m.id)),
            "confirm",
            json!({ "amount": amount, "approval": id(IdKind::Approval, aid) }),
        )
        .await?;
        own.commit().await.map_err(db_err)?;
        return Err(EverPayError::ConfirmationRequired {
            detail: format!(
                "this flow is above the mandate's confirmation threshold of {}",
                Money::from_minor(above, Currency::Usd).to_decimal_string()
            ),
            extra: json!({ "approval": id(IdKind::Approval, aid), "confirmation_url": format!("{}/approvals/{}", app.cfg.public_url.trim_end_matches('/'), id(IdKind::Approval, aid)) }),
        });
    }
    audit(
        conn,
        app,
        actor,
        "mandate.check",
        Some(("mandate", m.id)),
        "allowed",
        json!({ "amount": amount }),
    )
    .await?;
    Ok(Some(m.id))
}

/// A raise under a mandate needs headroom against its `max_rate`.
pub async fn enforce_rate(
    conn: &mut PgConnection,
    actor: &Actor,
    f: &FlowRow,
    new: &Rate,
    now_ns: i64,
) -> Result<()> {
    let Some(mid) = f.mandate_id.or(actor.mandate()) else {
        return Ok(());
    };
    let m = load(conn, actor.account_id, mid).await?;
    // a revoked or expired mandate allows no raise (expiry on the flow's own clock)
    let expired = m
        .expires_at
        .is_some_and(|e| ever_pay_core::Instant::from_datetime(e).is_ok_and(|i| i.ns() <= now_ns));
    if m.revoked_at.is_some() || expired {
        return Err(EverPayError::Forbidden(
            "the mandate is revoked or expired; a higher rate needs the payer".into(),
        ));
    }
    if let (Some(n), Some(d)) = (m.max_rate_num, m.max_rate_den)
        && new.num() * i128::from(d) > i128::from(n) * i128::from(new.den())
    {
        return Err(EverPayError::Forbidden(
            "the new rate is above the mandate's max_rate".into(),
        ));
    }
    Ok(())
}

/// `GET /v1/approvals/{id}`.
pub async fn get_approval(app: &App, actor: &Actor, aid: &str) -> Result<Value> {
    actor.require(Need::Read, "mandates")?;
    let aid = parse_id(IdKind::Approval, aid)?;
    let r = sqlx::query_as::<_, (Uuid, Uuid, String, Option<i64>, Option<time::OffsetDateTime>, time::OffsetDateTime, Option<time::OffsetDateTime>, Value)>(
        "select id, mandate_id, action, amount_minor, approved_at, expires_at, used_at, request from ever_pay_approval where id = $1 and account_id = $2",
    )
    .bind(aid)
    .bind(actor.account_id)
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?
    .ok_or(EverPayError::NotFound("approval"))?;
    Ok(json!({
        "id": id(IdKind::Approval, r.0), "object": "approval", "mandate": id(IdKind::Mandate, r.1), "action": r.2,
        "amount": r.3.map(|a| money(a, Currency::Usd)), "approved_at": r.4.map(ts), "expires_at": ts(r.5), "used_at": r.6.map(ts), "request": r.7,
        "status": if r.6.is_some() { "used" } else if r.4.is_some() { "approved" } else if r.5 < time::OffsetDateTime::now_utc() { "expired" } else { "pending" },
    }))
}

/// `POST /v1/approvals/{id}/approve` — a human (dashboard session) approves; the token for the
/// retry (`Ever-Pay-Approval` header) is returned once.
pub async fn approve(app: &App, actor: &Actor, aid: &str) -> Result<Value> {
    if !actor.is_user() {
        return Err(EverPayError::Forbidden(
            "an approval needs a person signed in to the dashboard".into(),
        ));
    }
    let aid = parse_id(IdKind::Approval, aid)?;
    let token = new_session_token();
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let r = sqlx::query("update ever_pay_approval set approved_at = now(), approved_by = $3, token_hash = $4 where id = $1 and account_id = $2 and approved_at is null and expires_at > now()")
        .bind(aid)
        .bind(actor.account_id)
        .bind(actor.audit_json())
        .bind(hash_token(&token))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    if r.rows_affected() != 1 {
        return Err(EverPayError::conflict(
            "approval_not_pending",
            "this approval is approved, used or expired",
        ));
    }
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::ApprovalApproved,
        Related {
            kind: IdKind::Approval,
            id: aid,
        },
        &json!({ "id": id(IdKind::Approval, aid) }),
        &[],
        None,
    )
    .await?;
    audit(
        &mut tx,
        app,
        actor,
        "approval.approve",
        Some(("approval", aid)),
        "allowed",
        json!({}),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    let mut out = get_approval(app, actor, &id(IdKind::Approval, aid)).await?;
    out["approval_token"] = json!(token);
    Ok(out)
}
