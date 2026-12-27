// SPDX-License-Identifier: Apache-2.0
//! The rail's side: inbound notifications (verified, deduplicated on the provider's event id,
//! replay-safe), refunds, disputes with the evidence pack, reservations adopted by reference, the
//! payee's own balance mirror and the daily mirror check (spec 005 US1, US5–US6; spec 008 FR-082).

use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use ever_pay_core::{Currency, EventType, EverPayError, IdKind, Instant, Result};
use ever_pay_db::db_err;
use ever_pay_rail_api::{Endpoint, Notification, RailError, RailEvent, RefundRequest};

use crate::actor::{Actor, Need, audit};
use crate::events::{Related, emit};
use crate::parties::{self, rail_err};
use crate::render::{self, ChargeRow, id, list, money, ts};
use crate::{App, parse_id};

/// Verify and process one inbound notification from a rail. Duplicate deliveries produce one effect.
pub async fn ingest(
    app: &App,
    rail_id: &str,
    endpoint: Endpoint,
    headers: &[(String, String)],
    body: &[u8],
) -> Result<Value> {
    let rail = app.rail(rail_id)?;
    let n = rail
        .verify_notification(endpoint, headers, body, app.now())
        .map_err(|e| EverPayError::Unauthenticated(format!("notification refused: {e}")))?;
    process(app, rail_id, &n).await
}

/// Process verified facts (also the simulations' entry point — the same path a real rail takes).
pub async fn process(app: &App, rail_id: &str, n: &Notification) -> Result<Value> {
    let fresh = sqlx::query("insert into ever_pay_rail_notification (rail, event_id, facts) values ($1,$2,$3) on conflict do nothing")
        .bind(rail_id)
        .bind(&n.event_id)
        .bind(serde_json::to_value(&n.events).map_err(EverPayError::internal)?)
        .execute(&app.pool)
        .await
        .map_err(db_err)?
        .rows_affected()
        == 1;
    if !fresh {
        // a duplicate only once it was applied: a delivery whose processing failed is retried
        let processed: bool = sqlx::query_scalar("select processed_at is not null from ever_pay_rail_notification where rail = $1 and event_id = $2")
            .bind(rail_id)
            .bind(&n.event_id)
            .fetch_one(&app.pool)
            .await
            .map_err(db_err)?;
        if processed {
            return Ok(json!({ "received": true, "duplicate": true }));
        }
    }
    for e in &n.events {
        if let Err(err) = apply(app, rail_id, e).await {
            tracing::warn!(rail = rail_id, event = %n.event_id, error = %err, "rail event not applied");
            return Err(err);
        }
    }
    sqlx::query("update ever_pay_rail_notification set processed_at = now() where rail = $1 and event_id = $2").bind(rail_id).bind(&n.event_id).execute(&app.pool).await.map_err(db_err)?;
    Ok(json!({ "received": true }))
}

/// The charge a rail's notification is about — only a charge made on that same rail: a sandbox
/// notification can never touch a charge on a real rail.
async fn charge_by_ref(app: &App, rail_id: &str, rail_ref: &str) -> Result<Option<ChargeRow>> {
    sqlx::query_as::<_, ChargeRow>("select * from ever_pay_charge where rail = $1 and provider_ref = $2 and kind in ('capture','charge') order by created_at desc limit 1")
        .bind(rail_id)
        .bind(rail_ref)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)
}

async fn payee_by_account(
    app: &App,
    provider: &str,
    account: &str,
) -> Result<Option<(Uuid, Uuid, bool)>> {
    let r = sqlx::query("select p.id, p.account_id, a.mode = 'live' as live from ever_pay_payee p join ever_pay_account a on a.id = p.account_id where p.connect_provider = $1 and p.provider_account_ref = $2 order by p.connected_at desc nulls last limit 1")
        .bind(provider)
        .bind(account)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?;
    r.map(|r| {
        Ok((
            r.try_get("id").map_err(db_err)?,
            r.try_get("account_id").map_err(db_err)?,
            r.try_get("live").map_err(db_err)?,
        ))
    })
    .transpose()
}

async fn apply(app: &App, rail_id: &str, e: &RailEvent) -> Result<()> {
    let provider = parties::provider_of(rail_id);
    match e {
        RailEvent::ChargeSucceeded {
            rail_ref,
            amount_minor,
            application_fee_minor,
            rail_cost_minor,
            ..
        } => {
            let Some(c) = charge_by_ref(app, rail_id, rail_ref).await? else {
                return Ok(());
            };
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            // the provider sends several events per outcome: act once, on the locked row's state
            let c = lock_charge(&mut tx, c.id).await?;
            if c.status == "succeeded" || c.status == "canceled" {
                tx.commit().await.map_err(db_err)?;
                return Ok(());
            }
            let was = c.status.clone();
            let live = livemode(&mut tx, c.account_id).await?;
            let cost = rail_cost_minor.or(c.rail_cost_minor).unwrap_or(0);
            sqlx::query("update ever_pay_charge set status = 'succeeded', succeeded_at = now(), failure_code = null, rail_cost_minor = $2 where id = $1").bind(c.id).bind(cost).execute(&mut *tx).await.map_err(db_err)?;
            let fresh = crate::flows::book_charge_succeeded(
                &mut tx,
                app,
                &c,
                *amount_minor,
                *application_fee_minor,
                cost,
            )
            .await?;
            if fresh && let Some(f) = c.flow_id {
                // a pending bank debit already took its amount off `due`; a capture recorded as
                // failed did not, so it comes off now
                sqlx::query(
                    "update ever_pay_flow set charged_minor = charged_minor + $2,
                       due_minor = due_minor - case when $4 then $2 else 0 end,
                       due_fee_minor = greatest(0, due_fee_minor - case when $4 then $3 else 0 end)
                     where id = $1",
                )
                .bind(f)
                .bind(amount_minor)
                .bind(application_fee_minor)
                .bind(was == "failed")
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            }
            let c2 = reload(&mut tx, c.id).await?;
            emit(
                &mut tx,
                app,
                c.account_id,
                live,
                EventType::ChargeSucceeded,
                Related {
                    kind: IdKind::Charge,
                    id: c.id,
                },
                &render::charge(&c2, live),
                &topics(&c),
                None,
            )
            .await?;
            tx.commit().await.map_err(db_err)?;
        }
        RailEvent::ChargeFailed { rail_ref, code, .. } => {
            let Some(c) = charge_by_ref(app, rail_id, rail_ref).await? else {
                return Ok(());
            };
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            // `charge.failed` and `payment_intent.payment_failed` both arrive: re-open `due` once
            let c = lock_charge(&mut tx, c.id).await?;
            if c.status == "failed" || c.status == "canceled" {
                tx.commit().await.map_err(db_err)?;
                return Ok(());
            }
            let was = c.status.clone();
            let live = livemode(&mut tx, c.account_id).await?;
            sqlx::query("update ever_pay_charge set status = 'failed', failed_at = now(), failure_code = $2 where id = $1").bind(c.id).bind(code).execute(&mut *tx).await.map_err(db_err)?;
            if was == "succeeded" {
                // a returned bank debit: re-open what the payer owes and reverse Ever's fee (doc 05 §4.1)
                reverse_success(&mut tx, app, &c).await?;
            }
            if let Some(f) = c.flow_id {
                sqlx::query("update ever_pay_flow set due_minor = due_minor + $2, due_fee_minor = due_fee_minor + $3, charged_minor = charged_minor - case when $4 then $2 else 0 end where id = $1")
                    .bind(f)
                    .bind(c.amount_minor)
                    .bind(c.application_fee_minor)
                    .bind(was == "succeeded")
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
            }
            let c2 = reload(&mut tx, c.id).await?;
            emit(
                &mut tx,
                app,
                c.account_id,
                live,
                EventType::ChargeFailed,
                Related {
                    kind: IdKind::Charge,
                    id: c.id,
                },
                &render::charge(&c2, live),
                &topics(&c),
                None,
            )
            .await?;
            tx.commit().await.map_err(db_err)?;
            if let Some(f) = c.flow_id {
                crate::flows::system_pause(app, f, "charge_failed").await?;
            }
        }
        RailEvent::ChargeRefunded {
            rail_ref,
            amount_minor,
            ..
        } => {
            let Some(c) = charge_by_ref(app, rail_id, rail_ref).await? else {
                return Ok(());
            };
            // the provider reports the charge's cumulative refunded total; book only what is not
            // booked yet, under the charge's row lock (the API's own refund books the same way)
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            let already = lock_refunded(&mut tx, c.id).await?;
            let delta = (*amount_minor).min(c.amount_minor) - already;
            if delta > 0 {
                record_refund(
                    &mut tx,
                    app,
                    &c,
                    delta,
                    None,
                    &format!("rail_refund:{rail_ref}:{amount_minor}"),
                )
                .await?;
            }
            tx.commit().await.map_err(db_err)?;
        }
        RailEvent::DisputeOpened {
            charge_rail_ref,
            dispute_ref,
            amount_minor,
            evidence_due,
            ..
        } => {
            let Some(c) = charge_by_ref(app, rail_id, charge_rail_ref).await? else {
                return Ok(());
            };
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            let live = livemode(&mut tx, c.account_id).await?;
            let did = app.new_id();
            let r = sqlx::query("insert into ever_pay_dispute (id, account_id, charge_id, payee_id, provider_ref, amount_minor, currency, status, evidence_due_at) values ($1,$2,$3,$4,$5,$6,$7,'open',$8) on conflict (provider_ref) do nothing")
                .bind(did)
                .bind(c.account_id)
                .bind(c.id)
                .bind(c.payee_id)
                .bind(dispute_ref)
                .bind(amount_minor)
                .bind(&c.currency)
                .bind(evidence_due.and_then(|e| e.to_datetime().ok()))
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            if r.rows_affected() == 1 {
                // the payee is merchant of record: no Ever account is debited (spec 005 US5)
                let d = json!({ "id": id(IdKind::Dispute, did), "object": "dispute", "charge": id(IdKind::Charge, c.id), "payee": id(IdKind::Payee, c.payee_id), "payer": id(IdKind::Payer, c.payer_id), "amount": money(*amount_minor, c.currency.parse().unwrap_or(Currency::Usd)), "evidence_due_at": render::instant(evidence_due.map(Instant::ns)) });
                emit(
                    &mut tx,
                    app,
                    c.account_id,
                    live,
                    EventType::DisputeOpened,
                    Related {
                        kind: IdKind::Dispute,
                        id: did,
                    },
                    &d,
                    &topics(&c),
                    None,
                )
                .await?;
                emit(
                    &mut tx,
                    app,
                    c.account_id,
                    live,
                    EventType::DisputeEvidenceDue,
                    Related {
                        kind: IdKind::Dispute,
                        id: did,
                    },
                    &d,
                    &topics(&c),
                    None,
                )
                .await?;
            }
            tx.commit().await.map_err(db_err)?;
        }
        RailEvent::DisputeClosed {
            dispute_ref,
            outcome,
            ..
        } => {
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            if let Some(r) = sqlx::query("update ever_pay_dispute set status = 'closed', outcome = $2, closed_at = now() where provider_ref = $1 returning id, account_id, payee_id")
                .bind(dispute_ref)
                .bind(outcome)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?
            {
                let did: Uuid = r.try_get("id").map_err(db_err)?;
                let acct: Uuid = r.try_get("account_id").map_err(db_err)?;
                let live = livemode(&mut tx, acct).await?;
                emit(&mut tx, app, acct, live, EventType::DisputeClosed, Related { kind: IdKind::Dispute, id: did }, &json!({ "id": id(IdKind::Dispute, did), "outcome": outcome }), &[], None).await?;
            }
            tx.commit().await.map_err(db_err)?;
        }
        RailEvent::AccountUpdated { account } => {
            let Some((payee, acct, live)) =
                payee_by_account(app, provider, &account.account_ref).await?
            else {
                return Ok(());
            };
            let status = if account.charges_enabled {
                "connected"
            } else {
                "needs_attention"
            };
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            let before: String =
                sqlx::query_scalar("select connect_status from ever_pay_payee where id = $1")
                    .bind(payee)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(db_err)?;
            if before != "disconnected" && before != status {
                sqlx::query("update ever_pay_payee set connect_status = $2, requirements_url = $3 where id = $1").bind(payee).bind(status).bind(&account.requirements_url).execute(&mut *tx).await.map_err(db_err)?;
                let p = parties::load_payee(&mut tx, acct, payee).await?;
                let ev = if account.charges_enabled {
                    EventType::PayeeConnected
                } else {
                    EventType::PayeeRestricted
                };
                emit(
                    &mut tx,
                    app,
                    acct,
                    live,
                    ev,
                    Related {
                        kind: IdKind::Payee,
                        id: payee,
                    },
                    &parties::render_payee(&p, live),
                    &[],
                    None,
                )
                .await?;
            }
            tx.commit().await.map_err(db_err)?;
        }
        RailEvent::AccountDeauthorized { account_ref } => {
            if let Some((payee, acct, live)) = payee_by_account(app, provider, account_ref).await? {
                parties::mark_disconnected(app, acct, live, payee).await?;
            }
        }
        RailEvent::BalanceChanged { account_ref } => {
            if let Some((payee, _, _)) = payee_by_account(app, provider, account_ref).await? {
                refresh_mirror(app, rail_id, payee, true).await?;
            }
        }
        RailEvent::PayoutPaid {
            account_ref,
            payout_ref,
            amount_minor,
            currency,
            arrival,
        } => {
            let Some((payee, acct, live)) = payee_by_account(app, provider, account_ref).await?
            else {
                return Ok(());
            };
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            let pid = app.new_id();
            let r = sqlx::query("insert into ever_pay_payout (id, account_id, payee_id, rail, amount_minor, currency, status, rail_ref, mirrored, arrives_by, paid_at) values ($1,$2,$3,$4,$5,$6,'paid',$7,true,$8, now()) on conflict (rail_ref) do nothing")
                .bind(pid)
                .bind(acct)
                .bind(payee)
                .bind(rail_id)
                .bind(amount_minor)
                .bind(currency.code())
                .bind(payout_ref)
                .bind(arrival.and_then(|a| a.to_datetime().ok()))
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            if r.rows_affected() == 1 {
                use ever_pay_ledger::{AccountKind, NewEntry, Posting};
                ever_pay_ledger::post(
                    &mut tx,
                    &NewEntry {
                        id: app.new_id(),
                        shard: payee.to_string(),
                        kind: "payout_mirrored".into(),
                        reference: Some(format!("payout:{payout_ref}")),
                        idempotency_key: format!("payout_mirrored:{rail_id}:{payout_ref}"),
                        occurred_at_ns: app.now().ns(),
                        currency: *currency,
                        postings: vec![
                            Posting::debit(
                                format!("mirror:{provider}:{payee}:paid_out"),
                                AccountKind::Memo,
                                *amount_minor,
                            ),
                            Posting::credit(
                                format!("mirror:{provider}:{payee}"),
                                AccountKind::Memo,
                                *amount_minor,
                            ),
                        ],
                        note: None,
                        corrects: None,
                    },
                )
                .await?;
                emit(&mut tx, app, acct, live, EventType::PayoutMirrored, Related { kind: IdKind::Payout, id: pid }, &json!({ "id": id(IdKind::Payout, pid), "payee": id(IdKind::Payee, payee), "amount": money(*amount_minor, *currency), "mirrored": true }), &[format!("payee:{}", id(IdKind::Payee, payee))], None).await?;
            }
            tx.commit().await.map_err(db_err)?;
        }
        RailEvent::Ignored => {}
    }
    Ok(())
}

fn topics(c: &ChargeRow) -> Vec<String> {
    let mut t = vec![
        format!("payee:{}", id(IdKind::Payee, c.payee_id)),
        format!("payer:{}", id(IdKind::Payer, c.payer_id)),
    ];
    if let Some(f) = c.flow_id {
        t.push(format!("flow:{}", id(IdKind::Flow, f)));
    }
    t
}

async fn livemode(conn: &mut sqlx::PgConnection, account: Uuid) -> Result<bool> {
    sqlx::query_scalar("select mode = 'live' from ever_pay_account where id = $1")
        .bind(account)
        .fetch_one(conn)
        .await
        .map_err(db_err)
}

async fn reload(conn: &mut sqlx::PgConnection, cid: Uuid) -> Result<ChargeRow> {
    sqlx::query_as::<_, ChargeRow>("select * from ever_pay_charge where id = $1")
        .bind(cid)
        .fetch_one(conn)
        .await
        .map_err(db_err)
}

/// The compensating entry for a charge reversed after it succeeded (a returned debit or a refund):
/// what the payer owes is re-opened (a return) or simply the payee's mirror falls (a refund), and
/// Ever's application fee is reversed.
async fn reverse_success(conn: &mut sqlx::PgConnection, app: &App, c: &ChargeRow) -> Result<()> {
    use ever_pay_ledger::{AccountKind, NewEntry, Posting, hot};
    let shard = c.payer_id.to_string();
    let cost = c.rail_cost_minor.unwrap_or(0);
    let mut postings = vec![
        Posting::debit(
            format!("due:{}:{}", c.payer_id, c.payee_id),
            AccountKind::Memo,
            c.amount_minor,
        ),
        Posting::credit(
            format!("mirror:{}:{}", c.rail, c.payee_id),
            AccountKind::Memo,
            c.amount_minor - c.application_fee_minor - cost,
        ),
        Posting::credit(
            hot(&format!("rail:{}:funds", c.rail), &shard),
            AccountKind::Asset,
            c.application_fee_minor,
        ),
    ];
    if cost != 0 {
        postings.push(Posting::credit(
            hot(&format!("rail_costs:{}:payee", c.rail), &shard),
            AccountKind::Memo,
            cost,
        ));
    }
    postings.retain(|p| p.amount_minor != 0);
    if postings.len() < 2 {
        return Ok(());
    }
    let corrects: Option<Uuid> =
        sqlx::query_scalar("select id from ever_pay_ledger_entry where idempotency_key = $1")
            .bind(format!("charge_succeeded:{}", c.id))
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
    ever_pay_ledger::post(
        conn,
        &NewEntry {
            id: app.new_id(),
            shard,
            kind: "charge_returned".into(),
            reference: Some(format!("charge:{}", c.id)),
            idempotency_key: format!("charge_returned:{}", c.id),
            occurred_at_ns: app.now().ns(),
            currency: c.currency.parse()?,
            postings,
            note: Some("the rail reversed a charge that had succeeded".into()),
            corrects,
        },
    )
    .await?;
    Ok(())
}

async fn lock_charge(conn: &mut sqlx::PgConnection, charge: Uuid) -> Result<ChargeRow> {
    sqlx::query_as::<_, ChargeRow>("select * from ever_pay_charge where id = $1 for update")
        .bind(charge)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)
}

/// Lock the charge row and return what is already refunded on it.
async fn lock_refunded(conn: &mut sqlx::PgConnection, charge: Uuid) -> Result<i64> {
    sqlx::query("select id from ever_pay_charge where id = $1 for update")
        .bind(charge)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    sqlx::query_scalar("select coalesce(sum(amount_minor),0)::bigint from ever_pay_refund where charge_id = $1 and status = 'succeeded'")
        .bind(charge)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)
}

async fn record_refund(
    conn: &mut sqlx::PgConnection,
    app: &App,
    c: &ChargeRow,
    amount: i64,
    rail_ref: Option<&str>,
    idem: &str,
) -> Result<Uuid> {
    use ever_pay_ledger::{AccountKind, NewEntry, Posting, hot};
    let rid = app.new_id();
    sqlx::query("insert into ever_pay_refund (id, account_id, payer_id, charge_id, amount_minor, currency, status, rail_ref, idempotency_key) values ($1,$2,$3,$4,$5,$6,'succeeded',$7,$8)")
        .bind(rid)
        .bind(c.account_id)
        .bind(c.payer_id)
        .bind(c.id)
        .bind(amount)
        .bind(&c.currency)
        .bind(rail_ref)
        .bind(idem)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    // Ever's application fee is refunded in proportion (refund_application_fee); the payee's own
    // balance falls by the rest. The payee bears the provider's fee as merchant.
    let fee_back = i64::try_from(
        i128::from(c.application_fee_minor) * i128::from(amount)
            / i128::from(c.amount_minor.max(1)),
    )
    .unwrap_or(0);
    let shard = c.payer_id.to_string();
    let mut postings = vec![
        Posting::credit(
            format!("mirror:{}:{}", c.rail, c.payee_id),
            AccountKind::Memo,
            amount - fee_back,
        ),
        Posting::credit(
            hot(&format!("rail:{}:funds", c.rail), &shard),
            AccountKind::Asset,
            fee_back,
        ),
        Posting::debit(
            format!("refunded:{}:{}", c.payer_id, c.payee_id),
            AccountKind::Memo,
            amount,
        ),
    ];
    postings.retain(|p| p.amount_minor != 0);
    if postings.len() >= 2 {
        ever_pay_ledger::post(
            conn,
            &NewEntry {
                id: app.new_id(),
                shard,
                kind: "refund".into(),
                reference: Some(format!("charge:{}", c.id)),
                idempotency_key: format!("refund:{rid}"),
                occurred_at_ns: app.now().ns(),
                currency: c.currency.parse()?,
                postings,
                note: None,
                corrects: None,
            },
        )
        .await?;
    }
    sqlx::query(
        "insert into ever_pay_charge (id, account_id, flow_id, payer_id, payee_id, pipe_id, kind, amount_minor, currency, application_fee_minor, status, rail, provider_ref, idempotency_key, succeeded_at)
         values ($1,$2,$3,$4,$5,$6,'refund',$7,$8,$9,'succeeded',$10,$11,$12, now())",
    )
    .bind(app.new_id())
    .bind(c.account_id)
    .bind(c.flow_id)
    .bind(c.payer_id)
    .bind(c.payee_id)
    .bind(c.pipe_id)
    .bind(amount)
    .bind(&c.currency)
    .bind(-fee_back)
    .bind(&c.rail)
    .bind(rail_ref)
    .bind(format!("refund_charge:{rid}"))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let live = livemode(conn, c.account_id).await?;
    let c2 = reload(conn, c.id).await?;
    emit(
        conn,
        app,
        c.account_id,
        live,
        EventType::ChargeRefunded,
        Related {
            kind: IdKind::Charge,
            id: c.id,
        },
        &render::charge(&c2, live),
        &topics(c),
        None,
    )
    .await?;
    Ok(rid)
}

/// `POST /v1/charges/{id}/refund {amount?}` — a refund on the payee's account, reversing Ever's fee.
///
/// `request_key` is the request's `Idempotency-Key`: a request sent again after its first try
/// died mid-way finishes that refund instead of making a second one.
pub async fn refund(
    app: &App,
    actor: &Actor,
    cid: &str,
    body: &Value,
    request_key: Option<&str>,
) -> Result<Value> {
    actor.require(Need::Money, "charges")?;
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
    if !matches!(c.kind.as_str(), "capture" | "charge") || c.status != "succeeded" {
        return Err(EverPayError::conflict(
            "charge_not_refundable",
            "only a succeeded capture or charge can be refunded",
        ));
    }
    // One refund per charge at a time, from reading what is left to booking what moved: two
    // refunds planned from the same total would share a provider key, and the provider would
    // replay the first while the second booked money that never moved. The claim is a column,
    // not a lock held across the rail call (rails never run inside a transaction); it goes stale
    // after five minutes, well past the bounded rail call in `move_and_book`.
    let claim: Option<Claimed> = sqlx::query_as(
        "update ever_pay_charge set refunding_at = now()
             where id = $1 and (refunding_at is null or refunding_at < now() - interval '5 minutes')
             returning refunding_at, refunding_from, refunding_amount, refunding_requested, refunding_key,
               refunding_provider_key",
    )
    .bind(c.id)
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?;
    let Some((claim, from, planned, plan_requested, plan_key, plan_provider_key)) = claim else {
        return Err(EverPayError::conflict(
            "refund_in_progress",
            "another refund on this charge is running; send this one again in a moment",
        ));
    };
    let out = async {
        let requested = requested_minor(&c, body)?;
        let own_plan = plan_key.is_some() && plan_key.as_deref() == request_key;
        // This key's refund was already made on this charge (another request finished its saved
        // plan while it waited to be sent again): hand that refund back, never make a second one.
        // Read under the claim, so a plan finished by another request is seen once it is booked.
        if let Some(key) = request_key {
            let done: Option<(Value, Option<i64>, bool)> = sqlx::query_as(
                "select response, requested_minor, requested_known from ever_pay_refund_result
                 where charge_id = $1 and request_key = $2 and created_at > now() - interval '24 hours'",
            )
            .bind(c.id)
            .bind(key)
            .fetch_optional(&app.pool)
            .await
            .map_err(db_err)?;
            if let Some((response, kept, known)) = done {
                if known {
                    same_request(requested, kept)?;
                }
                if own_plan {
                    // a plan of this key left behind by a claim taken over after it was booked
                    let cleared = match app.pool.acquire().await.map_err(db_err) {
                        Ok(mut conn) => clear_plan(&mut conn, c.id, claim).await,
                        Err(e) => Err(e),
                    };
                    if let Err(e) = cleared {
                        tracing::warn!(error = %e, charge = %c.id, "a booked refund's plan was not cleared; the next refund replays it");
                    }
                }
                return Ok(response);
            }
        }
        // A plan left by a refund that never finished (its process died between the rail call
        // and the booking, or the provider did not confirm it): finish it first, under its own
        // provider key, so the provider replays it if it moved and makes it if it did not, and
        // never makes a second one beside it.
        if let (Some(from), Some(amount)) = (from, planned) {
            let plan = Plan {
                from,
                amount,
                requested: plan_requested,
                // a plan saved before the requested amount and the provider key were recorded:
                // resent under the key it was first sent under, and any amount matches it
                exact: plan_provider_key.is_some(),
                provider_key: plan_provider_key
                    .clone()
                    .unwrap_or_else(|| format!("rf:{}:{from}", c.id)),
                key: plan_key.as_deref(),
            };
            if own_plan && plan.exact {
                same_request(requested, plan_requested)?;
            }
            // the plan stays whatever fails before the provider is called: never a final answer
            let prepared = match prepare(app, &c).await {
                Ok(p) => p,
                Err(e) if e.is_transient_database() => {
                    return Err(refund_pending("a refund on this charge is waiting to be sent"));
                }
                Err(e) => {
                    tracing::error!(error = %e, charge = %c.id, "a saved refund plan cannot be sent");
                    return Err(if own_plan {
                        // its money may have moved on an earlier try: never a final answer
                        refund_pending("this refund is saved but cannot be sent right now")
                    } else {
                        refund_stuck()
                    });
                }
            };
            let finish = move_and_book(app, actor, &c, claim, &plan, &prepared).await;
            if own_plan {
                // this request is the one that left the plan: finishing it is its answer
                return finish.into_answer();
            }
            // Another request's refund: its outcome is that request's answer, never this one's.
            // One rail call per request keeps every answer inside the 60 s bound, so this request
            // is sent again and then plans from a total that shows the refund just finished.
            match finish {
                Finish::Done(_) => {}
                Finish::Refused(e) => {
                    tracing::info!(error = %e, charge = %c.id, "an earlier refund's plan was refused");
                }
                Finish::Pending(e) => {
                    tracing::info!(error = %e, charge = %c.id, "an earlier refund is still unconfirmed; the next refund retries it");
                }
                // it cannot be finished without someone looking at it: say so, never "send again"
                Finish::Stuck => return Err(refund_stuck()),
            }
            return Err(EverPayError::conflict(
                "refund_in_progress",
                "an earlier refund on this charge was finished first; send this one again",
            ));
        }
        plan_and_refund(app, actor, &c, claim, requested, request_key).await
    }
    .await;
    // release only our own claim: a stale one may have been taken over meanwhile
    if let Err(e) = sqlx::query(
        "update ever_pay_charge set refunding_at = null where id = $1 and refunding_at = $2",
    )
    .bind(c.id)
    .bind(claim)
    .execute(&app.pool)
    .await
    {
        tracing::warn!(error = %e, charge = %c.id, "refund claim release failed; it goes stale in five minutes");
    }
    out
}

/// A refund claim as taken: when, and the plan a refund before it left, if any (the refunded
/// total it started from, its amount, what it asked for, its Idempotency-Key, its provider key).
type Claimed = (
    time::OffsetDateTime,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<String>,
);

/// A refund planned under a claim: the refunded total it started from, its amount, what the
/// request asked for (`None`: the rest), and the request's Idempotency-Key.
struct Plan<'a> {
    from: i64,
    amount: i64,
    requested: Option<i64>,
    /// Whether `requested` is known (false for a plan saved before it was recorded).
    exact: bool,
    /// The key the provider is called under, saved with the plan and reused unchanged.
    provider_key: String,
    key: Option<&'a str>,
}

/// The amount a refund request asks for, in minor units; `None` asks for the rest.
fn requested_minor(c: &ChargeRow, body: &Value) -> Result<Option<i64>> {
    match body.get("amount") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(a)) => Ok(Some(
            ever_pay_core::Money::parse(a, c.currency.parse()?)?.minor,
        )),
        // never read as "the rest", which would refund the whole charge
        Some(_) => Err(EverPayError::invalid(
            "amount",
            "a decimal string such as \"10.00\", or leave it out to refund the rest",
        )),
    }
}

/// A request sent again under its Idempotency-Key must ask for exactly what it first asked for
/// (the same `amount`, or none for "the rest"): anything else is a reused key.
fn same_request(requested: Option<i64>, kept: Option<i64>) -> Result<()> {
    if requested != kept {
        return Err(EverPayError::conflict(
            "idempotency_key_reused",
            "this Idempotency-Key was used with different parameters",
        ));
    }
    Ok(())
}

/// How long a refund waits for the rail. A call that runs longer is not abandoned at the
/// provider: its plan stays, and the next refund on the charge finishes it under the same key.
const REFUND_RAIL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

async fn plan_and_refund(
    app: &App,
    actor: &Actor,
    c: &ChargeRow,
    claim: time::OffsetDateTime,
    requested: Option<i64>,
    request_key: Option<&str>,
) -> Result<Value> {
    let refunded: i64 = sqlx::query_scalar("select coalesce(sum(amount_minor),0)::bigint from ever_pay_refund where charge_id = $1 and status = 'succeeded'").bind(c.id).fetch_one(&app.pool).await.map_err(db_err)?;
    let left = c.amount_minor - refunded;
    let amount = requested.unwrap_or(left);
    if amount <= 0 || amount > left {
        return Err(EverPayError::invalid(
            "amount",
            format!(
                "at most {} can be refunded",
                ever_pay_core::Money::from_minor(left, c.currency.parse()?).to_decimal_string()
            ),
        ));
    }
    // the plan is written before any money moves, so a refund that dies mid-way is finished by
    // the next one rather than planned again from a total that does not yet show it
    let prepared = prepare(app, c).await?;
    // The amount is part of the provider key: a refund the provider refused leaves the next one
    // planned from the same total free to ask for a different amount under a key of its own.
    let provider_key = format!("rf:{}:{refunded}:{amount}", c.id);
    let saved = sqlx::query(
        "update ever_pay_charge set refunding_from = $2, refunding_amount = $3, refunding_requested = $4,
           refunding_key = $5, refunding_provider_key = $6
         where id = $1 and refunding_at = $7",
    )
    .bind(c.id)
    .bind(refunded)
    .bind(amount)
    .bind(requested)
    .bind(request_key)
    .bind(&provider_key)
    .bind(claim)
    .execute(&app.pool)
    .await
    .map_err(db_err)?;
    if saved.rows_affected() == 0 {
        // the claim went stale and was taken over: the refund running now owns the charge
        return Err(EverPayError::conflict(
            "refund_in_progress",
            "another refund on this charge is running; send this one again in a moment",
        ));
    }
    let plan = Plan {
        from: refunded,
        amount,
        requested,
        exact: true,
        provider_key,
        key: request_key,
    };
    move_and_book(app, actor, c, claim, &plan, &prepared)
        .await
        .into_answer()
}

/// Clear the charge's refund plan, if this claim still holds it.
async fn clear_plan(
    conn: &mut sqlx::PgConnection,
    charge: Uuid,
    claim: time::OffsetDateTime,
) -> Result<()> {
    sqlx::query(
        "update ever_pay_charge set refunding_from = null, refunding_amount = null,
           refunding_requested = null, refunding_key = null, refunding_provider_key = null
         where id = $1 and refunding_at = $2",
    )
    .bind(charge)
    .bind(claim)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// The answer to a refund the provider has not confirmed, or made but not yet booked: the plan
/// stays for the next refund on the charge to finish, and the answer is "send the same request
/// again", which an Idempotency-Key does not keep (a stored error would replay to every retry
/// under the key, and the plan would never be resumed).
fn refund_pending(why: &str) -> EverPayError {
    EverPayError::conflict(
        "refund_pending",
        format!("{why}; send the same request again with the same Idempotency-Key"),
    )
}

/// The rail and the payee's account at it: everything a refund needs before the provider is
/// called, resolved before a plan is saved so a plan is never left unsent by a failure here.
struct Prepared {
    rail: Arc<dyn ever_pay_rail_api::MerchantPayeeRail>,
    account_ref: String,
}

async fn prepare(app: &App, c: &ChargeRow) -> Result<Prepared> {
    let rail = app.rail(&c.rail)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let payee = parties::load_payee(&mut conn, c.account_id, c.payee_id).await?;
    Ok(Prepared {
        rail,
        account_ref: payee.provider_account_ref.unwrap_or_default(),
    })
}

/// The answer to a saved plan that cannot be sent or booked without someone looking at it.
fn refund_stuck() -> EverPayError {
    EverPayError::conflict(
        "refund_stuck",
        "a refund on this charge cannot be finished and needs attention; no new refund was made",
    )
}

/// How far a saved plan got.
enum Finish {
    /// Moved and booked: the plan is cleared and its answer kept under its request key.
    Done(Value),
    /// The provider refused it: nothing moved, and the plan is cleared.
    Refused(EverPayError),
    /// Not confirmed, or made but not yet booked: the plan stays; send it again.
    Pending(EverPayError),
    /// Made but cannot be booked: the plan stays, and someone must look at it (the cause is
    /// logged where it happened).
    Stuck,
}

impl Finish {
    /// The answer to the request that owns the plan. A refund made but not recorded is "send the
    /// same request again", never a final error: kept under the key, it would lock the request
    /// out of its refund, and a client that gave up and sent it under a new key would refund twice.
    fn into_answer(self) -> Result<Value> {
        match self {
            Self::Done(v) => Ok(v),
            Self::Refused(e) | Self::Pending(e) => Err(e),
            Self::Stuck => Err(refund_pending(
                "this refund may have been made but cannot be recorded yet",
            )),
        }
    }
}

/// Move the plan's amount back under its provider key, then book what the provider's own
/// `charge.refunded` has not already booked, clear the plan, and keep the answer under the plan's
/// request key for that request to read when it is sent again.
async fn move_and_book(
    app: &App,
    actor: &Actor,
    c: &ChargeRow,
    claim: time::OffsetDateTime,
    plan: &Plan<'_>,
    prepared: &Prepared,
) -> Finish {
    let idem = plan.provider_key.clone();
    let call = prepared.rail.refund(RefundRequest {
        account_ref: prepared.account_ref.clone(),
        rail_ref: c.provider_ref.clone().unwrap_or_default(),
        amount_minor: plan.amount,
        refund_application_fee: true,
        idempotency_key: idem.clone(),
    });
    let out = match tokio::time::timeout(REFUND_RAIL_TIMEOUT, call).await {
        Err(_) => {
            return Finish::Pending(refund_pending(
                "the payment provider has not confirmed the refund yet",
            ));
        }
        Ok(Err(RailError::Transient(m))) => {
            return Finish::Pending(refund_pending(&format!(
                "the payment provider has not confirmed the refund yet ({m})"
            )));
        }
        // the provider refused it: nothing moved, so the plan goes (a plan left by a failed clear
        // is resent under the same key, and the provider answers with the same refusal)
        Ok(Err(e)) => {
            match app.pool.acquire().await.map_err(db_err) {
                Ok(mut conn) => {
                    if let Err(db) = clear_plan(&mut conn, c.id, claim).await {
                        tracing::warn!(error = %db, charge = %c.id, "refused refund plan not cleared; the next refund retries it");
                    }
                }
                Err(db) => {
                    tracing::warn!(error = %db, charge = %c.id, "refused refund plan not cleared; the next refund retries it");
                }
            }
            return Finish::Refused(rail_err(e));
        }
        Ok(Ok(out)) => out,
    };
    // The money moved. A booking that fails leaves the plan for the next refund to book under the
    // same provider key. A database that is briefly unavailable is "send it again"; any other
    // failure repeats on every try, so it is an error someone must look at, not a retry loop.
    match book_refund(app, actor, c, claim, plan, &idem, &out.rail_ref).await {
        Ok(v) => Finish::Done(v),
        Err(e) if e.is_transient_database() => {
            tracing::warn!(error = %e, charge = %c.id, "refund made but not booked; the plan stays");
            Finish::Pending(refund_pending("the refund was made but not yet recorded"))
        }
        Err(e) => {
            tracing::error!(error = %e, charge = %c.id, "refund made but cannot be booked; the plan stays");
            Finish::Stuck
        }
    }
}

/// Book a refund the provider made, up to the cumulative total it brings the charge to (its own
/// `charge.refunded` may have booked it while the call ran), in one transaction with clearing the
/// plan and keeping the answer under the plan's request key.
async fn book_refund(
    app: &App,
    actor: &Actor,
    c: &ChargeRow,
    claim: time::OffsetDateTime,
    plan: &Plan<'_>,
    idem: &str,
    rail_ref: &str,
) -> Result<Value> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let now_refunded = lock_refunded(&mut tx, c.id).await?;
    let delta = (plan.from + plan.amount).min(c.amount_minor) - now_refunded;
    let rid = if delta > 0 {
        record_refund(&mut tx, app, c, delta, Some(rail_ref), idem).await?
    } else {
        sqlx::query_scalar(
            "select id from ever_pay_refund where charge_id = $1 order by created_at desc limit 1",
        )
        .bind(c.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?
    };
    clear_plan(&mut tx, c.id, claim).await?;
    audit(
        &mut tx,
        app,
        actor,
        "charge.refund",
        Some(("charge", c.id)),
        "allowed",
        json!({ "amount": plan.amount }),
    )
    .await?;
    let response = json!({ "id": id(IdKind::Refund, rid), "object": "refund", "charge": id(IdKind::Charge, c.id), "amount": money(plan.amount, c.currency.parse()?), "status": "succeeded", "provider_ref": rail_ref });
    if let Some(key) = plan.key {
        // in the booking's transaction: a request that finds no plan finds this answer instead
        // (a key past its 24 hours is a new request, whose answer replaces the old one)
        sqlx::query(
            "insert into ever_pay_refund_result (charge_id, request_key, requested_minor, requested_known, response)
             values ($1, $2, $3, $4, $5)
             on conflict (charge_id, request_key) do update
               set requested_minor = excluded.requested_minor, requested_known = excluded.requested_known,
                 response = excluded.response, created_at = now()
               where ever_pay_refund_result.created_at <= now() - interval '24 hours'",
        )
        .bind(c.id)
        .bind(key)
        .bind(plan.requested)
        .bind(plan.exact)
        .bind(&response)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(response)
}

/// `GET /v1/charges`.
pub async fn list_charges(
    app: &App,
    actor: &Actor,
    flow: Option<&str>,
    limit: i64,
) -> Result<Value> {
    actor.require(Need::Read, "charges")?;
    actor.deny_portal()?;
    let flow = flow.map(|f| parse_id(IdKind::Flow, f)).transpose()?;
    let rows = sqlx::query_as::<_, ChargeRow>("select * from ever_pay_charge where account_id = $1 and ($2::uuid is null or flow_id = $2) order by created_at desc limit $3")
        .bind(actor.account_id)
        .bind(flow)
        .bind(limit.clamp(1, 100))
        .fetch_all(&app.pool)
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

/// `GET /v1/charges/{id}`.
pub async fn get_charge(app: &App, actor: &Actor, cid: &str) -> Result<Value> {
    actor.require(Need::Read, "charges")?;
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
    actor
        .require_party("payee", c.payee_id)
        .or_else(|_| actor.require_party("payer", c.payer_id))?;
    Ok(render::charge(&c, actor.livemode))
}

async fn dispute_row(app: &App, actor: &Actor, did: &str) -> Result<sqlx::postgres::PgRow> {
    let did = parse_id(IdKind::Dispute, did)?;
    sqlx::query("select * from ever_pay_dispute where id = $1 and account_id = $2")
        .bind(did)
        .bind(actor.account_id)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("dispute"))
}

fn render_dispute(r: &sqlx::postgres::PgRow) -> Result<Value> {
    let cur: Currency = r
        .try_get::<String, _>("currency")
        .map_err(db_err)?
        .parse()
        .unwrap_or(Currency::Usd);
    Ok(json!({
        "id": id(IdKind::Dispute, r.try_get("id").map_err(db_err)?),
        "object": "dispute",
        "charge": render::oid(IdKind::Charge, r.try_get("charge_id").map_err(db_err)?),
        "payee": id(IdKind::Payee, r.try_get("payee_id").map_err(db_err)?),
        "amount": money(r.try_get("amount_minor").map_err(db_err)?, cur),
        "status": r.try_get::<String, _>("status").map_err(db_err)?,
        "outcome": r.try_get::<Option<String>, _>("outcome").map_err(db_err)?,
        "merchant_of_record": "payee",
        "evidence_due_at": r.try_get::<Option<time::OffsetDateTime>, _>("evidence_due_at").map_err(db_err)?.map(ts),
        "evidence_export": format!("/v1/disputes/{}/evidence", id(IdKind::Dispute, r.try_get("id").map_err(db_err)?)),
        "opened_at": ts(r.try_get("opened_at").map_err(db_err)?),
    }))
}

/// `GET /v1/disputes`.
pub async fn list_disputes(app: &App, actor: &Actor) -> Result<Value> {
    actor.require(Need::Read, "disputes")?;
    let rows = sqlx::query(
        "select * from ever_pay_dispute where account_id = $1 order by opened_at desc limit 100",
    )
    .bind(actor.account_id)
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    Ok(list(
        rows.iter().map(render_dispute).collect::<Result<_>>()?,
        false,
        None,
    ))
}

/// `GET /v1/disputes/{id}`.
pub async fn get_dispute(app: &App, actor: &Actor, did: &str) -> Result<Value> {
    actor.require(Need::Read, "disputes")?;
    render_dispute(&dispute_row(app, actor, did).await?)
}

/// `GET /v1/disputes/{id}/evidence` — the evidence pack: the flow's segments, checkpoints and
/// charges, the heartbeat lease, and the payer's accepted mandate text.
pub async fn evidence(app: &App, actor: &Actor, did: &str) -> Result<Value> {
    actor.require(Need::Read, "disputes")?;
    let d = dispute_row(app, actor, did).await?;
    let charge_id: Option<Uuid> = d.try_get("charge_id").map_err(db_err)?;
    let c = match charge_id {
        Some(c) => Some(
            sqlx::query_as::<_, ChargeRow>("select * from ever_pay_charge where id = $1")
                .bind(c)
                .fetch_one(&app.pool)
                .await
                .map_err(db_err)?,
        ),
        None => None,
    };
    let mut pack = json!({ "object": "evidence_pack", "dispute": render_dispute(&d)?, "generated_at": app.now().to_rfc3339() });
    if let Some(c) = &c {
        pack["charge"] = render::charge(c, actor.livemode);
        if let Some(f) = c.flow_id {
            let fid = id(IdKind::Flow, f);
            pack["flow"] = crate::flows::get(app, actor, &fid, true).await?;
            pack["checkpoints"] =
                crate::flows::checkpoints(app, actor, &fid).await?["data"].clone();
            pack["charges"] = crate::flows::charges(app, actor, &fid).await?["data"].clone();
        }
        if let Some(pm) = c.payment_method_id {
            let r = sqlx::query("select kind, brand, last4, mandate_text, mandate_accepted_at from ever_pay_payment_method where id = $1").bind(pm).fetch_optional(&app.pool).await.map_err(db_err)?;
            if let Some(r) = r {
                pack["mandate"] = json!({
                    "kind": r.try_get::<String, _>("kind").map_err(db_err)?,
                    "brand": r.try_get::<Option<String>, _>("brand").map_err(db_err)?,
                    "last4": r.try_get::<Option<String>, _>("last4").map_err(db_err)?,
                    "text": r.try_get::<Option<String>, _>("mandate_text").map_err(db_err)?,
                    "accepted_at": r.try_get::<Option<time::OffsetDateTime>, _>("mandate_accepted_at").map_err(db_err)?.map(ts),
                });
            }
        }
    }
    sqlx::query("update ever_pay_dispute set evidence_exported_at = now() where id = $1")
        .bind(d.try_get::<Uuid, _>("id").map_err(db_err)?)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    Ok(pack)
}

// ── Reservations ───────────────────────────────────────────────────────────────────────────────

fn render_reservation(r: &sqlx::postgres::PgRow) -> Result<Value> {
    let cur: Currency = r
        .try_get::<String, _>("currency")
        .map_err(db_err)?
        .parse()
        .unwrap_or(Currency::Usd);
    Ok(json!({
        "id": id(IdKind::Reservation, r.try_get("id").map_err(db_err)?),
        "object": "reservation",
        "payer": id(IdKind::Payer, r.try_get("payer_id").map_err(db_err)?),
        "payee": id(IdKind::Payee, r.try_get("payee_id").map_err(db_err)?),
        "flow": render::oid(IdKind::Flow, r.try_get("flow_id").map_err(db_err)?),
        "amount": money(r.try_get("amount_minor").map_err(db_err)?, cur),
        "captured": money(r.try_get("captured_minor").map_err(db_err)?, cur),
        "status": r.try_get::<String, _>("status").map_err(db_err)?,
        "rail": r.try_get::<String, _>("rail").map_err(db_err)?,
        "provider_ref": r.try_get::<String, _>("rail_ref").map_err(db_err)?,
        "adopted_from": r.try_get::<Option<String>, _>("adopted_from").map_err(db_err)?,
        "expires_at": render::instant(Some(r.try_get("expires_at_ns").map_err(db_err)?)),
    }))
}

/// `POST /v1/payers/{id}/reservations/adopt {payee, rail_ref, amount, expires_at?}` — adopt an
/// authorization already made on the payee's account (Ever Now's checkout hold; spec 008 FR-082).
pub async fn adopt(app: &App, actor: &Actor, pid: &str, body: &Value) -> Result<Value> {
    actor.require(Need::Money, "flows")?;
    let payer = parse_id(IdKind::Payer, pid)?;
    let payee = parse_id(
        IdKind::Payee,
        body.get("payee")
            .and_then(|v| v.as_str())
            .ok_or_else(|| EverPayError::invalid("payee", "required"))?,
    )?;
    let rail_ref = body
        .get("rail_ref")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::invalid("rail_ref", "required"))?;
    let amount = ever_pay_core::Money::parse(
        body.get("amount")
            .and_then(|a| a.get("amount"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| EverPayError::invalid("amount", "required"))?,
        Currency::Usd,
    )?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let p = parties::load_payer(&mut conn, actor.account_id, payer).await?;
    parties::load_payee(&mut conn, actor.account_id, payee).await?;
    let now = app.now_for(p.test_clock_id).await?.ns();
    let expires = body
        .get("expires_at")
        .and_then(|v| v.as_str())
        .map(Instant::parse_rfc3339)
        .transpose()?
        .map_or(now + 5 * 86_400_000_000_000, Instant::ns);
    let rid = app.new_id();
    let rail = app.rail_for_mode(actor.livemode);
    let r = sqlx::query(
        "insert into ever_pay_reservation (id, account_id, payer_id, payee_id, rail, rail_ref, amount_minor, currency, expires_at_ns, status, adopted_from, idempotency_key)
         values ($1,$2,$3,$4,$5,$6,$7,'USD',$8,'authorized',$6,$9) on conflict (idempotency_key) do update set status = ever_pay_reservation.status returning *",
    )
    .bind(rid)
    .bind(actor.account_id)
    .bind(payer)
    .bind(payee)
    .bind(&rail)
    .bind(rail_ref)
    .bind(amount.minor)
    .bind(expires)
    .bind(format!("adopt:{}:{rail}:{rail_ref}", actor.account_id))
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    render_reservation(&r)
}

/// `GET /v1/reservations/{id}` and `GET /v1/payers/{id}/reservations`.
pub async fn get_reservation(app: &App, actor: &Actor, rid: &str) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    actor.deny_portal()?;
    let rid = parse_id(IdKind::Reservation, rid)?;
    let r = sqlx::query("select * from ever_pay_reservation where id = $1 and account_id = $2")
        .bind(rid)
        .bind(actor.account_id)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("reservation"))?;
    render_reservation(&r)
}

/// `GET /v1/payers/{id}/reservations`.
pub async fn payer_reservations(app: &App, actor: &Actor, pid: &str) -> Result<Value> {
    actor.require(Need::Read, "flows")?;
    let pid = parse_id(IdKind::Payer, pid)?;
    actor.require_party("payer", pid)?;
    let rows = sqlx::query("select * from ever_pay_reservation where payer_id = $1 and account_id = $2 order by authorized_at desc limit 100").bind(pid).bind(actor.account_id).fetch_all(&app.pool).await.map_err(db_err)?;
    Ok(list(
        rows.iter().map(render_reservation).collect::<Result<_>>()?,
        false,
        None,
    ))
}

/// `POST /v1/reservations/{id}/release` — an unused authorization is released.
pub async fn release_reservation(app: &App, actor: &Actor, rid: &str) -> Result<Value> {
    actor.require(Need::Money, "flows")?;
    let rid = parse_id(IdKind::Reservation, rid)?;
    let r = sqlx::query("select * from ever_pay_reservation where id = $1 and account_id = $2")
        .bind(rid)
        .bind(actor.account_id)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("reservation"))?;
    let status: String = r.try_get("status").map_err(db_err)?;
    let flow: Option<Uuid> = r.try_get("flow_id").map_err(db_err)?;
    if status != "authorized" {
        return render_reservation(&r);
    }
    if flow.is_some() {
        return Err(EverPayError::conflict(
            "reservation_in_use",
            "this authorization funds a running flow; close or pause the flow instead",
        ));
    }
    let rail = app.rail(&r.try_get::<String, _>("rail").map_err(db_err)?)?;
    let mut conn = app.pool.acquire().await.map_err(db_err)?;
    let payee = parties::load_payee(
        &mut conn,
        actor.account_id,
        r.try_get("payee_id").map_err(db_err)?,
    )
    .await?;
    rail.release(
        payee.provider_account_ref.as_deref().unwrap_or_default(),
        &r.try_get::<String, _>("rail_ref").map_err(db_err)?,
    )
    .await
    .map_err(rail_err)?;
    let r = sqlx::query(
        "update ever_pay_reservation set status = 'released' where id = $1 returning *",
    )
    .bind(rid)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    render_reservation(&r)
}

// ── The mirror ─────────────────────────────────────────────────────────────────────────────────

/// Refresh the payee's own provider balance (the Balance API mirror), at most once a minute unless
/// forced by a `balance.available` event.
pub async fn refresh_mirror(app: &App, rail_id: &str, payee: Uuid, force: bool) -> Result<()> {
    let r = sqlx::query(
        "select provider_account_ref, provider_balance_as_of from ever_pay_payee where id = $1",
    )
    .bind(payee)
    .fetch_one(&app.pool)
    .await
    .map_err(db_err)?;
    let Some(acct): Option<String> = r.try_get("provider_account_ref").map_err(db_err)? else {
        return Ok(());
    };
    let as_of: Option<time::OffsetDateTime> =
        r.try_get("provider_balance_as_of").map_err(db_err)?;
    if !force
        && as_of.is_some_and(|t| time::OffsetDateTime::now_utc() - t < time::Duration::minutes(1))
    {
        return Ok(());
    }
    if rail_id == "fake" {
        return Ok(());
    }
    let rail = app.rail(rail_id)?;
    let b = rail.balance(&acct, Currency::Usd).await.map_err(rail_err)?;
    sqlx::query("update ever_pay_payee set provider_balance_available_minor = $2, provider_balance_pending_minor = $3, provider_balance_as_of = now() where id = $1")
        .bind(payee)
        .bind(b.available.minor)
        .bind(b.pending.minor)
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// Announce every active card that expires within 30 days, once (`payer.payment_method_expiring`,
/// spec 005 US2.3). Runs with the daily mirror check.
pub async fn expiring_methods(app: &App) -> Result<usize> {
    let rows = sqlx::query(
        "update ever_pay_payment_method m set expiring_notified_at = now()
         from ever_pay_account a
         where a.id = m.account_id and m.status = 'active' and m.kind = 'card' and m.expiring_notified_at is null
           and m.exp_year is not null and m.exp_month is not null
           and make_date(m.exp_year::int, m.exp_month::int, 1) + interval '1 month' <= now() + interval '30 days'
         returning m.id, m.account_id, m.payer_id, m.brand, m.last4, m.exp_month, m.exp_year, a.mode = 'live' as live",
    )
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    for r in &rows {
        let account: Uuid = r.try_get("account_id").map_err(db_err)?;
        let payer: Uuid = r.try_get("payer_id").map_err(db_err)?;
        let live: bool = r.try_get("live").map_err(db_err)?;
        let data = json!({
            "payer": id(IdKind::Payer, payer),
            "payment_method": id(IdKind::PaymentMethod, r.try_get::<Uuid, _>("id").map_err(db_err)?),
            "brand": r.try_get::<Option<String>, _>("brand").map_err(db_err)?,
            "last4": r.try_get::<Option<String>, _>("last4").map_err(db_err)?,
            "exp_month": r.try_get::<Option<i16>, _>("exp_month").map_err(db_err)?,
            "exp_year": r.try_get::<Option<i16>, _>("exp_year").map_err(db_err)?,
        });
        let mut tx = app.pool.begin().await.map_err(db_err)?;
        emit(
            &mut tx,
            app,
            account,
            live,
            EventType::PayerPaymentMethodExpiring,
            Related {
                kind: IdKind::Payer,
                id: payer,
            },
            &data,
            &[],
            None,
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
    }
    Ok(rows.len())
}

/// The daily mirror check (spec 005 US6, FR-056): for every connected payee, compare what the ledger
/// says reached the payee's own balance with the charges the rail reports as succeeded; a break above
/// one minor unit opens a reconciliation case and fires `reconciliation.break`.
pub async fn mirror_check(app: &App) -> Result<usize> {
    let rows = sqlx::query(
        "select p.id, p.account_id, p.connect_provider, a.mode = 'live' as live from ever_pay_payee p join ever_pay_account a on a.id = p.account_id where p.connect_status <> 'needs_connect'",
    )
    .fetch_all(&app.pool)
    .await
    .map_err(db_err)?;
    let mut opened = 0;
    for r in rows {
        let payee: Uuid = r.try_get("id").map_err(db_err)?;
        let account: Uuid = r.try_get("account_id").map_err(db_err)?;
        let provider: String = r
            .try_get::<Option<String>, _>("connect_provider")
            .map_err(db_err)?
            .unwrap_or_else(|| "fake".into());
        let live: bool = r.try_get("live").map_err(db_err)?;
        let mut conn = app.pool.acquire().await.map_err(db_err)?;
        let ledger =
            ever_pay_ledger::balance(&mut conn, &format!("mirror:{provider}:{payee}"), false)
                .await?;
        let paid_out = ever_pay_ledger::balance(
            &mut conn,
            &format!("mirror:{provider}:{payee}:paid_out"),
            false,
        )
        .await?;
        let expected: i64 = sqlx::query_scalar(
            "select coalesce(sum(case when kind = 'refund' then -(amount_minor + application_fee_minor) else amount_minor - application_fee_minor - coalesce(rail_cost_minor,0) end),0)::bigint
             from ever_pay_charge where payee_id = $1 and status = 'succeeded' and kind in ('capture','charge','refund')",
        )
        .bind(payee)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
        let ledger_total = ledger + paid_out;
        if (ledger_total - expected).abs() > 1 {
            let case = app.new_id();
            sqlx::query("insert into ever_pay_reconciliation_case (id, account_id, rail, position, as_of, ledger_minor, rail_minor, currency) values ($1,$2,$3,$4, current_date, $5, $6, 'USD')")
                .bind(case)
                .bind(account)
                .bind(&provider)
                .bind(format!("mirror:{payee}"))
                .bind(ledger_total)
                .bind(expected)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
            let mut tx = app.pool.begin().await.map_err(db_err)?;
            emit(&mut tx, app, account, live, EventType::ReconciliationBreak, Related { kind: IdKind::ReconciliationCase, id: case }, &json!({ "case": id(IdKind::ReconciliationCase, case), "payee": id(IdKind::Payee, payee), "ledger": ledger_total, "rail": expected }), &[], None).await?;
            tx.commit().await.map_err(db_err)?;
            opened += 1;
        }
    }
    Ok(opened)
}
