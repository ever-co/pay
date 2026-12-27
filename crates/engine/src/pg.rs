// SPDX-License-Identifier: Apache-2.0
//! `engine::pg` — the flow and segment store and the transitions, inside the caller's transaction
//! (doc 03 §2.2, spec 002 FR-011). The caller locks the flow row (`lock_flow`), applies boundaries
//! and checkpoints, writes its outbox events and commits once: a domain change, its ledger entry
//! and its outbox event commit together or not at all.

use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use ever_pay_core::{Currency, EverPayError, NANO_PER_MINOR, Rate, Result};
use ever_pay_db::db_err;
use ever_pay_ledger::{AccountKind, NewEntry, Posting, hot};

use crate::math::{self, FeeResidues, Seg, SyncState};

/// A flow row (doc 14 §4, as built).
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct FlowRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub payer_id: Uuid,
    pub payee_id: Uuid,
    pub pipe_id: Uuid,
    pub pipe_settings: Value,
    pub mandate_id: Option<Uuid>,
    pub currency: String,
    pub requested: String,
    pub status: String,
    pub paused_reason: Option<String>,
    pub funded: bool,
    pub attended: bool,
    pub time_source: Value,
    pub lease_ns: Option<i64>,
    pub lease_until_ns: Option<i64>,
    pub session_started_ns: Option<i64>,
    pub max_session_ns: i64,
    pub starts_at_ns: Option<i64>,
    pub ends_at_ns: Option<i64>,
    pub cap_minor: Option<i64>,
    pub rate_amount: String,
    pub rate_per: String,
    pub rate_num: i64,
    pub rate_den: i64,
    pub settled_through_ns: i64,
    pub settled_minor: i64,
    pub residue: i64,
    pub ever_fee_ppm: i32,
    pub app_fee_ppm: i32,
    pub app_fee_to: Option<String>,
    pub app_fee_rate: Option<Value>,
    pub surcharge_ppm: i32,
    pub surcharge_to: Option<String>,
    pub surcharge_rate: Option<Value>,
    pub fee_residue_payee: i64,
    pub fee_residue_app: i64,
    pub fee_residue_surcharge: i64,
    pub rail_cost_payer: String,
    pub funding_rail: String,
    pub funding_mode: String,
    pub cadence_ns: i64,
    pub block_from_ns: Option<i64>,
    pub block_through_ns: Option<i64>,
    pub reservation_id: Option<Uuid>,
    pub payment_method_id: Option<Uuid>,
    pub due_minor: i64,
    pub due_fee_minor: i64,
    pub charged_minor: i64,
    pub charged_through_ns: Option<i64>,
    pub reference: Option<String>,
    pub metadata: Value,
    pub test_clock_id: Option<Uuid>,
    pub opened_at_ns: i64,
    pub closed_at_ns: Option<i64>,
    pub created_at: time::OffsetDateTime,
    pub version: i64,
}

/// A segment row.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct SegRow {
    pub flow_id: Uuid,
    pub seq: i32,
    pub from_ns: i64,
    pub through_ns: Option<i64>,
    pub rate_num: i64,
    pub rate_den: i64,
    pub state: String,
    pub reason: Option<String>,
}

/// A checkpoint row.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct CheckpointRow {
    pub id: Uuid,
    pub flow_id: Uuid,
    pub seq: i32,
    pub from_ns: i64,
    pub through_ns: i64,
    pub gross_minor: i64,
    pub ever_fee_minor: i64,
    pub app_fee_minor: i64,
    pub surcharge_minor: i64,
    pub net_minor: i64,
    pub charge_id: Option<Uuid>,
    pub ledger_entry_id: Option<Uuid>,
    pub reason: String,
    pub created_at: time::OffsetDateTime,
}

/// What the next segment is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Accrue at this rate.
    Accruing(Rate),
    /// Paused for a reason.
    Paused(String),
}

impl FlowRow {
    /// The flow's currency.
    pub fn currency(&self) -> Result<Currency> {
        self.currency.parse()
    }

    /// The flow's current rate.
    pub fn rate(&self) -> Result<Rate> {
        Rate::from_parts(
            i128::from(self.rate_num),
            u64::try_from(self.rate_den).map_err(|_| EverPayError::Arithmetic("den"))?,
            self.currency()?,
        )
    }

    /// The payer's total outflow: rate + surcharge.
    pub fn outflow(&self) -> Result<Rate> {
        let r = self.rate()?;
        let s = r.scale_ppm(u32::try_from(self.surcharge_ppm).unwrap_or(0))?;
        r.checked_add(&s)
    }

    /// The most a checkpoint may book through: the end of the authorized block on `reserve`
    /// (accrual past an unauthorized instant is never booked), else unbounded.
    #[must_use]
    pub fn bookable_until(&self) -> Option<i64> {
        if self.funding_mode == "reserve" {
            self.block_through_ns
        } else {
            None
        }
    }

    /// Whether the flow is closed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.status == "closed"
    }
}

impl SegRow {
    /// To the pure-math segment.
    pub fn to_seg(&self, currency: Currency) -> Result<Seg> {
        Ok(Seg {
            from_ns: self.from_ns,
            through_ns: self.through_ns,
            rate: Rate::from_parts(
                i128::from(self.rate_num),
                u64::try_from(self.rate_den).map_err(|_| EverPayError::Arithmetic("den"))?,
                currency,
            )?,
            accruing: self.state == "accruing",
        })
    }
}

/// Load a flow (no lock).
pub async fn get_flow(conn: &mut PgConnection, id: Uuid) -> Result<Option<FlowRow>> {
    sqlx::query_as::<_, FlowRow>("select * from ever_pay_flow where id = $1")
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(db_err)
}

/// Lock a flow row for a transition (`SELECT … FOR UPDATE`).
pub async fn lock_flow(conn: &mut PgConnection, id: Uuid) -> Result<FlowRow> {
    sqlx::query_as::<_, FlowRow>("select * from ever_pay_flow where id = $1 for update")
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("flow"))
}

/// The flow's segments in order.
pub async fn segments(conn: &mut PgConnection, flow_id: Uuid) -> Result<Vec<SegRow>> {
    sqlx::query_as::<_, SegRow>("select * from ever_pay_segment where flow_id = $1 order by seq")
        .bind(flow_id)
        .fetch_all(conn)
        .await
        .map_err(db_err)
}

/// Exact accrual of a flow through `t`.
pub async fn accrued(conn: &mut PgConnection, flow: &FlowRow, t_ns: i64) -> Result<i128> {
    let c = flow.currency()?;
    let segs: Vec<Seg> = segments(conn, flow.id)
        .await?
        .iter()
        .map(|s| s.to_seg(c))
        .collect::<Result<_>>()?;
    math::accrue(&segs, t_ns)
}

/// Insert a new flow and its first segment.
pub async fn insert_segment(
    conn: &mut PgConnection,
    flow_id: Uuid,
    seq: i32,
    from_ns: i64,
    next: &Next,
    fallback_rate: &Rate,
) -> Result<()> {
    let (rate, state, reason) = match next {
        Next::Accruing(r) => (*r, "accruing", None),
        Next::Paused(reason) => (*fallback_rate, "paused", Some(reason.clone())),
    };
    sqlx::query("insert into ever_pay_segment (flow_id, seq, from_ns, rate_num, rate_den, state, reason) values ($1,$2,$3,$4,$5,$6,$7)")
        .bind(flow_id)
        .bind(seq)
        .bind(from_ns)
        .bind(i64::try_from(rate.num()).map_err(|_| EverPayError::Arithmetic("num"))?)
        .bind(i64::try_from(rate.den()).map_err(|_| EverPayError::Arithmetic("den"))?)
        .bind(state)
        .bind(reason)
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// Apply a boundary at `at_ns` (≥ the open segment's start): close the open segment and open the
/// next. Two transitions at one instant **collapse**: the open segment is rewritten in place, so no
/// zero-length segment is ever stored (doc 04 §4).
pub async fn boundary(
    conn: &mut PgConnection,
    flow: &FlowRow,
    at_ns: i64,
    next: &Next,
) -> Result<()> {
    let segs = segments(conn, flow.id).await?;
    let open = segs
        .iter()
        .find(|s| s.through_ns.is_none())
        .ok_or_else(|| EverPayError::Internal("flow has no open segment".into()))?;
    let rate = flow.rate()?;
    if at_ns < open.from_ns {
        return Err(EverPayError::Internal(
            "a boundary cannot precede the open segment".into(),
        ));
    }
    if at_ns == open.from_ns {
        let (r, state, reason) = match next {
            Next::Accruing(r) => (*r, "accruing", None),
            Next::Paused(reason) => (rate, "paused", Some(reason.clone())),
        };
        sqlx::query("update ever_pay_segment set rate_num = $3, rate_den = $4, state = $5, reason = $6 where flow_id = $1 and seq = $2")
            .bind(flow.id)
            .bind(open.seq)
            .bind(i64::try_from(r.num()).map_err(|_| EverPayError::Arithmetic("num"))?)
            .bind(i64::try_from(r.den()).map_err(|_| EverPayError::Arithmetic("den"))?)
            .bind(state)
            .bind(reason)
            .execute(conn)
            .await
            .map_err(db_err)?;
        return Ok(());
    }
    sqlx::query("update ever_pay_segment set through_ns = $3 where flow_id = $1 and seq = $2")
        .bind(flow.id)
        .bind(open.seq)
        .bind(at_ns)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    insert_segment(conn, flow.id, open.seq + 1, at_ns, next, &rate).await
}

/// Close the open segment for good at `at_ns` (a closed flow keeps no open segment).
pub async fn close_segments(conn: &mut PgConnection, flow: &FlowRow, at_ns: i64) -> Result<()> {
    let segs = segments(conn, flow.id).await?;
    let Some(open) = segs.iter().find(|s| s.through_ns.is_none()) else {
        return Ok(());
    };
    if at_ns <= open.from_ns {
        // zero-length tail: it accrued nothing, so it is removed rather than stored
        sqlx::query("delete from ever_pay_segment where flow_id = $1 and seq = $2")
            .bind(flow.id)
            .bind(open.seq)
            .execute(conn)
            .await
            .map_err(db_err)?;
        return Ok(());
    }
    sqlx::query("update ever_pay_segment set through_ns = $3 where flow_id = $1 and seq = $2")
        .bind(flow.id)
        .bind(open.seq)
        .bind(at_ns)
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// Rewrite history after `at_ns` as paused for `reason` — the direct pipe's "pause at the block end
/// even though the decline is learned later" (spec 002 US3.5). Only engine segments change; no
/// ledger entry exists past `at_ns` because checkpoints never book past [`FlowRow::bookable_until`].
pub async fn pause_from(
    conn: &mut PgConnection,
    flow: &FlowRow,
    at_ns: i64,
    reason: &str,
) -> Result<()> {
    if flow.settled_through_ns > at_ns {
        return Err(EverPayError::Internal(
            "cannot rewrite booked history".into(),
        ));
    }
    let rate = flow.rate()?;
    let segs = segments(conn, flow.id).await?;
    let mut last_seq = 0;
    for s in &segs {
        if s.from_ns >= at_ns {
            sqlx::query("delete from ever_pay_segment where flow_id = $1 and seq = $2")
                .bind(flow.id)
                .bind(s.seq)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
        } else {
            last_seq = last_seq.max(s.seq);
            if s.through_ns.is_none_or(|th| th > at_ns) {
                sqlx::query(
                    "update ever_pay_segment set through_ns = $3 where flow_id = $1 and seq = $2",
                )
                .bind(flow.id)
                .bind(s.seq)
                .bind(at_ns)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
            }
        }
    }
    insert_segment(
        conn,
        flow.id,
        last_seq + 1,
        at_ns,
        &Next::Paused(reason.into()),
        &rate,
    )
    .await
}

/// A booked checkpoint and the legs it booked.
#[derive(Debug, Clone)]
pub struct Booked {
    /// The checkpoint row.
    pub checkpoint: CheckpointRow,
    /// The fee legs.
    pub legs: math::FeeLegs,
}

/// Checkpoint a direct-pipe flow through `t` (clamped to what is bookable): book the new cents with
/// the fee legs, post the ledger entry (shard = payer), write the checkpoint row and advance the
/// flow's `settled_through`, residues and `due`. A checkpoint whose post is zero writes no entry and
/// only advances `settled_through`. Returns the booked checkpoint, if any. Mutates `flow` to match.
pub async fn checkpoint(
    conn: &mut PgConnection,
    flow: &mut FlowRow,
    t_ns: i64,
    reason: &str,
    checkpoint_id: Uuid,
    entry_id: Uuid,
) -> Result<Option<Booked>> {
    let t = flow.bookable_until().map_or(t_ns, |b| b.min(t_ns));
    if t <= flow.settled_through_ns {
        return Ok(None);
    }
    let mut total = accrued(conn, flow, t).await?;
    if let Some(cap) = flow.cap_minor {
        // the cap instant is rounded up to a whole nanosecond, so accrual there can pass the cap by
        // a few nanominor (and a late cap job by more): nothing past the cap is ever booked
        total = total.min(i128::from(cap) * NANO_PER_MINOR);
    }
    let c = math::checkpoint(flow.settled_minor, total)?;
    let from = flow.settled_through_ns;
    flow.settled_through_ns = t;
    flow.settled_minor = c.settled_minor;
    flow.residue = c.residue;
    if c.post_minor == 0 {
        sqlx::query("update ever_pay_flow set settled_through_ns = $2, settled_minor = $3, residue = $4 where id = $1")
            .bind(flow.id)
            .bind(t)
            .bind(c.settled_minor)
            .bind(c.residue)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        return Ok(None);
    }
    let legs = math::fee_split(
        c.post_minor,
        u32::try_from(flow.ever_fee_ppm).unwrap_or(0),
        u32::try_from(flow.app_fee_ppm).unwrap_or(0),
        u32::try_from(flow.surcharge_ppm).unwrap_or(0),
        FeeResidues {
            payee: flow.fee_residue_payee,
            app: flow.fee_residue_app,
            surcharge: flow.fee_residue_surcharge,
        },
    )?;
    let currency = flow.currency()?;
    let shard = flow.payer_id.to_string();
    let due_key = format!("due:{}:{}", flow.payer_id, flow.payee_id);
    let mut postings = vec![
        Posting::debit(
            due_key,
            AccountKind::Memo,
            c.post_minor + legs.surcharge_minor,
        ),
        Posting::credit(
            format!("earned:{}", flow.payee_id),
            AccountKind::Memo,
            legs.payee_minor,
        ),
    ];
    if legs.ever_minor > 0 {
        postings.push(Posting::credit(
            hot("fees:ever", &shard),
            AccountKind::Revenue,
            legs.ever_minor,
        ));
    }
    if legs.app_minor > 0 {
        postings.push(Posting::credit(
            format!(
                "fees:app:{}",
                flow.app_fee_to.as_deref().unwrap_or("platform")
            ),
            AccountKind::Liability,
            legs.app_minor,
        ));
    }
    if legs.surcharge_minor > 0 {
        postings.push(Posting::credit(
            format!(
                "fees:app:{}",
                flow.surcharge_to.as_deref().unwrap_or("platform")
            ),
            AccountKind::Liability,
            legs.surcharge_minor,
        ));
    }
    let posted = ever_pay_ledger::post(
        conn,
        &NewEntry {
            id: entry_id,
            shard,
            kind: "checkpoint".into(),
            reference: Some(format!("flow:{}", flow.id)),
            idempotency_key: format!("chk:{}:{}", flow.id, t),
            occurred_at_ns: t,
            currency,
            postings,
            note: None,
            corrects: None,
        },
    )
    .await?;
    let seq: i32 = sqlx::query_scalar(
        "select coalesce(max(seq), 0) + 1 from ever_pay_checkpoint where flow_id = $1",
    )
    .bind(flow.id)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let row = sqlx::query_as::<_, CheckpointRow>(
        "insert into ever_pay_checkpoint (id, flow_id, seq, from_ns, through_ns, gross_minor, ever_fee_minor, app_fee_minor, surcharge_minor, net_minor, ledger_entry_id, reason)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) returning *",
    )
    .bind(checkpoint_id)
    .bind(flow.id)
    .bind(seq)
    .bind(from)
    .bind(t)
    .bind(c.post_minor)
    .bind(legs.ever_minor)
    .bind(legs.app_minor)
    .bind(legs.surcharge_minor)
    .bind(legs.payee_minor)
    .bind(posted.id)
    .bind(reason)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    flow.fee_residue_payee = legs.residues.payee;
    flow.fee_residue_app = legs.residues.app;
    flow.fee_residue_surcharge = legs.residues.surcharge;
    flow.due_minor += c.post_minor + legs.surcharge_minor;
    flow.due_fee_minor += legs.ever_minor + legs.app_minor + legs.surcharge_minor;
    sqlx::query(
        "update ever_pay_flow set settled_through_ns = $2, settled_minor = $3, residue = $4, fee_residue_payee = $5, fee_residue_app = $6,
           fee_residue_surcharge = $7, due_minor = $8, due_fee_minor = $9 where id = $1",
    )
    .bind(flow.id)
    .bind(t)
    .bind(c.settled_minor)
    .bind(c.residue)
    .bind(flow.fee_residue_payee)
    .bind(flow.fee_residue_app)
    .bind(flow.fee_residue_surcharge)
    .bind(flow.due_minor)
    .bind(flow.due_fee_minor)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(Some(Booked {
        checkpoint: row,
        legs,
    }))
}

/// Persist the flow's state columns after a transition.
pub async fn save_state(conn: &mut PgConnection, f: &FlowRow) -> Result<()> {
    sqlx::query(
        "update ever_pay_flow set requested = $2, status = $3, paused_reason = $4, funded = $5, attended = $6, lease_until_ns = $7,
           session_started_ns = $8, rate_amount = $9, rate_per = $10, rate_num = $11, rate_den = $12, block_from_ns = $13, block_through_ns = $14,
           reservation_id = $15, charged_minor = $16, charged_through_ns = $17, due_minor = $18, due_fee_minor = $19, closed_at_ns = $20,
           ever_fee_ppm = $21, app_fee_ppm = $22, surcharge_ppm = $23, payment_method_id = $24, version = version + 1
         where id = $1",
    )
    .bind(f.id)
    .bind(&f.requested)
    .bind(&f.status)
    .bind(&f.paused_reason)
    .bind(f.funded)
    .bind(f.attended)
    .bind(f.lease_until_ns)
    .bind(f.session_started_ns)
    .bind(&f.rate_amount)
    .bind(&f.rate_per)
    .bind(f.rate_num)
    .bind(f.rate_den)
    .bind(f.block_from_ns)
    .bind(f.block_through_ns)
    .bind(f.reservation_id)
    .bind(f.charged_minor)
    .bind(f.charged_through_ns)
    .bind(f.due_minor)
    .bind(f.due_fee_minor)
    .bind(f.closed_at_ns)
    .bind(f.ever_fee_ppm)
    .bind(f.app_fee_ppm)
    .bind(f.surcharge_ppm)
    .bind(f.payment_method_id)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// The computed instants that stop a flow if nothing else happens: cap, `ends_at`, lease, session —
/// and, on `reserve`, the end of the authorized block (the client clamps there; the next block's
/// authorization moves it). Returns `(stops_at, reason, closes)`.
pub async fn stop_instant(
    conn: &mut PgConnection,
    flow: &FlowRow,
) -> Result<Option<(i64, &'static str, bool)>> {
    if flow.status != "active" {
        return Ok(None);
    }
    let segs = segments(conn, flow.id).await?;
    let Some(open) = segs.iter().find(|s| s.through_ns.is_none()) else {
        return Ok(None);
    };
    if open.state != "accruing" {
        return Ok(None);
    }
    let mut candidates: Vec<(i64, &'static str, bool)> = vec![];
    if let Some(cap) = flow.cap_minor {
        let before = accrued(conn, flow, open.from_ns).await?;
        if let Some(t) = math::cap_instant(
            open.from_ns,
            before,
            i128::from(cap) * NANO_PER_MINOR,
            &flow.rate()?,
        )? {
            candidates.push((t, "cap_reached", true));
        }
    }
    if let Some(e) = flow.ends_at_ns {
        candidates.push((e, "ends_at", true));
    }
    if let Some(l) = flow.lease_until_ns {
        candidates.push((l, "lease_expired", false));
    }
    if let Some(s) = flow.session_started_ns {
        candidates.push((s + flow.max_session_ns, "max_session", false));
    }
    candidates.sort_by_key(|c| c.0);
    Ok(candidates.first().copied())
}

/// The sync the ticker needs (doc 04 §9), with `stops_at` = the earliest stop instant and, on
/// `reserve`, the block end while the next block is not yet authorized.
pub async fn sync_state(conn: &mut PgConnection, flow: &FlowRow) -> Result<SyncState> {
    let segs = segments(conn, flow.id).await?;
    let open = segs.iter().find(|s| s.through_ns.is_none());
    let accruing = flow.status == "active" && open.is_some_and(|s| s.state == "accruing");
    let rate = if accruing {
        flow.rate()?
    } else {
        Rate::zero(flow.currency()?)
    };
    // the sync is relative to the last checkpoint; if the open segment started later, carry the
    // accrual up to its start so the client only extrapolates the open segment
    let (settled_minor, residue, through) = match open {
        Some(o) if o.from_ns > flow.settled_through_ns => {
            let total = accrued(conn, flow, o.from_ns).await?;
            let m = total / NANO_PER_MINOR;
            (
                i64::try_from(m).map_err(|_| EverPayError::Arithmetic("sync"))?,
                i64::try_from(total - m * NANO_PER_MINOR)
                    .map_err(|_| EverPayError::Arithmetic("sync"))?,
                o.from_ns,
            )
        }
        _ => (flow.settled_minor, flow.residue, flow.settled_through_ns),
    };
    let mut stops = stop_instant(conn, flow).await?.map(|s| s.0);
    if let Some(b) = flow.bookable_until() {
        stops = Some(stops.map_or(b, |s| s.min(b)));
    }
    Ok(SyncState {
        settled_minor,
        residue_nano: residue,
        rate,
        accruing,
        settled_through_ns: through,
        stops_at_ns: if accruing { stops } else { None },
    })
}
