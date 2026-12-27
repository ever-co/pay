// SPDX-License-Identifier: Apache-2.0
//! JSON renderers shared by every surface (doc 08 §1–2; `specs/004…/contracts/mvp-surface.md`).
//! Money is a decimal string in major units plus `minor`; rates carry `rate_exact`; fees are
//! amounts per second and per hour — **never a percentage**.

use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use ever_pay_core::{Currency, Id, IdKind, Instant, Money, Rate, Result};
use ever_pay_engine::math::SyncState;
use ever_pay_engine::pg::{CheckpointRow, FlowRow, SegRow};

/// A prefixed id.
#[must_use]
pub fn id(kind: IdKind, u: Uuid) -> String {
    Id(u).display(kind)
}

/// An optional prefixed id.
#[must_use]
pub fn oid(kind: IdKind, u: Option<Uuid>) -> Value {
    u.map_or(Value::Null, |u| Value::String(id(kind, u)))
}

/// `{amount, currency, minor}`.
#[must_use]
pub fn money(minor: i64, currency: Currency) -> Value {
    json!({ "amount": Money::from_minor(minor, currency).to_decimal_string(), "currency": currency.code(), "minor": minor })
}

/// An instant as RFC 3339 with nanoseconds, or null.
#[must_use]
pub fn instant(ns: Option<i64>) -> Value {
    ns.map_or(Value::Null, |n| Value::String(Instant(n).to_rfc3339()))
}

/// A timestamptz as RFC 3339.
#[must_use]
pub fn ts(t: time::OffsetDateTime) -> Value {
    Instant::from_datetime(t).map_or(Value::Null, |i| Value::String(i.to_rfc3339()))
}

/// A rate as the response shape: the request echo plus `rate_exact`.
#[must_use]
pub fn rate(amount: &str, per: &str, r: &Rate) -> Value {
    json!({ "amount": amount, "currency": r.currency().code(), "per": per, "rate_exact": r.exact_json() })
}

/// A fee that is a rate: `per_second` and `per_hour` amounts and the exact rational.
pub fn fee_rate(r: &Rate) -> Result<Value> {
    Ok(json!({
        "per_second": r.display_per(1_000_000_000, 6)?,
        "per_hour": r.display_per(3_600_000_000_000, 2)?,
        "currency": r.currency().code(),
        "rate_exact": r.exact_json(),
    }))
}

/// A cursor list.
#[must_use]
pub fn list(data: Vec<Value>, has_more: bool, next_cursor: Option<String>) -> Value {
    json!({ "object": "list", "data": data, "has_more": has_more, "next_cursor": next_cursor })
}

/// The sync (doc 04 §9) as the wire shape.
#[must_use]
pub fn sync(
    flow_id: Uuid,
    s: &SyncState,
    currency: Currency,
    server_now: Instant,
    paused_reason: Option<&str>,
    closed: bool,
) -> Value {
    json!({
        "flow": id(IdKind::Flow, flow_id),
        "settled": Money::from_minor(s.settled_minor, currency).to_decimal_string(),
        "residue_nano": s.residue_nano.to_string(),
        "rate": s.rate.exact_json(),
        "currency": currency.code(),
        "state": if closed { "closed" } else if s.accruing { "accruing" } else { "paused" },
        "settled_through": Instant(s.settled_through_ns).to_rfc3339(),
        "stops_at": instant(s.stops_at_ns),
        "server_now": server_now.to_rfc3339(),
        "paused_reason": paused_reason,
    })
}

/// A segment.
#[must_use]
pub fn segment(s: &SegRow) -> Value {
    json!({
        "object": "segment",
        "seq": s.seq,
        "from": Instant(s.from_ns).to_rfc3339(),
        "through": instant(s.through_ns),
        "rate_exact": { "num": s.rate_num.to_string(), "den": s.rate_den.to_string() },
        "state": s.state,
        "reason": s.reason,
    })
}

/// A checkpoint.
pub fn checkpoint(c: &CheckpointRow, currency: Currency) -> Value {
    json!({
        "id": id(IdKind::Checkpoint, c.id),
        "object": "checkpoint",
        "flow": id(IdKind::Flow, c.flow_id),
        "seq": c.seq,
        "from": Instant(c.from_ns).to_rfc3339(),
        "through": Instant(c.through_ns).to_rfc3339(),
        "gross": money(c.gross_minor, currency),
        "fees": { "ever": money(c.ever_fee_minor, currency), "application": money(c.app_fee_minor, currency), "surcharge": money(c.surcharge_minor, currency) },
        "net": money(c.net_minor, currency),
        "charge": oid(IdKind::Charge, c.charge_id),
        "ledger_entry": oid(IdKind::LedgerEntry, c.ledger_entry_id),
        "reason": c.reason,
        "created": ts(c.created_at),
    })
}

/// A charge row.
#[derive(Debug, Clone, FromRow)]
#[allow(missing_docs)]
pub struct ChargeRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub flow_id: Option<Uuid>,
    pub payer_id: Uuid,
    pub payee_id: Uuid,
    pub pipe_id: Uuid,
    pub kind: String,
    pub amount_minor: i64,
    pub currency: String,
    pub application_fee_minor: i64,
    pub rail_cost_minor: Option<i64>,
    pub rail_cost_paid_by: Option<String>,
    pub block_from_ns: Option<i64>,
    pub block_through_ns: Option<i64>,
    pub reservation_id: Option<Uuid>,
    pub payment_method_id: Option<Uuid>,
    pub status: String,
    pub rail: String,
    pub provider_ref: Option<String>,
    pub failure_code: Option<String>,
    pub next_action_url: Option<String>,
    pub idempotency_key: String,
    pub created_at: time::OffsetDateTime,
}

/// A charge.
#[must_use]
pub fn charge(c: &ChargeRow, livemode: bool) -> Value {
    let cur: Currency = c.currency.parse().unwrap_or(Currency::Usd);
    json!({
        "id": id(IdKind::Charge, c.id),
        "object": "charge",
        "livemode": livemode,
        "flow": oid(IdKind::Flow, c.flow_id),
        "payer": id(IdKind::Payer, c.payer_id),
        "payee": id(IdKind::Payee, c.payee_id),
        "pipe": id(IdKind::Pipe, c.pipe_id),
        "kind": c.kind,
        "amount": money(c.amount_minor, cur),
        "application_fee": money(c.application_fee_minor, cur),
        "rail_cost": c.rail_cost_minor.map(|m| money(m, cur)),
        "rail_cost_paid_by": c.rail_cost_paid_by,
        "status": c.status,
        "rail": c.rail,
        "provider_ref": c.provider_ref,
        "block": { "from": instant(c.block_from_ns), "through": instant(c.block_through_ns) },
        "reservation": oid(IdKind::Reservation, c.reservation_id),
        "failure": c.failure_code.as_ref().map(|code| json!({ "code": code, "next_action_url": c.next_action_url })),
        "created": ts(c.created_at),
        "metadata": {},
    })
}

/// Everything a flow's rendering needs beyond its row.
#[derive(Debug, Clone)]
pub struct FlowView {
    /// The sync.
    pub sync: SyncState,
    /// Exact accrual through `now`.
    pub accrued_nano: i128,
    /// Now (the flow's clock).
    pub now: Instant,
    /// Segments when expanded.
    pub segments: Option<Vec<SegRow>>,
    /// The rail's quoted processing cost per block or window.
    pub rail_cost: Option<(String, i64, String)>,
}

/// A flow.
pub fn flow(f: &FlowRow, v: &FlowView, livemode: bool) -> Result<Value> {
    let cur = f.currency()?;
    let r = f.rate()?;
    let ever = r.scale_ppm(u32::try_from(f.ever_fee_ppm).unwrap_or(0))?;
    let app = r.scale_ppm(u32::try_from(f.app_fee_ppm).unwrap_or(0))?;
    let sur = r.scale_ppm(u32::try_from(f.surcharge_ppm).unwrap_or(0))?;
    let mut fees = json!({ "ever": fee_rate(&ever)?, "application": Value::Null, "surcharge": Value::Null, "rail": [] });
    if f.app_fee_ppm > 0 {
        let mut a = fee_rate(&app)?;
        a["to"] = json!(f.app_fee_to);
        fees["application"] = a;
    }
    if f.surcharge_ppm > 0 {
        let mut s = fee_rate(&sur)?;
        s["to"] = json!(f.surcharge_to);
        fees["surcharge"] = s;
    }
    if let Some((event, cost, paid_by)) = &v.rail_cost {
        fees["rail"] = json!([{ "event": event, "amount": Money::from_minor(*cost, cur).to_decimal_string(), "currency": cur.code(), "paid_by": paid_by,
            "note": "the provider's processing fee on one full block or window, at its published prices; the actual fee is reported per charge" }]);
    }
    let accrued_minor =
        i64::try_from(v.accrued_nano / ever_pay_core::NANO_PER_MINOR).unwrap_or(i64::MAX);
    let next_charge = if f.is_closed() {
        Value::Null
    } else if f.funding_mode == "reserve" {
        f.block_through_ns.map_or(Value::Null, |bt| {
            let at = next_charge_at(bt, v.sync.stops_at_ns);
            let projected = r.accrue(at - f.settled_through_ns.max(f.block_from_ns.unwrap_or(at))).unwrap_or(0);
            let amount = f.due_minor + i64::try_from(projected / ever_pay_core::NANO_PER_MINOR).unwrap_or(0);
            json!({ "at": Instant(at).to_rfc3339(), "amount": money(amount, cur), "kind": "capture", "reservation": oid(IdKind::Reservation, f.reservation_id), "up_to": true })
        })
    } else {
        f.block_through_ns.map_or(Value::Null, |bt| json!({ "at": Instant(next_charge_at(bt, v.sync.stops_at_ns)).to_rfc3339(), "amount": money(f.due_minor, cur), "kind": "charge", "up_to": true }))
    };
    let mut out = json!({
        "id": id(IdKind::Flow, f.id),
        "object": "flow",
        "livemode": livemode,
        "payer": id(IdKind::Payer, f.payer_id),
        "payee": id(IdKind::Payee, f.payee_id),
        "pipe": id(IdKind::Pipe, f.pipe_id),
        "mandate": oid(IdKind::Mandate, f.mandate_id),
        "status": f.status,
        "paused_reason": f.paused_reason,
        "rate": rate(&f.rate_amount, &f.rate_per, &r),
        "rate_exact": r.exact_json(),
        "time_source": f.time_source,
        "funding": { "mode": f.funding_mode, "rail": f.funding_rail, "cadence": ever_pay_core::Duration(f.cadence_ns).to_iso() },
        "starts_at": instant(f.starts_at_ns),
        "ends_at": instant(f.ends_at_ns),
        "cap": f.cap_minor.map(|c| money(c, cur)),
        "accrued": { "amount": Money::from_minor(accrued_minor, cur).to_decimal_string(), "currency": cur.code(), "as_of": v.now.to_rfc3339() },
        "settled": { "amount": Money::from_minor(f.settled_minor, cur).to_decimal_string(), "currency": cur.code(), "through": Instant(f.settled_through_ns).to_rfc3339() },
        "charged": { "amount": Money::from_minor(f.charged_minor, cur).to_decimal_string(), "currency": cur.code(), "through": instant(f.charged_through_ns) },
        "next_charge": next_charge,
        "fees": fees,
        "sync": sync(f.id, &v.sync, cur, v.now, f.paused_reason.as_deref(), f.is_closed()),
        "reference": f.reference,
        "metadata": f.metadata,
        "test_clock": oid(IdKind::TestClock, f.test_clock_id),
        "created": ts(f.created_at),
        "opened_at": Instant(f.opened_at_ns).to_rfc3339(),
        "closed_at": instant(f.closed_at_ns),
    });
    if let Some(segs) = &v.segments {
        out["segments"] = Value::Array(segs.iter().map(segment).collect());
    }
    Ok(out)
}

/// When the next charge happens: at the end of the block it is reserved for, or sooner when the
/// flow stops first — its cap reached or its `ends_at` passed, both folded into the sync's
/// `stops_at` — because the capture happens at the stop, for what accrued until then. The same
/// clamp [`ever_pay_engine::math::earned_at`] puts on accrual.
fn next_charge_at(block_through_ns: i64, stops_at_ns: Option<i64>) -> i64 {
    stops_at_ns.map_or(block_through_ns, |stop| stop.min(block_through_ns))
}

#[cfg(test)]
mod tests {
    use super::next_charge_at;

    /// A 1-hour flow capped at its rate's hour, reserved in a 2 h 20 m block, was shown as "up to
    /// $114.29 at 17:02Z" while it stopped and captured $49.00 at 15:42Z.
    /// The projection ends where the flow stops.
    #[test]
    fn the_next_charge_is_at_the_stop_when_the_flow_stops_before_its_block_ends() {
        let block_through = 1_000_000;
        assert_eq!(next_charge_at(block_through, Some(400_000)), 400_000);
        assert_eq!(
            next_charge_at(block_through, Some(2_000_000)),
            block_through
        );
        assert_eq!(next_charge_at(block_through, None), block_through);
    }
}
