// SPDX-License-Identifier: Apache-2.0
//! Test clocks and simulations (spec 004 US4–US5): a month in ten seconds. A clock-bound payer's
//! flows read `now` from the clock; their jobs sit on the clock's own queue and run, in instant
//! order, when the clock advances — never on the real-time queue. Simulations fabricate the outside
//! world through the same path a real rail notification takes.

use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use ever_pay_core::{EventType, EverPayError, IdKind, Instant, Result};
use ever_pay_db::db_err;
use ever_pay_rail_api::{Notification, RailEvent};

use crate::actor::{Actor, Need};
use crate::events::{Related, emit};
use crate::render::{ChargeRow, id, ts};
use crate::{App, parse_id};

/// The longest single advance.
pub const MAX_ADVANCE_NS: i64 = 90 * 86_400_000_000_000;

fn test_only(actor: &Actor) -> Result<()> {
    if actor.livemode {
        return Err(EverPayError::Forbidden(
            "test clocks and simulations exist in test mode only".into(),
        ));
    }
    Ok(())
}

async fn render(app: &App, cid: Uuid) -> Result<Value> {
    let r = sqlx::query(
        "select id, name, frozen_ns, status, created_at from ever_pay_test_clock where id = $1",
    )
    .bind(cid)
    .fetch_one(&app.pool)
    .await
    .map_err(db_err)?;
    let pending: i64 =
        sqlx::query_scalar("select count(*) from ever_pay_job where test_clock_id = $1")
            .bind(cid)
            .fetch_one(&app.pool)
            .await
            .map_err(db_err)?;
    Ok(json!({
        "id": id(IdKind::TestClock, r.try_get("id").map_err(db_err)?),
        "object": "test_clock",
        "livemode": false,
        "name": r.try_get::<Option<String>, _>("name").map_err(db_err)?,
        "frozen_time": Instant(r.try_get("frozen_ns").map_err(db_err)?).to_rfc3339(),
        "status": r.try_get::<String, _>("status").map_err(db_err)?,
        "pending_jobs": pending,
        "created": ts(r.try_get("created_at").map_err(db_err)?),
    }))
}

/// `POST /v1/test_clocks {frozen_time, name?}`.
pub async fn create(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Write, "test_clocks")?;
    test_only(actor)?;
    let t = body
        .get("frozen_time")
        .and_then(|v| v.as_str())
        .map(Instant::parse_rfc3339)
        .transpose()?
        .unwrap_or_else(|| app.now());
    let cid = app.new_id();
    sqlx::query(
        "insert into ever_pay_test_clock (id, account_id, name, frozen_ns) values ($1,$2,$3,$4)",
    )
    .bind(cid)
    .bind(actor.account_id)
    .bind(body.get("name").and_then(|v| v.as_str()))
    .bind(t.ns())
    .execute(&app.pool)
    .await
    .map_err(db_err)?;
    render(app, cid).await
}

async fn load(app: &App, actor: &Actor, c: &str) -> Result<Uuid> {
    let cid = parse_id(IdKind::TestClock, c)?;
    let ok: bool = sqlx::query_scalar("select exists(select 1 from ever_pay_test_clock where id = $1 and account_id = $2 and status <> 'deleted')").bind(cid).bind(actor.account_id).fetch_one(&app.pool).await.map_err(db_err)?;
    if ok {
        Ok(cid)
    } else {
        Err(EverPayError::NotFound("test_clock"))
    }
}

/// `GET /v1/test_clocks/{id}`.
pub async fn get(app: &App, actor: &Actor, c: &str) -> Result<Value> {
    actor.require(Need::Read, "test_clocks")?;
    let cid = load(app, actor, c).await?;
    render(app, cid).await
}

/// `POST /v1/test_clocks/{id}/advance {to}` — forward only, at most 90 days, ≤ 50 flows per clock.
/// Runs every clock-bound job due before `to` in instant order, with the clock set to each job's
/// instant, then rests the clock at `to`.
pub async fn advance(app: &App, actor: &Actor, c: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Write, "test_clocks")?;
    test_only(actor)?;
    let cid = load(app, actor, c).await?;
    let to = Instant::parse_rfc3339(
        body.get("to")
            .and_then(|v| v.as_str())
            .ok_or_else(|| EverPayError::invalid("to", "required"))?,
    )?
    .ns();
    let now: i64 = sqlx::query_scalar("select frozen_ns from ever_pay_test_clock where id = $1")
        .bind(cid)
        .fetch_one(&app.pool)
        .await
        .map_err(db_err)?;
    if to < now {
        return Err(EverPayError::invalid(
            "to",
            "a test clock only moves forward",
        ));
    }
    if to - now > MAX_ADVANCE_NS {
        return Err(EverPayError::invalid(
            "to",
            "advance at most 90 days at a time",
        ));
    }
    let flows: i64 =
        sqlx::query_scalar("select count(*) from ever_pay_flow where test_clock_id = $1")
            .bind(cid)
            .fetch_one(&app.pool)
            .await
            .map_err(db_err)?;
    if flows > 50 {
        return Err(EverPayError::invalid(
            "test_clock",
            "at most 50 flows per test clock",
        ));
    }
    sqlx::query("update ever_pay_test_clock set status = 'advancing' where id = $1")
        .bind(cid)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    let mut ran = 0_u32;
    loop {
        let Some(job) = ever_pay_db::claim_next_clock_job(&app.pool, cid, to).await? else {
            break;
        };
        sqlx::query(
            "update ever_pay_test_clock set frozen_ns = greatest(frozen_ns, $2) where id = $1",
        )
        .bind(cid)
        .bind(job.run_at_ns)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
        if let Err(e) = crate::jobs::run(app, &job).await {
            tracing::warn!(job = %job.kind, error = %e, "clock job failed");
            ever_pay_db::complete(&app.pool, &job).await?;
        } else {
            ever_pay_db::complete(&app.pool, &job).await?;
        }
        ran += 1;
        if ran > 100_000 {
            return Err(EverPayError::Internal(
                "test clock advance did not converge".into(),
            ));
        }
    }
    sqlx::query("update ever_pay_test_clock set frozen_ns = $2, status = 'ready' where id = $1")
        .bind(cid)
        .bind(to)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    emit(&mut tx, app, actor.account_id, false, EventType::TestClockAdvanced, Related { kind: IdKind::TestClock, id: cid }, &json!({ "id": id(IdKind::TestClock, cid), "frozen_time": Instant(to).to_rfc3339(), "jobs_run": ran }), &[], None).await?;
    tx.commit().await.map_err(db_err)?;
    let mut out = render(app, cid).await?;
    out["jobs_run"] = json!(ran);
    Ok(out)
}

/// `DELETE /v1/test_clocks/{id}`.
pub async fn delete(app: &App, actor: &Actor, c: &str) -> Result<Value> {
    actor.require(Need::Write, "test_clocks")?;
    let cid = load(app, actor, c).await?;
    sqlx::query("update ever_pay_test_clock set status = 'deleted' where id = $1")
        .bind(cid)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    Ok(json!({ "id": id(IdKind::TestClock, cid), "object": "test_clock", "deleted": true }))
}

/// `POST /v1/simulations/charges/{id}/{succeed|fail|dispute}`.
pub async fn simulate_charge(app: &App, actor: &Actor, cid: &str, what: &str) -> Result<Value> {
    actor.require(Need::Write, "simulations")?;
    test_only(actor)?;
    let cid = parse_id(IdKind::Charge, cid)?;
    let c = sqlx::query_as::<_, ChargeRow>(
        "select * from ever_pay_charge where id = $1 and account_id = $2",
    )
    .bind(cid)
    .bind(actor.account_id)
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?
    .ok_or(EverPayError::NotFound("charge"))?;
    let rail_ref = c.provider_ref.clone().ok_or_else(|| {
        EverPayError::conflict(
            "charge_has_no_provider_ref",
            "this charge never reached the rail",
        )
    })?;
    let account: Option<String> =
        sqlx::query_scalar("select provider_account_ref from ever_pay_payee where id = $1")
            .bind(c.payee_id)
            .fetch_one(&app.pool)
            .await
            .map_err(db_err)?;
    let account = account.unwrap_or_default();
    let event = match what {
        "succeed" => RailEvent::ChargeSucceeded {
            account_ref: account,
            rail_ref,
            amount_minor: c.amount_minor,
            application_fee_minor: c.application_fee_minor,
            rail_cost_minor: c.rail_cost_minor,
        },
        "fail" => RailEvent::ChargeFailed {
            account_ref: account,
            rail_ref,
            code: "simulated_failure".into(),
        },
        "dispute" => RailEvent::DisputeOpened {
            account_ref: account,
            charge_rail_ref: rail_ref,
            dispute_ref: format!("dp_sim_{}", app.new_id().simple()),
            amount_minor: c.amount_minor,
            evidence_due: Some(Instant(app.now().ns() + 7 * 86_400_000_000_000)),
        },
        _ => return Err(EverPayError::invalid("action", "succeed | fail | dispute")),
    };
    let n = Notification {
        event_id: format!("sim_{}", app.new_id().simple()),
        livemode: false,
        events: vec![event],
    };
    crate::rails::process(app, &c.rail, &n).await?;
    crate::rails::get_charge(app, actor, &id(IdKind::Charge, cid)).await
}

/// `POST /v1/simulations/reservations/{id}/decline_next_capture`.
pub async fn decline_next_capture(app: &App, actor: &Actor, rid: &str) -> Result<Value> {
    actor.require(Need::Write, "simulations")?;
    test_only(actor)?;
    let rid = parse_id(IdKind::Reservation, rid)?;
    let r = sqlx::query("update ever_pay_reservation set decline_next_capture = true where id = $1 and account_id = $2").bind(rid).bind(actor.account_id).execute(&app.pool).await.map_err(db_err)?;
    if r.rows_affected() == 0 {
        return Err(EverPayError::NotFound("reservation"));
    }
    crate::rails::get_reservation(app, actor, &id(IdKind::Reservation, rid)).await
}
