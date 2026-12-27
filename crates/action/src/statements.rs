// SPDX-License-Identifier: Apache-2.0
//! Statements: a period view over checkpoints and charges (doc 05 §8). A payee's statement
//! shows time and money by flow — hours, gross, Ever's and the platform's fees, net, charged; a
//! payer's shows what they were charged by payee and by instrument, which is the per-payee annual
//! statement a `stripe_direct` payer needs for their own information returns (spec 005 FR-057).
//! `window` is a calendar month (`2026-10`) or a year (`2026`), in UTC.

use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use ever_pay_core::{Currency, EverPayError, IdKind, Instant, Result};
use ever_pay_db::db_err;

use crate::actor::{Actor, Need};
use crate::render::{id, money};
use crate::{App, parse_id};

/// `[start, end)` in nanoseconds for `YYYY` or `YYYY-MM`.
pub fn window_bounds(window: &str) -> Result<(i64, i64)> {
    let bad = || EverPayError::invalid("window", "a year (2026) or a month (2026-10)");
    let (y, m) = match window.split_once('-') {
        Some((y, m)) => (
            y.parse::<i32>().map_err(|_| bad())?,
            Some(m.parse::<u8>().map_err(|_| bad())?),
        ),
        None => (window.parse::<i32>().map_err(|_| bad())?, None),
    };
    let month = |mm: u8| time::Month::try_from(mm).map_err(|_| bad());
    let start = time::Date::from_calendar_date(y, month(m.unwrap_or(1))?, 1).map_err(|_| bad())?;
    let end = match m {
        Some(12) | None => {
            time::Date::from_calendar_date(y + 1, time::Month::January, 1).map_err(|_| bad())?
        }
        Some(mm) => time::Date::from_calendar_date(y, month(mm + 1)?, 1).map_err(|_| bad())?,
    };
    let ns = |d: time::Date| Instant::from_datetime(d.midnight().assume_utc()).map(Instant::ns);
    Ok((ns(start)?, ns(end)?))
}

/// `GET /v1/payees/{id}/statements?window=`.
pub async fn payee_statement(app: &App, actor: &Actor, pid: &str, window: &str) -> Result<Value> {
    actor.require(Need::Read, "payees")?;
    let payee = parse_id(IdKind::Payee, pid)?;
    actor.require_party("payee", payee)?;
    let (start, end) = window_bounds(window)?;
    let rows = sqlx::query(
        "select f.id as flow, f.payer_id, f.reference, f.rate_amount, f.rate_per,
                coalesce(sum(c.gross_minor),0)::bigint as gross, coalesce(sum(c.ever_fee_minor),0)::bigint as ever,
                coalesce(sum(c.app_fee_minor),0)::bigint as app, coalesce(sum(c.surcharge_minor),0)::bigint as surcharge,
                coalesce(sum(c.net_minor),0)::bigint as net
         from ever_pay_flow f join ever_pay_checkpoint c on c.flow_id = f.id
         where f.payee_id = $1 and f.account_id = $2 and c.through_ns > $3 and c.through_ns <= $4
         group by f.id order by f.id",
    )
    .bind(payee)
    .bind(actor.account_id)
    .bind(start)
    .bind(end)
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    let cur = Currency::Usd;
    let mut lines = vec![];
    let (mut g, mut c, mut a, mut n, mut secs_total) = (0_i64, 0_i64, 0_i64, 0_i64, 0_i64);
    for r in &rows {
        let flow: Uuid = r.try_get("flow").map_err(db_err)?;
        let secs: i64 = sqlx::query_scalar(
            "select coalesce(sum(greatest(0, least(coalesce(through_ns, $3), $3) - greatest(from_ns, $2))),0)::bigint / 1000000000
             from ever_pay_segment where flow_id = $1 and state = 'accruing'",
        )
        .bind(flow)
        .bind(start)
        .bind(end.min(app.now().ns()))
        .fetch_one(&app.pool)
        .await
        .map_err(db_err)?;
        let gross: i64 = r.try_get("gross").map_err(db_err)?;
        let ever: i64 = r.try_get("ever").map_err(db_err)?;
        let appf: i64 = r.try_get("app").map_err(db_err)?;
        let net: i64 = r.try_get("net").map_err(db_err)?;
        g += gross;
        c += ever;
        a += appf;
        n += net;
        secs_total += secs;
        lines.push(json!({
            "flow": id(IdKind::Flow, flow),
            "payer": id(IdKind::Payer, r.try_get("payer_id").map_err(db_err)?),
            "reference": r.try_get::<Option<String>, _>("reference").map_err(db_err)?,
            "rate": { "amount": r.try_get::<String, _>("rate_amount").map_err(db_err)?, "per": r.try_get::<String, _>("rate_per").map_err(db_err)? },
            "time": { "seconds": secs, "hours": format!("{}.{:02}", secs / 3600, (secs % 3600) * 100 / 3600) },
            "gross": money(gross, cur),
            "fees": { "ever": money(ever, cur), "application": money(appf, cur) },
            "net": money(net, cur),
        }));
    }
    let charged: i64 = sqlx::query_scalar(
        "select coalesce(sum(case when kind = 'refund' then -amount_minor else amount_minor end),0)::bigint from ever_pay_charge
         where payee_id = $1 and status = 'succeeded' and kind in ('capture','charge','refund') and succeeded_at >= $2 and succeeded_at < $3",
    )
    .bind(payee)
    .bind(Instant(start).to_datetime()?)
    .bind(Instant(end).to_datetime()?)
    .fetch_one(&app.pool)
    .await
    .map_err(db_err)?;
    Ok(json!({
        "object": "statement",
        "party": id(IdKind::Payee, payee),
        "party_kind": "payee",
        "window": window,
        "period": { "from": Instant(start).to_rfc3339(), "to": Instant(end).to_rfc3339(), "tz": "UTC" },
        "lines": lines,
        "totals": { "time_seconds": secs_total, "gross": money(g, cur), "fees": { "ever": money(c, cur), "application": money(a, cur) }, "net": money(n, cur), "charged": money(charged, cur) },
        "note": "On stripe_direct every charge was made on your own Stripe account; your Stripe dashboard is the record of what reached your balance and was paid out.",
    }))
}

/// `GET /v1/payers/{id}/statements?window=` — by payee and by instrument.
pub async fn payer_statement(app: &App, actor: &Actor, pid: &str, window: &str) -> Result<Value> {
    actor.require(Need::Read, "payers")?;
    let payer = parse_id(IdKind::Payer, pid)?;
    actor.require_party("payer", payer)?;
    let (start, end) = window_bounds(window)?;
    let rows = sqlx::query(
        "select c.payee_id, p.name as payee_name, coalesce(pm.kind, 'card') as instrument,
                coalesce(sum(case when c.kind = 'refund' then -c.amount_minor else c.amount_minor end),0)::bigint as charged,
                count(*) filter (where c.kind <> 'refund') as charges
         from ever_pay_charge c join ever_pay_payee p on p.id = c.payee_id left join ever_pay_payment_method pm on pm.id = c.payment_method_id
         where c.payer_id = $1 and c.account_id = $2 and c.status = 'succeeded' and c.kind in ('capture','charge','refund') and c.succeeded_at >= $3 and c.succeeded_at < $4
         group by c.payee_id, p.name, coalesce(pm.kind, 'card') order by p.name",
    )
    .bind(payer)
    .bind(actor.account_id)
    .bind(Instant(start).to_datetime()?)
    .bind(Instant(end).to_datetime()?)
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    let cur = Currency::Usd;
    let mut lines = vec![];
    let mut total = 0_i64;
    for r in &rows {
        let charged: i64 = r.try_get("charged").map_err(db_err)?;
        total += charged;
        lines.push(json!({
            "payee": id(IdKind::Payee, r.try_get("payee_id").map_err(db_err)?),
            "payee_name": r.try_get::<String, _>("payee_name").map_err(db_err)?,
            "instrument": r.try_get::<String, _>("instrument").map_err(db_err)?,
            "charges": r.try_get::<i64, _>("charges").map_err(db_err)?,
            "charged": money(charged, cur),
        }));
    }
    Ok(json!({
        "object": "statement",
        "party": id(IdKind::Payer, payer),
        "party_kind": "payer",
        "window": window,
        "period": { "from": Instant(start).to_rfc3339(), "to": Instant(end).to_rfc3339(), "tz": "UTC" },
        "lines": lines,
        "totals": { "charged": money(total, cur) },
        "note": "Per payee and per instrument: card charges are reported by the payee's provider; for the rest you may have your own information-return duties.",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows() -> Result<()> {
        let (a, b) = window_bounds("2026-10")?;
        assert_eq!(Instant(a).to_rfc3339(), "2026-10-01T00:00:00.000000000Z");
        assert_eq!(Instant(b).to_rfc3339(), "2026-11-01T00:00:00.000000000Z");
        let (_, b) = window_bounds("2026-12")?;
        assert_eq!(Instant(b).to_rfc3339(), "2027-01-01T00:00:00.000000000Z");
        let (a, b) = window_bounds("2026")?;
        assert_eq!(
            (
                Instant(a).to_rfc3339().as_str(),
                Instant(b).to_rfc3339().as_str()
            ),
            (
                "2026-01-01T00:00:00.000000000Z",
                "2027-01-01T00:00:00.000000000Z"
            )
        );
        assert!(window_bounds("Oct").is_err());
        Ok(())
    }
}
