// SPDX-License-Identifier: Apache-2.0
//! Pipes over the API (spec 003 US1, spec 004 US8): every account has a default pipe
//! (`stripe_direct`); every setting carries its compliance note; a pipe whose flags are
//! off is refused when a flow names it; a `PATCH` applies to flows opened afterwards.

use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use ever_pay_core::{Currency, EventType, EverPayError, IdKind, Result};
use ever_pay_db::db_err;
use ever_pay_pipe_api::{
    FundingMode, FxPoint, HoldingLevel, NOTES_VERSION, PayoutControl, PipeCheck, PipeSettings,
    RailCostPayer, ReleasePolicy, check, require_flags,
};

use crate::actor::{Actor, Need, audit};
use crate::events::{Related, emit};
use crate::render::{id, list, ts};
use crate::{App, parse_id};

/// A pipe row.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct PipeRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub name: String,
    pub holding_level: String,
    pub funding_shape: String,
    pub funding_rail: String,
    pub payout_rail: String,
    pub funding_modes: Vec<String>,
    pub rail_cost_payer: String,
    pub payout_control: String,
    pub fx_point: String,
    pub release_policy: String,
    pub cooling_hours: Option<Value>,
    pub free_payout_schedule: Option<String>,
    pub compliance_notes: Value,
    pub notes_version: String,
    pub flags_required: Vec<String>,
    pub currency: String,
    pub metadata: Value,
    pub created_at: time::OffsetDateTime,
}

impl PipeRow {
    /// The settings.
    pub fn settings(&self) -> Result<PipeSettings> {
        Ok(PipeSettings {
            holding_level: HoldingLevel::parse(&self.holding_level)?,
            funding_shape: self.funding_shape.clone(),
            funding_rail: self.funding_rail.clone(),
            payout_rail: self.payout_rail.clone(),
            funding_modes: self
                .funding_modes
                .iter()
                .map(|m| FundingMode::parse(m))
                .collect::<Result<_>>()?,
            rail_cost_payer: RailCostPayer::parse(&self.rail_cost_payer)?,
            payout_control: PayoutControl::parse(&self.payout_control)?,
            fx_point: FxPoint::parse(&self.fx_point)?,
            release_policy: ReleasePolicy::parse(&self.release_policy)?,
            cooling_hours: self.cooling_hours.clone(),
            free_payout_schedule: self.free_payout_schedule.clone(),
            currency: self.currency.parse()?,
        })
    }
}

/// Settings to the JSON copied onto a flow at open.
pub fn settings_json(s: &PipeSettings) -> Value {
    json!({
        "holding_level": s.holding_level.as_str(), "funding_shape": s.funding_shape, "funding_rail": s.funding_rail, "payout_rail": s.payout_rail,
        "funding_modes": s.funding_modes.iter().map(|m| m.as_str()).collect::<Vec<_>>(), "rail_cost_payer": s.rail_cost_payer.as_str(),
        "payout_control": s.payout_control.as_str(), "fx_point": s.fx_point.as_str(), "release_policy": s.release_policy.as_str(), "currency": s.currency.code(),
    })
}

/// Check a pipe against the registry and the deployment flags.
pub fn check_pipe(app: &App, p: &PipeRow) -> Result<PipeCheck> {
    check(&p.settings()?, &app.reg.shape_list())
}

/// Render a pipe.
pub fn render(app: &App, p: &PipeRow, livemode: bool, default_id: Option<Uuid>) -> Value {
    let usable = check_pipe(app, p)
        .and_then(|c| require_flags(&c, &app.cfg.flags))
        .is_ok()
        && app.reg.rail(&p.funding_rail).is_some();
    json!({
        "id": id(IdKind::Pipe, p.id),
        "object": "pipe",
        "livemode": livemode,
        "name": p.name,
        "holding_level": p.holding_level,
        "funding_shape": p.funding_shape,
        "funding_rail": p.funding_rail,
        "payout_rail": p.payout_rail,
        "funding_modes": p.funding_modes,
        "rail_cost_payer": p.rail_cost_payer,
        "payout_control": p.payout_control,
        "fx_point": p.fx_point,
        "release_policy": p.release_policy,
        "cooling_hours": p.cooling_hours,
        "free_payout_schedule": p.free_payout_schedule,
        "currency": p.currency,
        "compliance_notes": p.compliance_notes,
        "notes_version": p.notes_version,
        "flags_required": p.flags_required,
        "usable": usable,
        "default": default_id == Some(p.id),
        "metadata": p.metadata,
        "created": ts(p.created_at),
    })
}

fn settings_from(
    body: &Value,
    base: Option<PipeSettings>,
    default_rail: &str,
) -> Result<PipeSettings> {
    let mut s = base.unwrap_or_else(|| PipeSettings {
        funding_rail: default_rail.into(),
        payout_rail: default_rail.into(),
        ..PipeSettings::stripe_direct()
    });
    let str_of = |k: &str| body.get(k).and_then(|v| v.as_str());
    if let Some(v) = str_of("funding_shape") {
        s.funding_shape = v.into();
        if body.get("funding_modes").is_none() {
            s.funding_modes = match v {
                "stripe_direct" => vec![FundingMode::Reserve, FundingMode::Charge],
                "polar_usage" => vec![FundingMode::Charge],
                _ => vec![FundingMode::Prefund],
            };
        }
    }
    if let Some(v) = str_of("holding_level") {
        s.holding_level = HoldingLevel::parse(v)?;
    }
    if let Some(v) = str_of("funding_rail") {
        s.funding_rail = v.into();
    }
    if let Some(v) = str_of("payout_rail") {
        s.payout_rail = v.into();
    }
    if let Some(m) = body.get("funding_modes").and_then(|v| v.as_array()) {
        s.funding_modes = m
            .iter()
            .filter_map(|x| x.as_str())
            .map(FundingMode::parse)
            .collect::<Result<_>>()?;
    }
    if let Some(v) = str_of("rail_cost_payer") {
        s.rail_cost_payer = RailCostPayer::parse(v)?;
    }
    if let Some(v) = str_of("payout_control") {
        s.payout_control = PayoutControl::parse(v)?;
    }
    if let Some(v) = str_of("fx_point") {
        s.fx_point = FxPoint::parse(v)?;
    }
    if let Some(v) = str_of("release_policy") {
        s.release_policy = ReleasePolicy::parse(v)?;
    }
    if let Some(v) = body.get("cooling_hours") {
        s.cooling_hours = Some(v.clone());
    }
    if let Some(v) = str_of("free_payout_schedule") {
        s.free_payout_schedule = Some(v.into());
    }
    if let Some(v) = str_of("currency") {
        s.currency = v.parse::<Currency>()?;
    }
    Ok(s)
}

async fn insert(
    conn: &mut PgConnection,
    app: &App,
    account: Uuid,
    name: &str,
    s: &PipeSettings,
    c: &PipeCheck,
    metadata: &Value,
) -> Result<PipeRow> {
    sqlx::query_as::<_, PipeRow>(
        "insert into ever_pay_pipe (id, account_id, name, holding_level, funding_shape, funding_rail, payout_rail, funding_modes, rail_cost_payer, payout_control,
           fx_point, release_policy, cooling_hours, free_payout_schedule, compliance_notes, notes_version, flags_required, currency, metadata)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19) returning *",
    )
    .bind(app.new_id())
    .bind(account)
    .bind(name)
    .bind(s.holding_level.as_str())
    .bind(&s.funding_shape)
    .bind(&s.funding_rail)
    .bind(&s.payout_rail)
    .bind(s.funding_modes.iter().map(|m| m.as_str().to_string()).collect::<Vec<_>>())
    .bind(s.rail_cost_payer.as_str())
    .bind(s.payout_control.as_str())
    .bind(s.fx_point.as_str())
    .bind(s.release_policy.as_str())
    .bind(&s.cooling_hours)
    .bind(&s.free_payout_schedule)
    .bind(serde_json::to_value(&c.notes).map_err(EverPayError::internal)?)
    .bind(NOTES_VERSION)
    .bind(c.flags_required.iter().map(|f| f.name().to_string()).collect::<Vec<_>>())
    .bind(s.currency.code())
    .bind(metadata)
    .fetch_one(conn)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => EverPayError::conflict("pipe_name_taken", "a pipe with this name exists"),
        other => db_err(other),
    })
}

/// The account's default pipe, created on first use (`stripe_direct` on the mode's rail).
pub async fn default_pipe(
    conn: &mut PgConnection,
    app: &App,
    account: Uuid,
    livemode: bool,
) -> Result<PipeRow> {
    let current: Option<Uuid> =
        sqlx::query_scalar("select default_pipe_id from ever_pay_account where id = $1 for update")
            .bind(account)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
    if let Some(pid) = current
        && let Some(p) = sqlx::query_as::<_, PipeRow>("select * from ever_pay_pipe where id = $1")
            .bind(pid)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?
    {
        return Ok(p);
    }
    let rail = app.rail_for_mode(livemode);
    let s = PipeSettings {
        funding_rail: rail.clone(),
        payout_rail: rail,
        ..PipeSettings::stripe_direct()
    };
    let c = check(&s, &app.reg.shape_list())?;
    let p = insert(conn, app, account, "Stripe direct", &s, &c, &json!({})).await?;
    sqlx::query("update ever_pay_account set default_pipe_id = $2 where id = $1")
        .bind(account)
        .bind(p.id)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(p)
}

async fn default_id(app: &App, account: Uuid) -> Result<Option<Uuid>> {
    sqlx::query_scalar("select default_pipe_id from ever_pay_account where id = $1")
        .bind(account)
        .fetch_one(&app.pool)
        .await
        .map_err(db_err)
}

/// Load a pipe of the actor's account.
pub async fn load(conn: &mut PgConnection, account: Uuid, pipe: Uuid) -> Result<PipeRow> {
    sqlx::query_as::<_, PipeRow>("select * from ever_pay_pipe where id = $1 and account_id = $2")
        .bind(pipe)
        .bind(account)
        .fetch_optional(conn)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("pipe"))
}

/// `POST /v1/pipes`.
pub async fn create(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Admin, "pipes")?;
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::invalid("name", "required"))?;
    let s = settings_from(body, None, &app.rail_for_mode(actor.livemode))?;
    let c = check(&s, &app.reg.shape_list())?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    default_pipe(&mut tx, app, actor.account_id, actor.livemode).await?;
    let p = insert(
        &mut tx,
        app,
        actor.account_id,
        name,
        &s,
        &c,
        body.get("metadata").unwrap_or(&json!({})),
    )
    .await?;
    if body.get("default").and_then(Value::as_bool) == Some(true) {
        require_flags(&c, &app.cfg.flags)?;
        sqlx::query("update ever_pay_account set default_pipe_id = $2 where id = $1")
            .bind(actor.account_id)
            .bind(p.id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    let def = sqlx::query_scalar::<_, Option<Uuid>>(
        "select default_pipe_id from ever_pay_account where id = $1",
    )
    .bind(actor.account_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    let out = render(app, &p, actor.livemode, def);
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::PipeCreated,
        Related {
            kind: IdKind::Pipe,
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
        "pipe.create",
        Some(("pipe", p.id)),
        "allowed",
        json!({ "funding_shape": s.funding_shape }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(out)
}

/// `GET /v1/pipes`.
pub async fn list_pipes(app: &App, actor: &Actor) -> Result<Value> {
    actor.require(Need::Read, "pipes")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    default_pipe(&mut tx, app, actor.account_id, actor.livemode).await?;
    tx.commit().await.map_err(db_err)?;
    let rows = sqlx::query_as::<_, PipeRow>(
        "select * from ever_pay_pipe where account_id = $1 order by created_at",
    )
    .bind(actor.account_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let def = default_id(app, actor.account_id).await?;
    Ok(list(
        rows.iter()
            .map(|p| render(app, p, actor.livemode, def))
            .collect(),
        false,
        None,
    ))
}

/// `GET /v1/pipes/{id}`.
pub async fn get(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "pipes")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = load(&mut conn, actor.account_id, parse_id(IdKind::Pipe, pid)?).await?;
    Ok(render(
        app,
        &p,
        actor.livemode,
        default_id(app, actor.account_id).await?,
    ))
}

/// `PATCH /v1/pipes/{id}` — applies to flows opened afterwards; running flows keep theirs.
pub async fn update(app: &App, actor: &Actor, pid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Admin, "pipes")?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let p = load(&mut tx, actor.account_id, parse_id(IdKind::Pipe, pid)?).await?;
    let s = settings_from(body, Some(p.settings()?), &p.funding_rail)?;
    let c = check(&s, &app.reg.shape_list())?;
    let p = sqlx::query_as::<_, PipeRow>(
        "update ever_pay_pipe set name = coalesce($2, name), holding_level = $3, funding_shape = $4, funding_rail = $5, payout_rail = $6, funding_modes = $7,
           rail_cost_payer = $8, payout_control = $9, fx_point = $10, release_policy = $11, cooling_hours = $12, free_payout_schedule = $13,
           compliance_notes = $14, notes_version = $15, flags_required = $16, currency = $17, updated_at = now() where id = $1 returning *",
    )
    .bind(p.id)
    .bind(body.get("name").and_then(|v| v.as_str()))
    .bind(s.holding_level.as_str())
    .bind(&s.funding_shape)
    .bind(&s.funding_rail)
    .bind(&s.payout_rail)
    .bind(s.funding_modes.iter().map(|m| m.as_str().to_string()).collect::<Vec<_>>())
    .bind(s.rail_cost_payer.as_str())
    .bind(s.payout_control.as_str())
    .bind(s.fx_point.as_str())
    .bind(s.release_policy.as_str())
    .bind(&s.cooling_hours)
    .bind(&s.free_payout_schedule)
    .bind(serde_json::to_value(&c.notes).map_err(EverPayError::internal)?)
    .bind(NOTES_VERSION)
    .bind(c.flags_required.iter().map(|f| f.name().to_string()).collect::<Vec<_>>())
    .bind(s.currency.code())
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    if body.get("default").and_then(Value::as_bool) == Some(true) {
        require_flags(&c, &app.cfg.flags)?;
        sqlx::query("update ever_pay_account set default_pipe_id = $2 where id = $1")
            .bind(actor.account_id)
            .bind(p.id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    let def = sqlx::query_scalar::<_, Option<Uuid>>(
        "select default_pipe_id from ever_pay_account where id = $1",
    )
    .bind(actor.account_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    let out = render(app, &p, actor.livemode, def);
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::PipeUpdated,
        Related {
            kind: IdKind::Pipe,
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
        "pipe.update",
        Some(("pipe", p.id)),
        "allowed",
        body.clone(),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(out)
}

/// `GET /v1/pipes/{id}/compliance_notes` — one note per setting, with the flags each needs.
pub async fn notes(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "pipes")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = load(&mut conn, actor.account_id, parse_id(IdKind::Pipe, pid)?).await?;
    let c = check_pipe(app, &p)?;
    let missing: Vec<&str> = c
        .flags_required
        .iter()
        .filter(|f| !app.cfg.flags.is_on(**f))
        .map(|f| f.name())
        .collect();
    Ok(json!({
        "object": "list",
        "pipe": id(IdKind::Pipe, p.id),
        "notes_version": NOTES_VERSION,
        "data": c.notes,
        "flags_required": c.flags_required.iter().map(|f| f.name()).collect::<Vec<_>>(),
        "flags_off": missing,
        "implemented": c.implemented,
    }))
}

/// `POST /v1/pipes/preview` — notes for settings without creating anything (the pipe editor).
pub fn preview(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Read, "pipes")?;
    let s = settings_from(body, None, &app.rail_for_mode(actor.livemode))?;
    let c = check(&s, &app.reg.shape_list())?;
    let refusal = require_flags(&c, &app.cfg.flags)
        .err()
        .map(|e| json!({ "slug": e.slug(), "detail": e.to_string() }));
    Ok(
        json!({ "object": "pipe_preview", "compliance_notes": c.notes, "flags_required": c.flags_required.iter().map(|f| f.name()).collect::<Vec<_>>(), "refusal": refusal }),
    )
}
