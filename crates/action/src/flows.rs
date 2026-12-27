// SPDX-License-Identifier: Apache-2.0
//! Flows: quote, open, pause, resume, rate, close, heartbeat — and the direct-pipe money jobs
//! (specs 002, 003, 005). Every transition locks the flow row, books its checkpoint and writes its
//! events in one transaction; the rail is called between transactions, never inside one.
//!
//! **The guarantee on `stripe_direct`:** a card block is authorized on the payee's own account
//! before it runs; at its end exactly what accrued is captured with Ever's per-second fee as the
//! application fee, and the next block is authorized; a declined authorization or a failed capture
//! pauses the flow **at the block end**, even when the decline is learned later, and nothing resumes
//! by itself (the `attended` gate). Checkpoints never book past the authorized block.

use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use ever_pay_core::{
    Duration, EventType, EverPayError, IdKind, Instant, Money, NANO_PER_MINOR, Rate, RateSpec,
    Result,
};
use ever_pay_db::db_err;
use ever_pay_engine::pg::{self as store, FlowRow, Next};
use ever_pay_pipe_api::{FundingMode, require_flags};
use ever_pay_policy_api::{Cadence, PlanContext, RiskContext};
use ever_pay_rail_api::{AuthorizeRequest, CaptureRequest, ChargeRequest, MethodKind, RailError};

use crate::actor::{Actor, Need, audit};
use crate::events::{Related, emit};
use crate::parties::{self, gate};
use crate::render::{self, ChargeRow, FlowView, id, list};
use crate::{App, parse_id};

/// Default maximum continuous session (24 hours).
pub const DEFAULT_MAX_SESSION_NS: i64 = 24 * 3_600_000_000_000;
/// A flow lives at most ten years (doc 04 §2.4).
pub const MAX_LIFETIME_NS: i64 = 3_650 * 86_400_000_000_000;

/// List filters.
#[derive(Debug, Clone, Default)]
pub struct FlowFilter {
    /// `pyr_…`.
    pub payer: Option<String>,
    /// `pye_…`.
    pub payee: Option<String>,
    /// `pipe_…`.
    pub pipe: Option<String>,
    /// Status.
    pub status: Option<String>,
    /// Reference.
    pub reference: Option<String>,
    /// Page size.
    pub limit: Option<i64>,
    /// Cursor.
    pub cursor: Option<String>,
}

// ── Reading ────────────────────────────────────────────────────────────────────────────────────

async fn view(
    conn: &mut PgConnection,
    app: &App,
    f: &FlowRow,
    with_segments: bool,
) -> Result<FlowView> {
    let now = app.now_for(f.test_clock_id).await?;
    let sync = store::sync_state(conn, f).await?;
    let accrued = ever_pay_engine::math::earned_at(&sync, now.ns())?;
    let segments = if with_segments {
        Some(store::segments(conn, f.id).await?)
    } else {
        None
    };
    let rail_cost = app.reg.rail(&f.funding_rail).map(|r| {
        let (method, event) = if f.funding_mode == "reserve" {
            (MethodKind::Card, "card_block_capture")
        } else {
            (MethodKind::UsBankAccount, "bank_debit_window")
        };
        let eco = r.economics(method);
        let block_amount = f
            .outflow()
            .ok()
            .and_then(|o| o.accrue(f.cadence_ns).ok())
            .map_or(0, |n| i64::try_from(n / NANO_PER_MINOR).unwrap_or(0));
        (
            event.to_string(),
            eco.fee_on(block_amount),
            f.rail_cost_payer.clone(),
        )
    });
    Ok(FlowView {
        sync,
        accrued_nano: accrued,
        now,
        segments,
        rail_cost,
    })
}

/// Render a flow as the API returns it.
pub async fn render_flow(
    conn: &mut PgConnection,
    app: &App,
    f: &FlowRow,
    livemode: bool,
    with_segments: bool,
) -> Result<Value> {
    let v = view(conn, app, f, with_segments).await?;
    render::flow(f, &v, livemode)
}

async fn load(conn: &mut PgConnection, actor: &Actor, fid: Uuid) -> Result<FlowRow> {
    let f = store::get_flow(conn, fid)
        .await?
        .ok_or(EverPayError::NotFound("flow"))?;
    if f.account_id != actor.account_id {
        return Err(EverPayError::NotFound("flow"));
    }
    if actor.require_party("payee", f.payee_id).is_err()
        && actor.require_party("payer", f.payer_id).is_err()
    {
        return Err(EverPayError::NotFound("flow"));
    }
    Ok(f)
}

/// `GET /v1/flows/{id}`.
pub async fn get(app: &App, actor: &Actor, fid: &str, segments: bool) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let f = load(&mut conn, actor, parse_id(IdKind::Flow, fid)?).await?;
    render_flow(&mut conn, app, &f, actor.livemode, segments).await
}

/// `GET /v1/flows`.
pub async fn list_flows(app: &App, actor: &Actor, q: &FlowFilter) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    let payer = q
        .payer
        .as_deref()
        .map(|p| parse_id(IdKind::Payer, p))
        .transpose()?;
    let payee = q
        .payee
        .as_deref()
        .map(|p| parse_id(IdKind::Payee, p))
        .transpose()?;
    let pipe = q
        .pipe
        .as_deref()
        .map(|p| parse_id(IdKind::Pipe, p))
        .transpose()?;
    let before = q
        .cursor
        .as_deref()
        .map(|c| parse_id(IdKind::Flow, c))
        .transpose()?;
    if let crate::actor::Credential::Portal {
        party_kind,
        party_id,
    } = &actor.cred
    {
        let ok = (party_kind == "payee" && payee == Some(*party_id))
            || (party_kind == "payer" && payer == Some(*party_id));
        if !ok {
            return Err(EverPayError::Forbidden(
                "a portal session lists only its own party's flows".into(),
            ));
        }
    }
    let limit = q.limit.unwrap_or(25).clamp(1, 100);
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let rows = sqlx::query_as::<_, FlowRow>(
        "select * from ever_pay_flow where account_id = $1 and ($2::uuid is null or payer_id = $2) and ($3::uuid is null or payee_id = $3)
           and ($4::uuid is null or pipe_id = $4) and ($5::text is null or status = $5) and ($6::text is null or reference = $6) and ($7::uuid is null or id < $7)
         order by id desc limit $8",
    )
    .bind(actor.account_id)
    .bind(payer)
    .bind(payee)
    .bind(pipe)
    .bind(q.status.as_deref())
    .bind(q.reference.as_deref())
    .bind(before)
    .bind(limit + 1)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let n = usize::try_from(limit).unwrap_or(25);
    let has_more = rows.len() > n;
    let mut data = vec![];
    for f in rows.iter().take(n) {
        data.push(render_flow(&mut conn, app, f, actor.livemode, false).await?);
    }
    let next = if has_more {
        rows.get(n - 1).map(|f| id(IdKind::Flow, f.id))
    } else {
        None
    };
    Ok(list(data, has_more, next))
}

/// `GET /v1/flows/{id}/segments`.
pub async fn segments(app: &App, actor: &Actor, fid: &str) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let f = load(&mut conn, actor, parse_id(IdKind::Flow, fid)?).await?;
    let segs = store::segments(&mut conn, f.id).await?;
    Ok(list(
        segs.iter().map(render::segment).collect(),
        false,
        None,
    ))
}

/// `GET /v1/flows/{id}/checkpoints`.
pub async fn checkpoints(app: &App, actor: &Actor, fid: &str) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let f = load(&mut conn, actor, parse_id(IdKind::Flow, fid)?).await?;
    let rows = sqlx::query_as::<_, store::CheckpointRow>(
        "select * from ever_pay_checkpoint where flow_id = $1 order by seq",
    )
    .bind(f.id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let cur = f.currency()?;
    Ok(list(
        rows.iter().map(|c| render::checkpoint(c, cur)).collect(),
        false,
        None,
    ))
}

/// `GET /v1/flows/{id}/charges`.
pub async fn charges(app: &App, actor: &Actor, fid: &str) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let f = load(&mut conn, actor, parse_id(IdKind::Flow, fid)?).await?;
    let rows = sqlx::query_as::<_, ChargeRow>(
        "select * from ever_pay_charge where flow_id = $1 order by created_at",
    )
    .bind(f.id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(list(
        rows.iter()
            .map(|c| render::charge(c, actor.livemode))
            .collect(),
        false,
        None,
    ))
}

// ── Opening ────────────────────────────────────────────────────────────────────────────────────

/// Everything an open or a quote resolves before anything is written.
struct Plan {
    payer: parties::PayerRow,
    payee: parties::PayeeRow,
    pipe: crate::pipes::PipeRow,
    rate: Rate,
    rate_spec: RateSpec,
    method: Option<parties::PmRow>,
    mode: FundingMode,
    cadence: Cadence,
    ever_ppm: u32,
    app_ppm: u32,
    app_to: Option<String>,
    app_rate: Option<Value>,
    sur_ppm: u32,
    sur_to: Option<String>,
    sur_rate: Option<Value>,
    economics: ever_pay_rail_api::RailEconomics,
}

fn fee_rate_of(
    body: &Value,
    key: &str,
    flow_rate: &Rate,
) -> Result<(u32, Option<String>, Option<Value>)> {
    let Some(f) = body
        .get("fees")
        .and_then(|f| f.get(key))
        .filter(|v| !v.is_null())
    else {
        return Ok((0, None, None));
    };
    let spec: RateSpec = serde_json::from_value(f.clone())
        .map_err(|e| EverPayError::invalid(format!("fees.{key}"), e.to_string()))?;
    let r = Rate::parse(&spec)?;
    let ppm = flow_rate.ppm_of(&r)?;
    let to = f.get("to").and_then(|v| v.as_str()).map(str::to_string);
    Ok((
        ppm,
        to,
        Some(json!({ "amount": spec.amount, "currency": spec.currency.code(), "per": spec.per })),
    ))
}

async fn plan(
    conn: &mut PgConnection,
    app: &App,
    actor: &Actor,
    body: &Value,
    for_quote: bool,
) -> Result<Plan> {
    let payer_id = parse_id(
        IdKind::Payer,
        body.get("payer")
            .and_then(|v| v.as_str())
            .ok_or_else(|| EverPayError::invalid("payer", "required"))?,
    )?;
    let payee_id = parse_id(
        IdKind::Payee,
        body.get("payee")
            .and_then(|v| v.as_str())
            .ok_or_else(|| EverPayError::invalid("payee", "required"))?,
    )?;
    let payer = parties::load_payer(conn, actor.account_id, payer_id).await?;
    let payee = parties::load_payee(conn, actor.account_id, payee_id).await?;
    let rate_spec: RateSpec = serde_json::from_value(
        body.get("rate")
            .cloned()
            .ok_or_else(|| EverPayError::invalid("rate", "required"))?,
    )
    .map_err(|e| EverPayError::invalid("rate", e.to_string()))?;
    let rate = Rate::parse(&rate_spec)?;
    if !rate.currency().launch_allowed() {
        return Err(EverPayError::invalid(
            "rate.currency",
            "USD is the only currency available",
        ));
    }
    let pipe = match body.get("pipe").and_then(|v| v.as_str()) {
        Some(p) => crate::pipes::load(conn, actor.account_id, parse_id(IdKind::Pipe, p)?).await?,
        None => match payer.default_pipe_id {
            Some(p) => crate::pipes::load(conn, actor.account_id, p).await?,
            None => crate::pipes::default_pipe(conn, app, actor.account_id, actor.livemode).await?,
        },
    };
    let check = crate::pipes::check_pipe(app, &pipe)?;
    require_flags(&check, &app.cfg.flags)?;
    if pipe.currency != rate.currency().code() {
        return Err(EverPayError::invalid(
            "rate.currency",
            "one currency per flow: the rate's currency must be the pipe's",
        ));
    }
    let rail = app.rail(&pipe.funding_rail)?;
    if pipe.funding_shape == "polar_usage" && payee.kind == "human" {
        return Err(EverPayError::conflict(
            "human_services_refused",
            "the polar_usage pipe serves software, API and agent payees only: Polar's acceptable-use policy excludes human services",
        ));
    }
    if !for_quote {
        if payee.offboarded_at.is_some() || payer.offboarded_at.is_some() {
            return Err(EverPayError::conflict(
                "party_offboarded",
                "this payer or payee was offboarded",
            ));
        }
        if payee.connect_status != "connected"
            || payee.connect_provider.as_deref() != Some(parties::provider_of(&pipe.funding_rail))
        {
            return Err(EverPayError::conflict_with(
                "payee_not_connected",
                "the payee has not connected their own payment account on this pipe's rail",
                json!({ "connect_session_url": format!("/v1/payees/{}/connect/sessions", id(IdKind::Payee, payee.id)), "payee": id(IdKind::Payee, payee.id) }),
            ));
        }
    }
    let prefer = body
        .get("funding")
        .and_then(|f| f.get("payment_method"))
        .and_then(|v| v.as_str())
        .map(|p| parse_id(IdKind::PaymentMethod, p))
        .transpose()?;
    let method = parties::active_method(conn, payer.id, prefer).await?;
    if method.is_none() && !for_quote {
        return Err(EverPayError::conflict_with(
            "payer_has_no_payment_method",
            "the payer has not saved a payment method",
            json!({ "setup_session_url": format!("/v1/payers/{}/payment_methods/setup_session", id(IdKind::Payer, payer.id)) }),
        ));
    }
    let kind = method
        .as_ref()
        .and_then(|m| MethodKind::parse(&m.kind))
        .unwrap_or(MethodKind::Card);
    let mode = if kind == MethodKind::Card {
        FundingMode::Reserve
    } else {
        FundingMode::Charge
    };
    let settings = pipe.settings()?;
    if !settings.funding_modes.contains(&mode) {
        return Err(EverPayError::conflict(
            "funding_mode_not_on_pipe",
            format!("this pipe does not allow `{}`", mode.as_str()),
        ));
    }
    let (app_ppm, app_to, app_rate) = fee_rate_of(body, "application", &rate)?;
    let (sur_ppm, sur_to, sur_rate) = fee_rate_of(body, "surcharge", &rate)?;
    let ever_ppm: i32 =
        sqlx::query_scalar("select ever_fee_ppm from ever_pay_account where id = $1")
            .bind(actor.account_id)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
    let ever_ppm = u32::try_from(ever_ppm).unwrap_or(0);
    if u64::from(ever_ppm) + u64::from(app_ppm) >= 1_000_000 {
        return Err(EverPayError::invalid(
            "fees.application",
            "fees must leave the payee something",
        ));
    }
    let surcharge = rate.scale_ppm(sur_ppm)?;
    let outflow = rate.checked_add(&surcharge)?;
    let policy = app
        .reg
        .funding_policies
        .get(&mode)
        .cloned()
        .ok_or_else(|| {
            EverPayError::conflict(
                "funding_policy_missing",
                format!("no plugin provides the `{}` funding policy", mode.as_str()),
            )
        })?;
    let requested = body
        .get("funding")
        .and_then(|f| {
            f.get(if mode == FundingMode::Reserve {
                "block"
            } else {
                "window"
            })
        })
        .and_then(|v| v.as_str())
        .map(Duration::parse_iso)
        .transpose()?;
    let economics = rail.economics(kind);
    let cadence = policy.plan(&PlanContext {
        outflow,
        economics: economics.clone(),
        requested,
    })?;
    Ok(Plan {
        payer,
        payee,
        pipe,
        rate,
        rate_spec,
        method,
        mode,
        cadence,
        ever_ppm,
        app_ppm,
        app_to,
        app_rate,
        sur_ppm,
        sur_to,
        sur_rate,
        economics,
    })
}

fn fees_preview(p: &Plan) -> Result<Value> {
    let ever = p.rate.scale_ppm(p.ever_ppm)?;
    let app = p.rate.scale_ppm(p.app_ppm)?;
    let sur = p.rate.scale_ppm(p.sur_ppm)?;
    let outflow = p.rate.checked_add(&sur)?;
    let block_amount =
        i64::try_from(outflow.accrue(p.cadence.length_ns())? / NANO_PER_MINOR).unwrap_or(0);
    let mut fees = json!({ "ever": render::fee_rate(&ever)?, "application": Value::Null, "surcharge": Value::Null });
    if p.app_ppm > 0 {
        fees["application"] = render::fee_rate(&app)?;
        fees["application"]["to"] = json!(p.app_to);
    }
    if p.sur_ppm > 0 {
        fees["surcharge"] = render::fee_rate(&sur)?;
        fees["surcharge"]["to"] = json!(p.sur_to);
    }
    let event = if p.mode == FundingMode::Reserve {
        "card_block_capture"
    } else {
        "bank_debit_window"
    };
    fees["rail"] = json!([{ "event": event, "amount": Money::from_minor(p.economics.fee_on(block_amount), p.rate.currency()).to_decimal_string(), "currency": p.rate.currency().code(),
        "paid_by": p.pipe.rail_cost_payer, "note": format!("the provider's processing fee on a full {} of {}, at its published prices ({})", if p.mode == FundingMode::Reserve { "block" } else { "window" }, Money::from_minor(block_amount, p.rate.currency()).to_decimal_string(), p.economics.source) }]);
    Ok(
        json!({ "fees": fees, "first_charge": { "kind": if p.mode == FundingMode::Reserve { "authorize_then_capture" } else { "charge" }, "up_to": render::money(block_amount, p.rate.currency()), "every": Duration(p.cadence.length_ns()).to_iso() } }),
    )
}

/// `POST /v1/flows/quote` — the fee block, the first charge and the pipe's notes; nothing opens.
pub async fn quote(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = plan(&mut conn, app, actor, body, true).await?;
    let mut out = fees_preview(&p)?;
    out["object"] = json!("flow_quote");
    out["rate"] = render::rate(&p.rate_spec.amount, &p.rate_spec.per, &p.rate);
    out["pipe"] = json!(id(IdKind::Pipe, p.pipe.id));
    out["compliance_notes"] = p.pipe.compliance_notes.clone();
    out["funding"] =
        json!({ "mode": p.mode.as_str(), "cadence": Duration(p.cadence.length_ns()).to_iso() });
    Ok(out)
}

/// `POST /v1/flows` — open a flow. On `stripe_direct` with a card, the first block is authorized on
/// the payee's account before the flow runs.
pub async fn open(app: &App, actor: &Actor, body: &Value, approval: Option<&str>) -> Result<Value> {
    actor.require(Need::Money, "flows")?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let p = plan(&mut tx, app, actor, body, false).await?;
    let now = app.now_for(p.payer.test_clock_id).await?;
    let ns = now.ns();
    let time_source = body
        .get("time_source")
        .cloned()
        .unwrap_or_else(|| json!({ "kind": "clock" }));
    let ts_kind = time_source
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("clock");
    let lease_ns = match ts_kind {
        "clock" => None,
        "heartbeat" => {
            let l = time_source
                .get("lease")
                .and_then(|v| v.as_str())
                .map(Duration::parse_iso)
                .transpose()?
                .map_or(ever_pay_plugin_time_lease_default(), Duration::ns);
            if !(15_000_000_000..=3_600_000_000_000).contains(&l) {
                return Err(EverPayError::invalid(
                    "time_source.lease",
                    "a lease is between 15 seconds and one hour",
                ));
            }
            Some(l)
        }
        "reported" => {
            return Err(EverPayError::invalid(
                "time_source.kind",
                "reported intervals are not built yet; use clock or heartbeat",
            ));
        }
        other => {
            return Err(EverPayError::invalid(
                "time_source.kind",
                format!("unknown time source `{other}`"),
            ));
        }
    };
    let max_session = time_source
        .get("max_session")
        .and_then(|v| v.as_str())
        .map(Duration::parse_iso)
        .transpose()?
        .map_or(DEFAULT_MAX_SESSION_NS, Duration::ns);
    if !(3_600_000_000_000..=7 * 86_400_000_000_000).contains(&max_session) {
        return Err(EverPayError::invalid(
            "time_source.max_session",
            "between one hour and seven days",
        ));
    }
    let starts_at = body
        .get("starts_at")
        .and_then(|v| v.as_str())
        .map(Instant::parse_rfc3339)
        .transpose()?
        .map(Instant::ns)
        .filter(|s| *s > ns);
    let ends_at = body
        .get("ends_at")
        .and_then(|v| v.as_str())
        .map(Instant::parse_rfc3339)
        .transpose()?
        .map(Instant::ns);
    let begin = starts_at.unwrap_or(ns);
    let ends_at = Some(ends_at.unwrap_or(begin + MAX_LIFETIME_NS));
    if ends_at.is_some_and(|e| e <= begin) {
        return Err(EverPayError::invalid("ends_at", "must be after the start"));
    }
    if ends_at.is_some_and(|e| e - begin > MAX_LIFETIME_NS) {
        return Err(EverPayError::invalid(
            "ends_at",
            "a flow lives at most ten years",
        ));
    }
    let cap_minor = body
        .get("cap")
        .filter(|v| !v.is_null())
        .map(|c| -> Result<i64> {
            let amount = c
                .get("amount")
                .and_then(|v| v.as_str())
                .ok_or_else(|| EverPayError::invalid("cap.amount", "required"))?;
            let m = Money::parse(amount, p.rate.currency())?;
            if m.minor <= 0 {
                return Err(EverPayError::invalid("cap", "must be positive"));
            }
            Ok(m.minor)
        })
        .transpose()?;
    // mandates (doc 08 §7): bounded standing permission for platforms and agents
    let mandate = crate::mandates::enforce_open(
        &mut tx,
        app,
        actor,
        &p.payer,
        &p.payee,
        &p.rate,
        cap_minor,
        p.cadence.length_ns(),
        body,
        approval,
    )
    .await?;
    // risk gates
    let first_block = i64::try_from(
        p.rate
            .checked_add(&p.rate.scale_ppm(p.sur_ppm)?)?
            .accrue(p.cadence.length_ns())?
            / NANO_PER_MINOR,
    )
    .unwrap_or(0);
    let new_pair: bool = sqlx::query_scalar("select not exists(select 1 from ever_pay_flow where payer_id = $1 and payee_id = $2 and created_at < now() - interval '7 days')")
        .bind(p.payer.id)
        .bind(p.payee.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
    let pair_today: i64 = sqlx::query_scalar("select coalesce(sum(amount_minor),0)::bigint from ever_pay_charge where payer_id = $1 and payee_id = $2 and kind = 'authorize' and status = 'succeeded' and created_at > now() - interval '1 day'")
        .bind(p.payer.id)
        .bind(p.payee.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
    if p.mode == FundingMode::Reserve {
        gate(
            app,
            &RiskContext {
                action: "open_flow".into(),
                new_pair,
                pair_card_today_minor: pair_today,
                pair_card_adding_minor: first_block,
                card_funding: p.method.as_ref().and_then(|m| m.funding.clone()),
                ..RiskContext::default()
            },
        )?;
    }
    // `unique_reference: true`: at most one unclosed flow per reference on the account, so an
    // integrator that retries an open under a new key adopts the flow instead of opening a second.
    // The advisory lock orders two concurrent opens of one reference: the second sees the first.
    let reference = body.get("reference").and_then(|v| v.as_str());
    if body.get("unique_reference").and_then(Value::as_bool) == Some(true) {
        let Some(r) = reference else {
            return Err(EverPayError::invalid(
                "reference",
                "unique_reference needs a reference to be unique on",
            ));
        };
        sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("flow-reference:{}:{r}", actor.account_id))
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let open: Option<Uuid> = sqlx::query_scalar(
            "select id from ever_pay_flow where account_id = $1 and reference = $2 and status <> 'closed'
             order by created_at limit 1",
        )
        .bind(actor.account_id)
        .bind(r)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        if let Some(existing) = open {
            return Err(EverPayError::conflict_with(
                "flow_reference_in_use",
                "an open flow already has this reference",
                json!({ "flow": id(IdKind::Flow, existing) }),
            ));
        }
    }
    let fid = app.new_id();
    let funded_now = p.mode == FundingMode::Charge;
    let running_now = funded_now && starts_at.is_none();
    let settings = crate::pipes::settings_json(&p.pipe.settings()?);
    sqlx::query(
        "insert into ever_pay_flow (id, account_id, payer_id, payee_id, pipe_id, pipe_settings, mandate_id, currency, requested, status, paused_reason, funded, attended,
           time_source, lease_ns, lease_until_ns, session_started_ns, max_session_ns, starts_at_ns, ends_at_ns, cap_minor, rate_amount, rate_per, rate_num, rate_den,
           settled_through_ns, ever_fee_ppm, app_fee_ppm, app_fee_to, app_fee_rate, surcharge_ppm, surcharge_to, surcharge_rate, rail_cost_payer, funding_rail, funding_mode,
           cadence_ns, block_from_ns, block_through_ns, payment_method_id, reference, metadata, test_clock_id, opened_at_ns)
         values ($1,$2,$3,$4,$5,$6,$7,$8,'running',$9,null,$10,true,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27,$28,$29,$30,$31,$32,$33,$34,$35,$36,$37,$38,$39,$40,$41)",
    )
    .bind(fid)
    .bind(actor.account_id)
    .bind(p.payer.id)
    .bind(p.payee.id)
    .bind(p.pipe.id)
    .bind(&settings)
    .bind(mandate)
    .bind(p.rate.currency().code())
    .bind(if running_now { "active" } else { "scheduled" })
    .bind(funded_now)
    .bind(&time_source)
    .bind(lease_ns)
    .bind(lease_ns.map(|l| begin + l))
    .bind(if running_now { Some(ns) } else { None })
    .bind(max_session)
    .bind(starts_at)
    .bind(ends_at)
    .bind(cap_minor)
    .bind(&p.rate_spec.amount)
    .bind(&p.rate_spec.per)
    .bind(i64::try_from(p.rate.num()).map_err(|_| EverPayError::Arithmetic("num"))?)
    .bind(i64::try_from(p.rate.den()).map_err(|_| EverPayError::Arithmetic("den"))?)
    .bind(ns)
    .bind(i32::try_from(p.ever_ppm).unwrap_or(0))
    .bind(i32::try_from(p.app_ppm).unwrap_or(0))
    .bind(&p.app_to)
    .bind(&p.app_rate)
    .bind(i32::try_from(p.sur_ppm).unwrap_or(0))
    .bind(&p.sur_to)
    .bind(&p.sur_rate)
    .bind(&p.pipe.rail_cost_payer)
    .bind(&p.pipe.funding_rail)
    .bind(p.mode.as_str())
    .bind(p.cadence.length_ns())
    .bind(if funded_now { Some(begin) } else { None })
    .bind(if funded_now { Some(begin + p.cadence.length_ns()) } else { None })
    .bind(p.method.as_ref().map(|m| m.id))
    .bind(reference)
    .bind(body.get("metadata").cloned().unwrap_or_else(|| json!({})))
    .bind(p.payer.test_clock_id)
    .bind(ns)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    let first = if running_now {
        Next::Accruing(p.rate)
    } else {
        Next::Paused("scheduled".into())
    };
    store::insert_segment(&mut tx, fid, 1, ns, &first, &p.rate).await?;
    if let Some(s) = starts_at {
        ever_pay_db::schedule(
            &mut tx,
            app.new_id(),
            "flow_start",
            &fid.to_string(),
            s,
            p.payer.test_clock_id,
            &json!({}),
        )
        .await?;
    }
    let f = store::get_flow(&mut tx, fid)
        .await?
        .ok_or(EverPayError::NotFound("flow"))?;
    if running_now {
        reschedule(&mut tx, app, &f).await?;
    }
    let out = render_flow(&mut tx, app, &f, actor.livemode, false).await?;
    emit(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        EventType::FlowOpened,
        Related {
            kind: IdKind::Flow,
            id: fid,
        },
        &out,
        &party_topics(&f),
        Some(&out["sync"]),
    )
    .await?;
    audit(
        &mut tx,
        app,
        actor,
        "flow.open",
        Some(("flow", fid)),
        "allowed",
        json!({ "pipe": id(IdKind::Pipe, p.pipe.id), "mode": p.mode.as_str() }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    // cards: authorize the first block on the payee's account, outside the transaction
    if p.mode == FundingMode::Reserve && starts_at.is_none() {
        let adopt = body
            .get("funding")
            .and_then(|f| f.get("reservation"))
            .and_then(|v| v.as_str())
            .map(|r| parse_id(IdKind::Reservation, r))
            .transpose()?;
        start_block(app, fid, adopt, None).await?;
    }
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let f = store::get_flow(&mut conn, fid)
        .await?
        .ok_or(EverPayError::NotFound("flow"))?;
    render_flow(&mut conn, app, &f, actor.livemode, false).await
}

fn ever_pay_plugin_time_lease_default() -> i64 {
    60_000_000_000
}

/// Extra topics a flow's events go to.
#[must_use]
pub fn party_topics(f: &FlowRow) -> Vec<String> {
    vec![
        format!("payee:{}", id(IdKind::Payee, f.payee_id)),
        format!("payer:{}", id(IdKind::Payer, f.payer_id)),
    ]
}

// ── Jobs bookkeeping ───────────────────────────────────────────────────────────────────────────

/// (Re)schedule the flow's jobs after a transition: the stop job at the earliest stop instant, the
/// block-end (cards) or window-end (bank) job at the block or window end.
pub async fn reschedule(conn: &mut PgConnection, app: &App, f: &FlowRow) -> Result<()> {
    let subject = f.id.to_string();
    if f.is_closed() {
        for k in ["flow_stop", "block_end", "window_end", "flow_start"] {
            ever_pay_db::unschedule(conn, k, &subject).await?;
        }
        return Ok(());
    }
    match store::stop_instant(conn, f).await? {
        Some((t, reason, closes)) => {
            ever_pay_db::schedule(
                conn,
                app.new_id(),
                "flow_stop",
                &subject,
                t,
                f.test_clock_id,
                &json!({ "reason": reason, "closes": closes }),
            )
            .await?
        }
        None => ever_pay_db::unschedule(conn, "flow_stop", &subject).await?,
    }
    if let Some(bt) = f.block_through_ns {
        let kind = if f.funding_mode == "reserve" {
            "block_end"
        } else {
            "window_end"
        };
        ever_pay_db::schedule(
            conn,
            app.new_id(),
            kind,
            &subject,
            bt,
            f.test_clock_id,
            &json!({}),
        )
        .await?;
    }
    Ok(())
}

async fn commit_transition(
    tx: &mut PgConnection,
    app: &App,
    f: &FlowRow,
    livemode: bool,
    event: EventType,
    extra: Value,
) -> Result<Value> {
    store::save_state(tx, f).await?;
    let f = store::get_flow(tx, f.id)
        .await?
        .ok_or(EverPayError::NotFound("flow"))?;
    reschedule(tx, app, &f).await?;
    let mut out = render_flow(tx, app, &f, livemode, false).await?;
    if let Value::Object(m) = &extra {
        for (k, v) in m {
            out[k] = v.clone();
        }
    }
    emit(
        tx,
        app,
        f.account_id,
        livemode,
        event,
        Related {
            kind: IdKind::Flow,
            id: f.id,
        },
        &out,
        &party_topics(&f),
        Some(&out["sync"]),
    )
    .await?;
    Ok(out)
}

async fn livemode_of(conn: &mut PgConnection, account: Uuid) -> Result<bool> {
    sqlx::query_scalar("select mode = 'live' from ever_pay_account where id = $1")
        .bind(account)
        .fetch_one(conn)
        .await
        .map_err(db_err)
}

async fn book(
    conn: &mut PgConnection,
    app: &App,
    f: &mut FlowRow,
    t: i64,
    reason: &str,
) -> Result<()> {
    if let Some(b) = store::checkpoint(conn, f, t, reason, app.new_id(), app.new_id()).await? {
        let live = livemode_of(conn, f.account_id).await?;
        let cur = f.currency()?;
        emit(
            conn,
            app,
            f.account_id,
            live,
            EventType::FlowCheckpointed,
            Related {
                kind: IdKind::Flow,
                id: f.id,
            },
            &render::checkpoint(&b.checkpoint, cur),
            &party_topics(f),
            None,
        )
        .await?;
    }
    Ok(())
}

// ── Transitions requested by the integrator ────────────────────────────────────────────────────

/// `POST /v1/flows/{id}/pause` — a paused flow accrues nothing; pausing a paused flow is a no-op.
pub async fn pause(app: &App, actor: &Actor, fid: &str) -> Result<Value> {
    actor.require(Need::Write, "flows")?;
    let fid = parse_id(IdKind::Flow, fid)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    load(&mut tx, actor, fid).await?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    if f.is_closed() {
        return Err(EverPayError::conflict("flow_closed", "the flow is closed"));
    }
    if f.requested == "paused" {
        let out = render_flow(&mut tx, app, &f, actor.livemode, false).await?;
        tx.commit().await.map_err(db_err)?;
        return Ok(out);
    }
    let now = app.now_for(f.test_clock_id).await?.ns();
    let at = f
        .bookable_until()
        .map_or(now, |b| b.min(now))
        .max(f.settled_through_ns);
    book(&mut tx, app, &mut f, at, "pause").await?;
    if at < now {
        store::pause_from(&mut tx, &f, at, "requested").await?;
    } else {
        store::boundary(&mut tx, &f, at, &Next::Paused("requested".into())).await?;
    }
    f.requested = "paused".into();
    if f.status != "scheduled" {
        f.status = "paused".into();
    }
    f.paused_reason = Some("requested".into());
    f.session_started_ns = None;
    let out = commit_transition(
        &mut tx,
        app,
        &f,
        actor.livemode,
        EventType::FlowPaused,
        json!({}),
    )
    .await?;
    audit(
        &mut tx,
        app,
        actor,
        "flow.pause",
        Some(("flow", fid)),
        "allowed",
        json!({}),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(out)
}

/// `POST /v1/flows/{id}/resume` — sets the `attended` gate and accrues again if every gate passes;
/// on a card pipe with no live authorization a new block is authorized first.
pub async fn resume(app: &App, actor: &Actor, fid: &str) -> Result<Value> {
    actor.require(Need::Money, "flows")?;
    let fid = parse_id(IdKind::Flow, fid)?;
    {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        load(&mut conn, actor, fid).await?;
    }
    resume_inner(app, fid, actor.livemode).await?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let f = store::get_flow(&mut conn, fid)
        .await?
        .ok_or(EverPayError::NotFound("flow"))?;
    render_flow(&mut conn, app, &f, actor.livemode, false).await
}

async fn resume_inner(app: &App, fid: Uuid, livemode: bool) -> Result<()> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    if f.is_closed() {
        return Err(EverPayError::conflict("flow_closed", "the flow is closed"));
    }
    if f.status == "frozen" {
        return Err(EverPayError::conflict(
            "flow_frozen",
            "the flow is frozen pending a review",
        ));
    }
    let payee = parties::load_payee(&mut tx, f.account_id, f.payee_id).await?;
    if payee.connect_status != "connected" {
        return Err(EverPayError::conflict_with(
            "payee_not_connected",
            "the payee's payment account is not connected",
            json!({ "connect_session_url": format!("/v1/payees/{}/connect/sessions", id(IdKind::Payee, f.payee_id)) }),
        ));
    }
    let now = app.now_for(f.test_clock_id).await?.ns();
    if f.starts_at_ns.is_some_and(|s| s > now) {
        f.requested = "running".into();
        store::save_state(&mut tx, &f).await?;
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    }
    if f.status == "active" && f.requested == "running" {
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    }
    if parties::active_method(&mut tx, f.payer_id, f.payment_method_id)
        .await?
        .is_none()
    {
        return Err(EverPayError::conflict_with(
            "payer_has_no_payment_method",
            "the payer has no usable payment method",
            json!({ "setup_session_url": format!("/v1/payers/{}/payment_methods/setup_session", id(IdKind::Payer, f.payer_id)) }),
        ));
    }
    f.requested = "running".into();
    f.attended = true;
    let authorized = f.funding_mode != "reserve"
        || (f.reservation_id.is_some() && f.block_through_ns.is_some_and(|bt| bt > now));
    if !authorized {
        store::save_state(&mut tx, &f).await?;
        tx.commit().await.map_err(db_err)?;
        return start_block(app, fid, None, None).await;
    }
    store::boundary(
        &mut tx,
        &f,
        now.max(f.settled_through_ns),
        &Next::Accruing(f.rate()?),
    )
    .await?;
    f.status = "active".into();
    f.paused_reason = None;
    f.session_started_ns = Some(now);
    if f.funding_mode == "charge" && f.block_through_ns.is_none() {
        f.block_from_ns = Some(now);
        f.block_through_ns = Some(now + f.cadence_ns);
    }
    if let Some(l) = f.lease_ns {
        f.lease_until_ns = Some(now + l);
    }
    commit_transition(
        &mut tx,
        app,
        &f,
        livemode,
        EventType::FlowResumed,
        json!({}),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// `POST /v1/flows/{id}/rate {rate}` — a lower rate is always allowed; a higher one needs the
/// payer's authority or a mandate with headroom; a payee portal can never raise it.
pub async fn set_rate(app: &App, actor: &Actor, fid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Money, "flows")?;
    let fid = parse_id(IdKind::Flow, fid)?;
    if body.get("effective_at").is_some_and(|v| !v.is_null()) {
        return Err(EverPayError::invalid(
            "effective_at",
            "future-dated rate changes use the `scheduled` rate model; a rate change here takes effect now",
        ));
    }
    let spec: RateSpec = serde_json::from_value(
        body.get("rate")
            .cloned()
            .ok_or_else(|| EverPayError::invalid("rate", "required"))?,
    )
    .map_err(|e| EverPayError::invalid("rate", e.to_string()))?;
    let new = Rate::parse(&spec)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    load(&mut tx, actor, fid).await?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    if f.is_closed() {
        return Err(EverPayError::conflict("flow_closed", "the flow is closed"));
    }
    if new.currency() != f.currency()? {
        return Err(EverPayError::invalid(
            "rate.currency",
            "one currency per flow",
        ));
    }
    let old = f.rate()?;
    let raising = new.num() * i128::from(old.den()) > old.num() * i128::from(new.den());
    if raising {
        if matches!(&actor.cred, crate::actor::Credential::Portal { party_kind, .. } if party_kind == "payee")
        {
            return Err(EverPayError::Forbidden(
                "a payee can never raise their own rate".into(),
            ));
        }
        let now = app.now_for(f.test_clock_id).await?.ns();
        crate::mandates::enforce_rate(&mut tx, actor, &f, &new, now).await?;
    }
    let now = app.now_for(f.test_clock_id).await?.ns();
    let at = f
        .bookable_until()
        .map_or(now, |b| b.min(now))
        .max(f.settled_through_ns);
    book(&mut tx, app, &mut f, at, "rate_change").await?;
    let segs = store::segments(&mut tx, f.id).await?;
    let open_accruing = segs
        .iter()
        .any(|s| s.through_ns.is_none() && s.state == "accruing");
    f.rate_amount = spec.amount.clone();
    f.rate_per = spec.per.clone();
    f.rate_num = i64::try_from(new.num()).map_err(|_| EverPayError::Arithmetic("num"))?;
    f.rate_den = i64::try_from(new.den()).map_err(|_| EverPayError::Arithmetic("den"))?;
    if open_accruing {
        store::boundary(&mut tx, &f, at, &Next::Accruing(new)).await?;
    }
    // a higher rate on a card block can outrun the authorization: end the block now, capture what
    // accrued and authorize the next block at the new rate
    let rotate = raising && f.funding_mode == "reserve" && f.reservation_id.is_some();
    if rotate {
        f.block_through_ns = Some(at);
    }
    let out = commit_transition(&mut tx, app, &f, actor.livemode, EventType::FlowRateChanged, json!({ "previous_rate": { "amount": old.display_per(3_600_000_000_000, 2)?, "per": "hour" } })).await?;
    audit(
        &mut tx,
        app,
        actor,
        "flow.rate",
        Some(("flow", fid)),
        "allowed",
        json!({ "rate": spec.amount, "per": spec.per }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    if rotate {
        // the block_end job scheduled at `at` retries this if the capture is not confirmed now
        if let Err(e) = block_end(app, fid).await {
            tracing::warn!(flow = %fid, error = %e, "rate rotation left to the worker");
        }
        return get(app, actor, &id(IdKind::Flow, fid), false).await;
    }
    Ok(out)
}

/// `POST /v1/flows/{id}/heartbeat` — extends the lease and sets `attended`; a flow paused by an
/// expired lease, a session limit or a failed charge resumes from this heartbeat's arrival.
pub async fn heartbeat(app: &App, actor: &Actor, fid: &str) -> Result<Value> {
    actor.require(Need::Write, "flows")?;
    let fid = parse_id(IdKind::Flow, fid)?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    load(&mut tx, actor, fid).await?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    let Some(lease) = f.lease_ns else {
        return Err(EverPayError::conflict(
            "not_a_heartbeat_flow",
            "this flow's time source is not heartbeat",
        ));
    };
    if f.is_closed() {
        return Err(EverPayError::conflict("flow_closed", "the flow is closed"));
    }
    let now = app.now_for(f.test_clock_id).await?.ns();
    f.lease_until_ns = Some(now + lease);
    f.attended = true;
    let resumable = f.requested == "running"
        && f.status == "paused"
        && matches!(
            f.paused_reason.as_deref(),
            Some("lease_expired" | "max_session" | "underfunded" | "charge_failed")
        );
    store::save_state(&mut tx, &f).await?;
    let f2 = store::get_flow(&mut tx, fid)
        .await?
        .ok_or(EverPayError::NotFound("flow"))?;
    reschedule(&mut tx, app, &f2).await?;
    tx.commit().await.map_err(db_err)?;
    if resumable {
        resume_inner(app, fid, actor.livemode).await?;
    }
    get(app, actor, &id(IdKind::Flow, fid), false).await
}

/// `POST /v1/flows/{id}/close` — the final checkpoint; the last block is captured for exactly what
/// accrued and the rest of the authorization released. Closing a closed flow returns it unchanged.
pub async fn close(app: &App, actor: &Actor, fid: &str) -> Result<Value> {
    actor.require(Need::Money, "flows")?;
    let fid = parse_id(IdKind::Flow, fid)?;
    {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        load(&mut conn, actor, fid).await?;
    }
    close_at(app, fid, None, "requested").await?;
    get(app, actor, &id(IdKind::Flow, fid), false).await
}

async fn close_at(app: &App, fid: Uuid, at: Option<i64>, why: &str) -> Result<()> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    if f.is_closed() {
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    }
    let live = livemode_of(&mut tx, f.account_id).await?;
    let now = app.now_for(f.test_clock_id).await?.ns();
    let t = at.unwrap_or(now).min(now);
    let fin = f
        .bookable_until()
        .map_or(t, |b| b.min(t))
        .max(f.settled_through_ns);
    book(&mut tx, app, &mut f, fin, "close").await?;
    let segs = store::segments(&mut tx, f.id).await?;
    if segs.iter().any(|s| s.from_ns > fin) {
        store::pause_from(&mut tx, &f, fin, "closed").await?;
    }
    store::close_segments(&mut tx, &f, fin).await?;
    f.requested = "closed".into();
    f.status = "closed".into();
    f.paused_reason = None;
    f.closed_at_ns = Some(fin);
    f.block_through_ns = f.block_through_ns.map(|b| b.min(fin));
    commit_transition(
        &mut tx,
        app,
        &f,
        live,
        EventType::FlowClosed,
        json!({ "closed_reason": why }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    if let Err(e) = settle(app, fid, false).await {
        // the flow is closed either way; the worker retries the final capture with the same key
        tracing::warn!(flow = %fid, error = %e, "final capture not confirmed; retrying in the worker");
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        ever_pay_db::schedule(
            &mut conn,
            app.new_id(),
            "block_end",
            &fid.to_string(),
            app.now_for(f.test_clock_id).await?.ns(),
            f.test_clock_id,
            &json!({ "retry": "final_capture" }),
        )
        .await?;
    }
    Ok(())
}

/// Pause a flow for a system reason (payee unavailable, payment method removed).
pub async fn system_pause(app: &App, fid: Uuid, reason: &str) -> Result<()> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    if f.is_closed() || f.status == "paused" {
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    }
    let live = livemode_of(&mut tx, f.account_id).await?;
    let now = app.now_for(f.test_clock_id).await?.ns();
    let at = f
        .bookable_until()
        .map_or(now, |b| b.min(now))
        .max(f.settled_through_ns);
    book(&mut tx, app, &mut f, at, reason).await?;
    store::pause_from(&mut tx, &f, at, reason).await?;
    f.status = "paused".into();
    f.paused_reason = Some(reason.into());
    f.attended = false;
    f.session_started_ns = None;
    commit_transition(&mut tx, app, &f, live, EventType::FlowPaused, json!({})).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

// ── The direct-pipe money path ─────────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
async fn record_charge(
    conn: &mut PgConnection,
    app: &App,
    f: &FlowRow,
    kind: &str,
    amount: i64,
    fee: i64,
    status: &str,
    provider_ref: Option<&str>,
    idem: &str,
    block: (Option<i64>, Option<i64>),
    reservation: Option<Uuid>,
    failure: Option<(&str, Option<&str>)>,
    cost: Option<i64>,
) -> Result<ChargeRow> {
    sqlx::query_as::<_, ChargeRow>(
        "insert into ever_pay_charge (id, account_id, flow_id, payer_id, payee_id, pipe_id, kind, amount_minor, currency, application_fee_minor, rail_cost_minor, rail_cost_paid_by,
           block_from_ns, block_through_ns, reservation_id, payment_method_id, status, rail, provider_ref, failure_code, next_action_url, idempotency_key, succeeded_at, failed_at)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22, case when $17 = 'succeeded' then now() end, case when $17 = 'failed' then now() end)
         on conflict (idempotency_key) do update set status = excluded.status, provider_ref = coalesce(excluded.provider_ref, ever_pay_charge.provider_ref),
           failure_code = excluded.failure_code, rail_cost_minor = coalesce(excluded.rail_cost_minor, ever_pay_charge.rail_cost_minor),
           succeeded_at = excluded.succeeded_at, failed_at = excluded.failed_at
         returning *",
    )
    .bind(app.new_id())
    .bind(f.account_id)
    .bind(f.id)
    .bind(f.payer_id)
    .bind(f.payee_id)
    .bind(f.pipe_id)
    .bind(kind)
    .bind(amount)
    .bind(&f.currency)
    .bind(fee)
    .bind(cost)
    .bind(cost.map(|_| f.rail_cost_payer.clone()))
    .bind(block.0)
    .bind(block.1)
    .bind(reservation)
    .bind(f.payment_method_id)
    .bind(status)
    .bind(&f.funding_rail)
    .bind(provider_ref)
    .bind(failure.map(|x| x.0))
    .bind(failure.and_then(|x| x.1))
    .bind(idem)
    .fetch_one(conn)
    .await
    .map_err(db_err)
}

/// Book a succeeded capture or charge (doc 05 §4.1): the payee's own balance (mirrored), Ever's
/// application fee into the platform balance, the provider's fee as the payee's, and `due` cleared.
/// Returns whether this call booked it (`false`: booked before, so leave the counters alone).
pub async fn book_charge_succeeded(
    conn: &mut PgConnection,
    app: &App,
    c: &ChargeRow,
    amount: i64,
    fee: i64,
    cost: i64,
) -> Result<bool> {
    use ever_pay_ledger::{AccountKind, NewEntry, Posting, hot};
    let shard = c.payer_id.to_string();
    let rail = if c.rail == "stripe" {
        "stripe"
    } else {
        c.rail.as_str()
    };
    let mut postings = vec![
        Posting::debit(
            format!("mirror:{rail}:{}", c.payee_id),
            AccountKind::Memo,
            amount - fee - cost,
        ),
        Posting::debit(
            hot(&format!("rail:{rail}:funds"), &shard),
            AccountKind::Asset,
            fee,
        ),
        Posting::credit(
            format!("due:{}:{}", c.payer_id, c.payee_id),
            AccountKind::Memo,
            amount,
        ),
    ];
    if cost != 0 {
        postings.push(Posting::debit(
            hot(&format!("rail_costs:{rail}:payee"), &shard),
            AccountKind::Memo,
            cost,
        ));
    }
    postings.retain(|p| p.amount_minor != 0);
    if postings.len() < 2 {
        return Ok(true);
    }
    let posted = ever_pay_ledger::post(
        conn,
        &NewEntry {
            id: app.new_id(),
            shard,
            kind: "charge_succeeded".into(),
            reference: Some(format!("charge:{}", c.id)),
            idempotency_key: format!("charge_succeeded:{}", c.id),
            occurred_at_ns: app.now().ns(),
            currency: c.currency.parse()?,
            postings,
            note: None,
            corrects: None,
        },
    )
    .await?;
    if !posted.fresh {
        return Ok(false);
    }
    // the checkpoints this charge paid: those inside its block (all unlinked ones when it has none)
    sqlx::query(
        "update ever_pay_checkpoint set charge_id = $2 where flow_id = $1 and charge_id is null and through_ns <= coalesce($3, through_ns)",
    )
    .bind(c.flow_id)
    .bind(c.id)
    .bind(c.block_through_ns)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(true)
}

/// Where the payer fixes a failed charge when the rail gives no link of its own.
fn fix_url(app: &App, f: &FlowRow) -> String {
    format!(
        "{}/v1/payers/{}/payment_methods/setup_session",
        app.cfg.public_url.trim_end_matches('/'),
        id(IdKind::Payer, f.payer_id)
    )
}

/// Authorize a block starting now (cards) and start accruing on success; on a decline pause with
/// `charge_failed` under the `attended` gate. `adopt` uses an existing authorization instead.
async fn start_block(app: &App, fid: Uuid, adopt: Option<Uuid>, from: Option<i64>) -> Result<()> {
    if !claim(app, fid, Claim::Authorize).await? {
        // a concurrent resume or heartbeat is already authorizing this flow's block
        return Ok(());
    }
    let out = start_block_claimed(app, fid, adopt, from).await;
    unclaim(app, fid, Claim::Authorize).await?;
    out
}

/// `from`: the block's scheduled start (a flow's `starts_at`) when that is already past — the
/// flow accrues from it, not from when the worker got to the job; it also keys the authorization,
/// so a retried start replays the same one.
async fn start_block_claimed(
    app: &App,
    fid: Uuid,
    adopt: Option<Uuid>,
    from: Option<i64>,
) -> Result<()> {
    let (f, payer, payee, pm) = {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        let f = store::get_flow(&mut conn, fid)
            .await?
            .ok_or(EverPayError::NotFound("flow"))?;
        let payer = parties::load_payer(&mut conn, f.account_id, f.payer_id).await?;
        let payee = parties::load_payee(&mut conn, f.account_id, f.payee_id).await?;
        let pm = parties::active_method(&mut conn, f.payer_id, f.payment_method_id).await?;
        (f, payer, payee, pm)
    };
    let now = app.now_for(f.test_clock_id).await?.ns();
    let begin = from
        .filter(|s| *s <= now)
        .unwrap_or(now)
        .max(f.settled_through_ns);
    let outcome = if let Some(rsv) = adopt {
        adopt_existing(app, &f, rsv, begin).await
    } else {
        authorize(app, &f, &payer, &payee, pm.as_ref(), begin).await
    };
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    let live = livemode_of(&mut tx, f.account_id).await?;
    let start = begin.max(f.settled_through_ns);
    match outcome {
        Ok((rsv_id, _)) if f.is_closed() || f.requested != "running" => {
            // closed or paused while the authorization was made: give it back
            tx.commit().await.map_err(db_err)?;
            if adopt.is_none() {
                release_unused(app, &f, rsv_id).await?;
            }
            return Ok(());
        }
        _ if f.is_closed() => {
            tx.commit().await.map_err(db_err)?;
            return Ok(());
        }
        Ok((rsv_id, length)) => {
            if let Some(pm) = &pm {
                parties::mark_first_use(&mut tx, pm.id).await?;
            }
            store::boundary(&mut tx, &f, start, &Next::Accruing(f.rate()?)).await?;
            f.status = "active".into();
            f.paused_reason = None;
            f.funded = true;
            f.attended = true;
            f.reservation_id = Some(rsv_id);
            f.block_from_ns = Some(start);
            f.block_through_ns = Some(start + length);
            f.session_started_ns = Some(start);
            if let Some(l) = f.lease_ns {
                f.lease_until_ns = Some(start + l);
            }
            let ev = EventType::FlowResumed;
            commit_transition(
                &mut tx,
                app,
                &f,
                live,
                ev,
                json!({ "reason": "authorized" }),
            )
            .await?;
        }
        Err(e) => {
            let (code, url) = match &e {
                RailError::NeedsPayer { code, url, .. } => (code.clone(), url.clone()),
                RailError::Declined { code } => (code.clone(), None),
                other => (other.to_string(), None),
            };
            let next_action = url.unwrap_or_else(|| {
                format!(
                    "{}/v1/payers/{}/payment_methods/setup_session",
                    app.cfg.public_url.trim_end_matches('/'),
                    id(IdKind::Payer, f.payer_id)
                )
            });
            let c = record_charge(
                &mut tx,
                app,
                &f,
                "authorize",
                0,
                0,
                "failed",
                None,
                &format!("blk:{}:{}:auth", f.id, start),
                (Some(start), None),
                None,
                Some((&code, Some(&next_action))),
                None,
            )
            .await?;
            emit(
                &mut tx,
                app,
                f.account_id,
                live,
                EventType::ChargeFailed,
                Related {
                    kind: IdKind::Charge,
                    id: c.id,
                },
                &render::charge(&c, live),
                &party_topics(&f),
                None,
            )
            .await?;
            store::boundary(&mut tx, &f, start, &Next::Paused("charge_failed".into())).await?;
            f.status = "paused".into();
            f.paused_reason = Some("charge_failed".into());
            f.funded = false;
            f.attended = false;
            f.session_started_ns = None;
            commit_transition(
                &mut tx,
                app,
                &f,
                live,
                EventType::FlowPaused,
                json!({ "failure": { "code": code, "next_action_url": next_action } }),
            )
            .await?;
        }
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// Ensure the payer is a customer on the payee's account, clone the method, authorize the block.
async fn authorize(
    app: &App,
    f: &FlowRow,
    payer: &parties::PayerRow,
    payee: &parties::PayeeRow,
    pm: Option<&parties::PmRow>,
    from_ns: i64,
) -> std::result::Result<(Uuid, i64), RailError> {
    let pm = pm.ok_or_else(|| RailError::Declined {
        code: "no_payment_method".into(),
    })?;
    let rail = app
        .reg
        .rail(&f.funding_rail)
        .ok_or_else(|| RailError::NotConfigured(f.funding_rail.clone()))?;
    let account = payee
        .provider_account_ref
        .clone()
        .ok_or_else(|| RailError::PayeeUnavailable("payee not connected".into()))?;
    let platform_customer =
        payer
            .platform_customer_ref
            .clone()
            .ok_or_else(|| RailError::Declined {
                code: "no_payment_method".into(),
            })?;
    let customer = ensure_pipe_party(app, f, &account, &platform_customer).await?;
    let clone = rail
        .clone_method(
            &account,
            &platform_customer,
            &pm.rail_ref,
            &customer,
            &format!("clone:{}:{}", f.id, from_ns),
        )
        .await?;
    let outflow = f.outflow().map_err(|e| RailError::Invalid(e.to_string()))?;
    let block = i64::try_from(
        outflow
            .accrue(f.cadence_ns)
            .map_err(|e| RailError::Invalid(e.to_string()))?
            / NANO_PER_MINOR,
    )
    .unwrap_or(0);
    let rate_block =
        i64::try_from(f.rate().and_then(|r| r.accrue(f.cadence_ns)).unwrap_or(0) / NANO_PER_MINOR)
            .unwrap_or(0);
    // a capped flow never holds more than the cap leaves, plus the payer's surcharge on it (the cap
    // is on the rate; the rail's minimum still applies)
    let left = f.cap_minor.map(|c| {
        let l = i128::from((c - f.settled_minor).max(0));
        if rate_block > 0 {
            i64::try_from(
                (l * i128::from(block) + i128::from(rate_block) - 1) / i128::from(rate_block),
            )
            .unwrap_or(i64::MAX)
        } else {
            i64::try_from(l).unwrap_or(i64::MAX)
        }
    });
    let amount = left
        .map_or(block, |l| block.min(l))
        .max(rail.economics(MethodKind::Card).min_amount_minor);
    let fee_ppm = u32::try_from(f.ever_fee_ppm + f.app_fee_ppm).unwrap_or(0);
    let surcharge_block = block - rate_block;
    let surcharge = if block > 0 {
        i64::try_from(
            i128::from(surcharge_block) * i128::from(amount.min(block)) / i128::from(block),
        )
        .unwrap_or(0)
    } else {
        0
    };
    let fee = i64::try_from((i128::from(amount) * i128::from(fee_ppm) + 999_999) / 1_000_000)
        .unwrap_or(0)
        + surcharge;
    let idem = format!("blk:{}:{}:auth", f.id, from_ns);
    let auth = rail
        .authorize(AuthorizeRequest {
            account_ref: account.clone(),
            customer_ref: customer,
            method_ref: clone,
            amount: Money::from_minor(
                amount,
                f.currency()
                    .map_err(|e| RailError::Invalid(e.to_string()))?,
            ),
            application_fee_minor: fee.max(0),
            idempotency_key: idem.clone(),
            description: format!(
                "Time billed through Ever Pay ({})",
                f.reference
                    .clone()
                    .unwrap_or_else(|| id(IdKind::Flow, f.id))
            ),
            // the 3D Secure challenge happens when the card is saved, with the payer present; every
            // block is a merchant-initiated authorization under the saved terms
            first_use: false,
        })
        .await;
    let auth = match auth {
        Ok(a) => a,
        Err(RailError::NeedsPayer {
            code,
            url,
            rail_ref,
        }) => {
            // never leave a second authorization waiting on the card: cancel it, pause, and ask
            // the payer to act (save or re-authenticate the method)
            if let Some(r) = &rail_ref
                && let Err(e) = rail.release(&account, r).await
            {
                tracing::warn!(error = %e, "could not cancel the authorization left waiting");
            }
            return Err(RailError::NeedsPayer {
                code,
                url,
                rail_ref,
            });
        }
        Err(e) => return Err(e),
    };
    let horizon = rail
        .economics(MethodKind::Card)
        .authorization_horizon_ns
        .unwrap_or(4 * 86_400_000_000_000);
    let expires = if auth.expires_at.ns() == i64::MAX {
        from_ns + horizon
    } else {
        auth.expires_at.ns()
    };
    let mut tx = app
        .pool
        .begin()
        .await
        .map_err(|e| RailError::Transient(e.to_string()))?;
    let rsv_id = app.new_id();
    let r = async {
        sqlx::query(
            "insert into ever_pay_reservation (id, account_id, flow_id, payer_id, payee_id, pipe_id, rail, rail_ref, amount_minor, currency, block_from_ns, block_through_ns, expires_at_ns, status, idempotency_key)
             values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,'authorized',$14)",
        )
        .bind(rsv_id)
        .bind(f.account_id)
        .bind(f.id)
        .bind(f.payer_id)
        .bind(f.payee_id)
        .bind(f.pipe_id)
        .bind(&f.funding_rail)
        .bind(&auth.rail_ref)
        .bind(auth.amount_minor)
        .bind(&f.currency)
        .bind(from_ns)
        .bind(from_ns + f.cadence_ns)
        .bind(expires)
        .bind(&idem)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let live = livemode_of(&mut tx, f.account_id).await?;
        let c = record_charge(&mut tx, app, f, "authorize", auth.amount_minor, fee.max(0), "succeeded", Some(&auth.rail_ref), &idem, (Some(from_ns), Some(from_ns + f.cadence_ns)), Some(rsv_id), None, None).await?;
        ever_pay_ledger::hold(&mut tx, app.new_id(), &f.payer_id.to_string(), &format!("due:{}:{}", f.payer_id, f.payee_id), &format!("authorized:{}", f.payer_id), auth.amount_minor, f.currency()?, expires, &format!("hold:{rsv_id}")).await?;
        emit(&mut tx, app, f.account_id, live, EventType::ChargeAuthorized, Related { kind: IdKind::Charge, id: c.id }, &render::charge(&c, live), &party_topics(f), None).await?;
        Ok::<(), EverPayError>(())
    }
    .await;
    r.map_err(|e| RailError::Transient(e.to_string()))?;
    tx.commit()
        .await
        .map_err(|e| RailError::Transient(e.to_string()))?;
    Ok((rsv_id, f.cadence_ns))
}

async fn adopt_existing(
    app: &App,
    f: &FlowRow,
    rsv: Uuid,
    now: i64,
) -> std::result::Result<(Uuid, i64), RailError> {
    let mut conn = app
        .pool
        .acquire()
        .await
        .map_err(|e| RailError::Transient(e.to_string()))?;
    // the integrator's own authorization, in this account, not already funding another flow
    let row = sqlx::query_as::<_, (Uuid, Uuid, Uuid, i64, i64, String)>("select id, payer_id, payee_id, amount_minor, expires_at_ns, status from ever_pay_reservation where id = $1 and account_id = $2 and (flow_id is null or flow_id = $3)")
        .bind(rsv)
        .bind(f.account_id)
        .bind(f.id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(|e| RailError::Transient(e.to_string()))?
        .ok_or_else(|| RailError::Invalid("no such reservation".into()))?;
    if row.1 != f.payer_id || row.2 != f.payee_id || row.5 != "authorized" || row.4 <= now {
        return Err(RailError::Declined {
            code: "reservation_not_usable".into(),
        });
    }
    let outflow = f.outflow().map_err(|e| RailError::Invalid(e.to_string()))?;
    let affordable = outflow
        .ns_affordable(i128::from(row.3) * NANO_PER_MINOR)
        .map_err(|e| RailError::Invalid(e.to_string()))?;
    let length = affordable
        .min(f.cadence_ns)
        .min(row.4 - now - ever_pay_policy_api::AUTH_GRACE_NS.min(row.4 - now - 1));
    sqlx::query("update ever_pay_reservation set flow_id = $2, block_from_ns = $3, block_through_ns = $4 where id = $1")
        .bind(rsv)
        .bind(f.id)
        .bind(now)
        .bind(now + length)
        .execute(&mut *conn)
        .await
        .map_err(|e| RailError::Transient(e.to_string()))?;
    Ok((rsv, length.max(1)))
}

async fn ensure_pipe_party(
    app: &App,
    f: &FlowRow,
    account: &str,
    platform_customer: &str,
) -> std::result::Result<String, RailError> {
    let existing: Option<String> = sqlx::query_scalar("select provider_customer_ref from ever_pay_pipe_party where pipe_id = $1 and payer_id = $2 and payee_id = $3")
        .bind(f.pipe_id)
        .bind(f.payer_id)
        .bind(f.payee_id)
        .fetch_optional(&app.pool)
        .await
        .map_err(|e| RailError::Transient(e.to_string()))?;
    if let Some(c) = existing {
        return Ok(c);
    }
    let rail = app
        .reg
        .rail(&f.funding_rail)
        .ok_or_else(|| RailError::NotConfigured(f.funding_rail.clone()))?;
    let customer = rail
        .ensure_customer_on_account(
            account,
            platform_customer,
            &format!("cus:{}:{}:{}", f.pipe_id, f.payer_id, f.payee_id),
        )
        .await?;
    sqlx::query("insert into ever_pay_pipe_party (id, account_id, pipe_id, payer_id, payee_id, provider_customer_ref) values ($1,$2,$3,$4,$5,$6) on conflict (pipe_id, payer_id, payee_id) do nothing")
        .bind(app.new_id())
        .bind(f.account_id)
        .bind(f.pipe_id)
        .bind(f.payer_id)
        .bind(f.payee_id)
        .bind(&customer)
        .execute(&app.pool)
        .await
        .map_err(|e| RailError::Transient(e.to_string()))?;
    Ok(customer)
}

/// Charge what is due on a flow: capture the block's authorization (cards) or debit the window
/// (bank), book it, and — when `continue_after` — authorize the next block or open the next window.
/// Called at block and window ends and at close.
async fn settle(app: &App, fid: Uuid, continue_after: bool) -> Result<()> {
    if !claim(app, fid, Claim::Settle).await? {
        // another settle is running on this flow; it books, charges and continues
        return Ok(());
    }
    let out = settle_claimed(app, fid, continue_after).await;
    unclaim(app, fid, Claim::Settle).await?;
    out
}

/// The two per-flow claims (migration `20261106000004`).
#[derive(Clone, Copy)]
enum Claim {
    Settle,
    Authorize,
}

/// Take a per-flow claim; a claim older than five minutes (settle) or two (authorize) is stale.
async fn claim(app: &App, fid: Uuid, c: Claim) -> Result<bool> {
    let sql = match c {
        Claim::Settle => {
            "update ever_pay_flow set settling_at = now() where id = $1 and (settling_at is null or settling_at < now() - interval '5 minutes')"
        }
        Claim::Authorize => {
            "update ever_pay_flow set authorizing_at = now() where id = $1 and (authorizing_at is null or authorizing_at < now() - interval '2 minutes')"
        }
    };
    Ok(sqlx::query(sql)
        .bind(fid)
        .execute(&app.pool)
        .await
        .map_err(db_err)?
        .rows_affected()
        == 1)
}

async fn unclaim(app: &App, fid: Uuid, c: Claim) -> Result<()> {
    let sql = match c {
        Claim::Settle => "update ever_pay_flow set settling_at = null where id = $1",
        Claim::Authorize => "update ever_pay_flow set authorizing_at = null where id = $1",
    };
    sqlx::query(sql)
        .bind(fid)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// Ever's fee on a capture that takes `amount` of `due`: in proportion, floored, never the whole
/// amount (a rolled-over `due` keeps the rest of its fee for the charge that collects it).
fn prorated_fee(due_fee: i64, amount: i64, due: i64) -> i64 {
    if due <= 0 || amount <= 0 {
        return 0;
    }
    i64::try_from(i128::from(due_fee.max(0)) * i128::from(amount.min(due)) / i128::from(due))
        .unwrap_or(0)
        .min(amount - 1)
        .max(0)
}

/// Whether a charge with this idempotency key was already recorded as taken (`pending` or
/// `succeeded`): a replayed debit must not come off `due` twice.
async fn already_taken(conn: &mut PgConnection, idem: &str) -> Result<bool> {
    let s: Option<String> = sqlx::query_scalar(
        "select status from ever_pay_charge where idempotency_key = $1 for update",
    )
    .bind(idem)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(matches!(s.as_deref(), Some("pending" | "succeeded")))
}

/// Release an authorization the flow will not use (closed, or a second one raced in).
async fn release_unused(app: &App, f: &FlowRow, rsv_id: Uuid) -> Result<()> {
    let row: Option<(String, String)> =
        sqlx::query_as("select rail_ref, status from ever_pay_reservation where id = $1")
            .bind(rsv_id)
            .fetch_optional(&app.pool)
            .await
            .map_err(db_err)?;
    let Some((rail_ref, status)) = row else {
        return Ok(());
    };
    if status != "authorized" {
        return Ok(());
    }
    let account = {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        parties::load_payee(&mut conn, f.account_id, f.payee_id)
            .await?
            .provider_account_ref
            .unwrap_or_default()
    };
    if let Err(e) = app
        .rail(&f.funding_rail)?
        .release(&account, &rail_ref)
        .await
    {
        tracing::warn!(error = %e, "could not release an unused authorization");
    }
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    sqlx::query("update ever_pay_reservation set status = 'released' where id = $1 and status = 'authorized'")
        .bind(rsv_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    ever_pay_ledger::settle_hold(&mut tx, &format!("hold:{rsv_id}"), 0)
        .await
        .ok();
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

async fn settle_claimed(app: &App, fid: Uuid, continue_after: bool) -> Result<()> {
    let (f, rsv) = {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        let f = store::get_flow(&mut conn, fid)
            .await?
            .ok_or(EverPayError::NotFound("flow"))?;
        let rsv = match f.reservation_id {
            Some(r) => sqlx::query_as::<_, (Uuid, String, i64, String, bool)>("select id, rail_ref, amount_minor, status, decline_next_capture from ever_pay_reservation where id = $1").bind(r).fetch_optional(&mut *conn).await.map_err(db_err)?,
            None => None,
        };
        (f, rsv)
    };
    // A block_end that found its block over, then reached this claim only after another settle
    // (a rate rotation, a racing job) had captured that block and authorized the next: what it
    // came for is done, and settling the block that has just begun would capture it early and
    // authorize a block after it that nobody needs.
    if continue_after && !f.is_closed() {
        let now = app.now_for(f.test_clock_id).await?.ns();
        if f.block_through_ns.is_some_and(|bt| bt > now) {
            return Ok(());
        }
    }
    let rail = app.rail(&f.funding_rail)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let payee = parties::load_payee(&mut conn, f.account_id, f.payee_id).await?;
    drop(conn);
    let account = payee.provider_account_ref.clone().unwrap_or_default();
    let due = f.due_minor;
    let fee = prorated_fee(f.due_fee_minor, due, due);
    let block = (f.block_from_ns, f.block_through_ns);
    let block_key = f.block_from_ns.unwrap_or(f.opened_at_ns);
    let mut failed: Option<String> = None;
    if f.funding_mode == "reserve" {
        if let Some((rsv_id, rail_ref, authorized, status, decline)) =
            rsv.filter(|r| r.3 == "authorized")
        {
            let _ = status;
            let amount = due.min(authorized);
            let fee = prorated_fee(f.due_fee_minor, amount, due);
            let idem = format!("blk:{}:{}", f.id, block_key);
            if amount >= rail.economics(MethodKind::Card).min_amount_minor {
                let outcome = if decline {
                    Err(RailError::Declined {
                        code: "capture_declined".into(),
                    })
                } else {
                    rail.capture(CaptureRequest {
                        account_ref: account.clone(),
                        rail_ref: rail_ref.clone(),
                        amount_minor: amount,
                        application_fee_minor: fee,
                        idempotency_key: idem.clone(),
                    })
                    .await
                };
                // a timeout or an unreadable answer may have captured: keep the authorization and
                // retry with the same idempotency key (the job backs off); only a decline is a failure
                let outcome = match outcome {
                    Err(RailError::Transient(m) | RailError::Invalid(m)) => {
                        return Err(EverPayError::Rail(format!(
                            "capture not confirmed, retrying: {m}"
                        )));
                    }
                    o => o,
                };
                let mut tx = app.pool.begin().await.map_err(db_err)?;
                let live = livemode_of(&mut tx, f.account_id).await?;
                let mut fl = store::lock_flow(&mut tx, fid).await?;
                let still: Option<String> = sqlx::query_scalar(
                    "select status from ever_pay_reservation where id = $1 for update",
                )
                .bind(rsv_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
                if still.as_deref() != Some("authorized") {
                    // captured or given up by an earlier run of this settle
                    tx.commit().await.map_err(db_err)?;
                    return Ok(());
                }
                match outcome {
                    Ok(o) => {
                        let cost = o.rail_cost_minor.unwrap_or_else(|| {
                            rail.economics(MethodKind::Card).fee_on(o.amount_minor)
                        });
                        let c = record_charge(
                            &mut tx,
                            app,
                            &fl,
                            "capture",
                            o.amount_minor,
                            o.application_fee_minor,
                            "succeeded",
                            Some(&o.rail_ref),
                            &idem,
                            block,
                            Some(rsv_id),
                            None,
                            Some(cost),
                        )
                        .await?;
                        let fresh = book_charge_succeeded(
                            &mut tx,
                            app,
                            &c,
                            o.amount_minor,
                            o.application_fee_minor,
                            cost,
                        )
                        .await?;
                        ever_pay_ledger::settle_hold(
                            &mut tx,
                            &format!("hold:{rsv_id}"),
                            o.amount_minor.min(authorized),
                        )
                        .await
                        .ok();
                        sqlx::query("update ever_pay_reservation set captured_minor = $2, status = 'captured' where id = $1").bind(rsv_id).bind(o.amount_minor).execute(&mut *tx).await.map_err(db_err)?;
                        if fresh {
                            fl.due_minor -= o.amount_minor;
                            fl.due_fee_minor = (fl.due_fee_minor - o.application_fee_minor).max(0);
                            fl.charged_minor += o.amount_minor;
                            fl.charged_through_ns = fl
                                .block_through_ns
                                .map(|b| b.min(fl.settled_through_ns))
                                .or(Some(fl.settled_through_ns));
                        }
                        if fl.reservation_id == Some(rsv_id) {
                            fl.reservation_id = None;
                        }
                        store::save_state(&mut tx, &fl).await?;
                        emit(
                            &mut tx,
                            app,
                            fl.account_id,
                            live,
                            EventType::ChargeSucceeded,
                            Related {
                                kind: IdKind::Charge,
                                id: c.id,
                            },
                            &render::charge(&c, live),
                            &party_topics(&fl),
                            None,
                        )
                        .await?;
                    }
                    Err(e) => {
                        let code = match &e {
                            RailError::Declined { code } | RailError::NeedsPayer { code, .. } => {
                                code.clone()
                            }
                            other => other.to_string(),
                        };
                        let c = record_charge(
                            &mut tx,
                            app,
                            &fl,
                            "capture",
                            amount,
                            fee,
                            "failed",
                            Some(&rail_ref),
                            &idem,
                            block,
                            Some(rsv_id),
                            Some((&code, Some(&fix_url(app, &fl)))),
                            None,
                        )
                        .await?;
                        emit(
                            &mut tx,
                            app,
                            fl.account_id,
                            live,
                            EventType::ChargeFailed,
                            Related {
                                kind: IdKind::Charge,
                                id: c.id,
                            },
                            &render::charge(&c, live),
                            &party_topics(&fl),
                            None,
                        )
                        .await?;
                        sqlx::query(
                            "update ever_pay_reservation set status = 'failed' where id = $1",
                        )
                        .bind(rsv_id)
                        .execute(&mut *tx)
                        .await
                        .map_err(db_err)?;
                        ever_pay_ledger::settle_hold(&mut tx, &format!("hold:{rsv_id}"), 0)
                            .await
                            .ok();
                        if fl.reservation_id == Some(rsv_id) {
                            fl.reservation_id = None;
                        }
                        store::save_state(&mut tx, &fl).await?;
                        failed = Some(code);
                    }
                }
                tx.commit().await.map_err(db_err)?;
            } else {
                // nothing worth capturing: release the authorization, the residue rolls to the next charge
                if let Err(e) = rail.release(&account, &rail_ref).await {
                    tracing::warn!(error = %e, "release failed");
                }
                let mut tx = app.pool.begin().await.map_err(db_err)?;
                sqlx::query("update ever_pay_reservation set status = 'released' where id = $1")
                    .bind(rsv_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
                ever_pay_ledger::settle_hold(&mut tx, &format!("hold:{rsv_id}"), 0)
                    .await
                    .ok();
                sqlx::query("update ever_pay_flow set reservation_id = null where id = $1 and reservation_id = $2")
                    .bind(fid)
                    .bind(rsv_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
                tx.commit().await.map_err(db_err)?;
            }
        }
    } else if due >= rail.economics(MethodKind::UsBankAccount).min_amount_minor {
        let idem = format!("win:{}:{}", f.id, block_key);
        let payer = {
            let mut conn = app.pool.acquire().await.map_err(db_err)?;
            parties::load_payer(&mut conn, f.account_id, f.payer_id).await?
        };
        let pm = {
            let mut conn = app.pool.acquire().await.map_err(db_err)?;
            parties::active_method(&mut conn, f.payer_id, f.payment_method_id).await?
        };
        let outcome = match (pm, payer.platform_customer_ref.clone()) {
            (Some(pm), Some(platform)) => {
                let customer = ensure_pipe_party(app, &f, &account, &platform).await;
                match customer {
                    Ok(customer) => match rail
                        .clone_method(
                            &account,
                            &platform,
                            &pm.rail_ref,
                            &customer,
                            &format!("clone:{idem}"),
                        )
                        .await
                    {
                        Ok(clone) => {
                            rail.charge(ChargeRequest {
                                account_ref: account.clone(),
                                customer_ref: customer,
                                method_ref: clone,
                                amount: Money::from_minor(due, f.currency()?),
                                application_fee_minor: fee,
                                idempotency_key: idem.clone(),
                                description: "Time billed through Ever Pay".into(),
                            })
                            .await
                        }
                        Err(e) => Err(e),
                    },
                    Err(e) => Err(e),
                }
            }
            _ => Err(RailError::Declined {
                code: "no_payment_method".into(),
            }),
        };
        let outcome = match outcome {
            Err(RailError::Transient(m) | RailError::Invalid(m)) => {
                return Err(EverPayError::Rail(format!(
                    "debit not confirmed, retrying: {m}"
                )));
            }
            o => o,
        };
        let mut tx = app.pool.begin().await.map_err(db_err)?;
        let live = livemode_of(&mut tx, f.account_id).await?;
        let mut fl = store::lock_flow(&mut tx, fid).await?;
        let replay = already_taken(&mut tx, &idem).await?;
        match outcome {
            Ok(_) if replay => {}
            Ok(o) => {
                let cost = o.rail_cost_minor.unwrap_or_else(|| {
                    rail.economics(MethodKind::UsBankAccount)
                        .fee_on(o.amount_minor)
                });
                let status = if o.settled { "succeeded" } else { "pending" };
                let c = record_charge(
                    &mut tx,
                    app,
                    &fl,
                    "charge",
                    o.amount_minor,
                    o.application_fee_minor,
                    status,
                    Some(&o.rail_ref),
                    &idem,
                    block,
                    None,
                    None,
                    Some(cost),
                )
                .await?;
                fl.due_minor -= o.amount_minor;
                fl.due_fee_minor = (fl.due_fee_minor - o.application_fee_minor).max(0);
                if o.settled {
                    book_charge_succeeded(
                        &mut tx,
                        app,
                        &c,
                        o.amount_minor,
                        o.application_fee_minor,
                        cost,
                    )
                    .await?;
                    fl.charged_minor += o.amount_minor;
                    fl.charged_through_ns = Some(fl.settled_through_ns);
                    emit(
                        &mut tx,
                        app,
                        fl.account_id,
                        live,
                        EventType::ChargeSucceeded,
                        Related {
                            kind: IdKind::Charge,
                            id: c.id,
                        },
                        &render::charge(&c, live),
                        &party_topics(&fl),
                        None,
                    )
                    .await?;
                }
                store::save_state(&mut tx, &fl).await?;
            }
            Err(e) => {
                let code = match &e {
                    RailError::Declined { code } | RailError::NeedsPayer { code, .. } => {
                        code.clone()
                    }
                    other => other.to_string(),
                };
                let c = record_charge(
                    &mut tx,
                    app,
                    &fl,
                    "charge",
                    due,
                    fee,
                    "failed",
                    None,
                    &idem,
                    block,
                    None,
                    Some((&code, Some(&fix_url(app, &fl)))),
                    None,
                )
                .await?;
                emit(
                    &mut tx,
                    app,
                    fl.account_id,
                    live,
                    EventType::ChargeFailed,
                    Related {
                        kind: IdKind::Charge,
                        id: c.id,
                    },
                    &render::charge(&c, live),
                    &party_topics(&fl),
                    None,
                )
                .await?;
                failed = Some(code);
            }
        }
        tx.commit().await.map_err(db_err)?;
    }
    // what next: pause at the block or window end on failure; otherwise continue
    let end = f.block_through_ns.unwrap_or_else(|| app.now().ns());
    if let Some(code) = failed {
        let mut tx = app.pool.begin().await.map_err(db_err)?;
        let mut fl = store::lock_flow(&mut tx, fid).await?;
        if !fl.is_closed() {
            let live = livemode_of(&mut tx, fl.account_id).await?;
            let at = end.max(fl.settled_through_ns);
            store::pause_from(&mut tx, &fl, at, "charge_failed").await?;
            fl.status = "paused".into();
            fl.paused_reason = Some("charge_failed".into());
            fl.funded = false;
            fl.attended = false;
            fl.session_started_ns = None;
            commit_transition(
                &mut tx,
                app,
                &fl,
                live,
                EventType::FlowPaused,
                json!({ "failure": { "code": code } }),
            )
            .await?;
        }
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    }
    if !continue_after {
        return Ok(());
    }
    let (running, mode) = {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        let fl = store::get_flow(&mut conn, fid)
            .await?
            .ok_or(EverPayError::NotFound("flow"))?;
        (
            fl.requested == "running" && fl.status == "active",
            fl.funding_mode.clone(),
        )
    };
    if !running {
        return Ok(());
    }
    if mode == "reserve" {
        next_block(app, fid, end).await
    } else {
        let mut tx = app.pool.begin().await.map_err(db_err)?;
        let mut fl = store::lock_flow(&mut tx, fid).await?;
        fl.block_from_ns = Some(end);
        fl.block_through_ns = Some(end + fl.cadence_ns);
        store::save_state(&mut tx, &fl).await?;
        reschedule(&mut tx, app, &fl).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }
}

/// Authorize the block after `from` (the previous block's end) while the flow keeps running; on a
/// decline the flow pauses **at `from`** — the block end — even though the decline is learned now.
async fn next_block(app: &App, fid: Uuid, from: i64) -> Result<()> {
    if !claim(app, fid, Claim::Authorize).await? {
        return Ok(());
    }
    let out = next_block_claimed(app, fid, from).await;
    unclaim(app, fid, Claim::Authorize).await?;
    out
}

async fn next_block_claimed(app: &App, fid: Uuid, from: i64) -> Result<()> {
    let (f, payer, payee, pm) = {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        let f = store::get_flow(&mut conn, fid)
            .await?
            .ok_or(EverPayError::NotFound("flow"))?;
        let payer = parties::load_payer(&mut conn, f.account_id, f.payer_id).await?;
        let payee = parties::load_payee(&mut conn, f.account_id, f.payee_id).await?;
        let pm = parties::active_method(&mut conn, f.payer_id, f.payment_method_id).await?;
        (f, payer, payee, pm)
    };
    let outcome = authorize(app, &f, &payer, &payee, pm.as_ref(), from).await;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut fl = store::lock_flow(&mut tx, fid).await?;
    let live = livemode_of(&mut tx, fl.account_id).await?;
    if fl.is_closed() || fl.reservation_id.is_some() {
        // closed meanwhile, or a block was authorized by another path: this one is not needed
        tx.commit().await.map_err(db_err)?;
        if let Ok((rsv, _)) = outcome {
            release_unused(app, &fl, rsv).await?;
        }
        return Ok(());
    }
    match outcome {
        Ok((rsv, length)) => {
            fl.reservation_id = Some(rsv);
            fl.block_from_ns = Some(from);
            fl.block_through_ns = Some(from + length);
            fl.funded = true;
            store::save_state(&mut tx, &fl).await?;
            reschedule(&mut tx, app, &fl).await?;
            let f2 = store::get_flow(&mut tx, fid)
                .await?
                .ok_or(EverPayError::NotFound("flow"))?;
            let out = render_flow(&mut tx, app, &f2, live, false).await?;
            // a sync so tickers move their clamp to the new block end
            emit(&mut tx, app, fl.account_id, live, EventType::FlowCheckpointed, Related { kind: IdKind::Flow, id: fid }, &json!({ "flow": id(IdKind::Flow, fid), "block_through": out["next_charge"]["at"] }), &party_topics(&fl), Some(&out["sync"])).await?;
        }
        Err(e) => {
            let code = match &e {
                RailError::Declined { code } | RailError::NeedsPayer { code, .. } => code.clone(),
                other => other.to_string(),
            };
            let c = record_charge(
                &mut tx,
                app,
                &fl,
                "authorize",
                0,
                0,
                "failed",
                None,
                &format!("blk:{}:{}:auth", fl.id, from),
                (Some(from), None),
                None,
                Some((&code, Some(&fix_url(app, &fl)))),
                None,
            )
            .await?;
            emit(
                &mut tx,
                app,
                fl.account_id,
                live,
                EventType::ChargeFailed,
                Related {
                    kind: IdKind::Charge,
                    id: c.id,
                },
                &render::charge(&c, live),
                &party_topics(&fl),
                None,
            )
            .await?;
            let at = from.max(fl.settled_through_ns);
            store::pause_from(&mut tx, &fl, at, "charge_failed").await?;
            fl.status = "paused".into();
            fl.paused_reason = Some("charge_failed".into());
            fl.funded = false;
            fl.attended = false;
            fl.session_started_ns = None;
            commit_transition(
                &mut tx,
                app,
                &fl,
                live,
                EventType::FlowPaused,
                json!({ "failure": { "code": code } }),
            )
            .await?;
        }
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

// ── Jobs ───────────────────────────────────────────────────────────────────────────────────────

/// `block_end`: book through the block end, capture what accrued, authorize the next block.
pub async fn block_end(app: &App, fid: Uuid) -> Result<()> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    let Some(bt) = f.block_through_ns else {
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    };
    let now = app.now_for(f.test_clock_id).await?.ns();
    if now < bt && !f.is_closed() {
        reschedule(&mut tx, app, &f).await?;
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    }
    if !f.is_closed() {
        book(&mut tx, app, &mut f, bt, "block_end").await?;
    }
    tx.commit().await.map_err(db_err)?;
    settle(app, fid, true).await
}

/// `window_end`: book through the window end and debit the window (bank).
pub async fn window_end(app: &App, fid: Uuid) -> Result<()> {
    block_end(app, fid).await
}

/// `flow_start`: a scheduled flow reaches `starts_at`.
pub async fn flow_start(app: &App, fid: Uuid) -> Result<()> {
    let f = {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        store::get_flow(&mut conn, fid)
            .await?
            .ok_or(EverPayError::NotFound("flow"))?
    };
    if f.is_closed() || f.requested != "running" {
        return Ok(());
    }
    if f.funding_mode == "reserve" {
        return start_block(app, fid, None, f.starts_at_ns).await;
    }
    let live = {
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        livemode_of(&mut conn, f.account_id).await?
    };
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    let start = f.starts_at_ns.unwrap_or(f.opened_at_ns);
    store::boundary(
        &mut tx,
        &f,
        start.max(f.settled_through_ns),
        &Next::Accruing(f.rate()?),
    )
    .await?;
    f.status = "active".into();
    f.funded = true;
    f.block_from_ns = Some(start);
    f.block_through_ns = Some(start + f.cadence_ns);
    f.session_started_ns = Some(start);
    commit_transition(
        &mut tx,
        app,
        &f,
        live,
        EventType::FlowResumed,
        json!({ "reason": "starts_at" }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// `flow_stop`: the cap, `ends_at`, the lease or the session limit is reached — at the computed
/// instant, even when the job runs late.
pub async fn flow_stop(app: &App, fid: Uuid) -> Result<()> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let mut f = store::lock_flow(&mut tx, fid).await?;
    let Some((t, reason, closes)) = store::stop_instant(&mut tx, &f).await? else {
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    };
    let now = app.now_for(f.test_clock_id).await?.ns();
    if t > now {
        reschedule(&mut tx, app, &f).await?;
        tx.commit().await.map_err(db_err)?;
        return Ok(());
    }
    if closes {
        tx.commit().await.map_err(db_err)?;
        return close_at(app, fid, Some(t), reason).await;
    }
    let live = livemode_of(&mut tx, f.account_id).await?;
    let at = f
        .bookable_until()
        .map_or(t, |b| b.min(t))
        .max(f.settled_through_ns);
    book(&mut tx, app, &mut f, at, reason).await?;
    store::pause_from(&mut tx, &f, at, reason).await?;
    f.status = "paused".into();
    f.paused_reason = Some(reason.into());
    f.attended = false;
    f.session_started_ns = None;
    commit_transition(&mut tx, app, &f, live, EventType::FlowPaused, json!({})).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}
