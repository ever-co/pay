// SPDX-License-Identifier: Apache-2.0
//! The MVP money path end to end on real Postgres and the sandbox rail (doc 15's standing tests
//! 1–5, 8 and 10 in their direct-pipe form). Each test runs on its own throwaway database.

use std::sync::Arc;

use serde_json::{Value, json};
use uuid::Uuid;

use ever_pay_action::{Actor, App, Config, accounts, clocks, flows, parties, rails};
use ever_pay_core::{EverPayError, IdKind, SystemProvider};
use ever_pay_plugin_api::Plugin;
use ever_pay_plugin_host::Registry;

async fn app() -> Option<App> {
    app_with_refund_faults().await.map(|(app, _)| app)
}

/// The app, and the sandbox rail's count of refunds still to fail transiently.
/// The sandbox rail's injectable refund failures: unconfirmed (transient) and refused outright.
struct Faults {
    transient: Arc<std::sync::atomic::AtomicU32>,
    refusals: Arc<std::sync::atomic::AtomicU32>,
}

async fn app_with_refund_faults() -> Option<(App, Faults)> {
    let pool = ever_pay_db::test_pool().await?;
    let cfg = Config::from_lookup(|k| match k {
        "EVER_PAY_PUBLIC_URL" => Some("http://localhost:8790".into()),
        "EVER_PAY_DEV_LOGIN" => Some("1".into()),
        _ => None,
    })
    .ok()?;
    let fake = ever_pay_plugin_rail_fake::FakeRailPlugin::new("http://localhost:8790");
    let faults = Faults {
        transient: fake.refund_faults(),
        refusals: fake.refund_refusals(),
    };
    let plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(fake),
        Box::new(ever_pay_plugin_funding_reserve::ReservePlugin),
        Box::new(ever_pay_plugin_funding_charge::ChargePlugin),
        Box::new(ever_pay_plugin_risk_basic::RiskBasicPlugin),
    ];
    Some((
        App {
            pool,
            cfg: Arc::new(cfg),
            reg: Arc::new(Registry::build(plugins).ok()?),
            ids: Arc::new(SystemProvider),
            hub: ever_pay_realtime::Hub::new(),
            secrets: ever_pay_auth::SecretBox::new("integration-tests-only-secret-0000000000")
                .ok()?,
            http: reqwest::Client::new(),
        },
        faults,
    ))
}

struct World {
    actor: Actor,
    payee: String,
    payer: String,
    clock: String,
}

async fn world(app: &App, card: &str, clock_at: &str) -> World {
    let mut tx = app.pool.begin().await.expect("tx");
    let (test, _live) = accounts::create_account_pair(&mut tx, app, "it")
        .await
        .expect("accounts");
    tx.commit().await.expect("commit");
    let actor = Actor::system(test, false);
    let clock = clocks::create(app, &actor, &json!({ "frozen_time": clock_at }))
        .await
        .expect("clock");
    let clock = clock["id"].as_str().expect("clock id").to_string();
    let payee = parties::create_payee(
        app,
        &actor,
        &json!({ "name": "Ada", "email": "ada@example.com" }),
    )
    .await
    .expect("payee");
    let payee = payee["id"].as_str().expect("payee id").to_string();
    let cs = parties::connect_session(app, &actor, &payee, &json!({}))
        .await
        .expect("connect session");
    parties::complete_session(app, cs["id"].as_str().expect("cs"), &json!({}))
        .await
        .expect("connect");
    let payer = parties::create_payer(
        app,
        &actor,
        &json!({ "name": "Acme", "test_clock": clock }),
        None,
    )
    .await
    .expect("payer");
    let payer = payer["id"].as_str().expect("payer id").to_string();
    let ss = parties::setup_session(app, &actor, &payer, &json!({ "kind": "card" }))
        .await
        .expect("setup");
    parties::complete_session(
        app,
        ss["id"].as_str().expect("ss"),
        &json!({ "card": { "number": card } }),
    )
    .await
    .expect("save");
    World {
        actor,
        payee,
        payer,
        clock,
    }
}

fn usd(a: &str) -> Value {
    json!({ "amount": a, "currency": "USD", "per": "hour" })
}

async fn advance(app: &App, w: &World, to: &str) -> Value {
    clocks::advance(app, &w.actor, &w.clock, &json!({ "to": to }))
        .await
        .expect("advance")
}

fn charges_of(v: &Value) -> Vec<(String, String, i64, i64)> {
    v["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|c| {
            (
                c["kind"].as_str().unwrap_or_default().to_string(),
                c["status"].as_str().unwrap_or_default().to_string(),
                c["amount"]["minor"].as_i64().unwrap_or_default(),
                c["application_fee"]["minor"].as_i64().unwrap_or_default(),
            )
        })
        .collect()
}

async fn ledger_clean(app: &App) {
    let r = ever_pay_ledger::verify(&app.pool).await.expect("verify");
    assert!(r.findings.is_empty(), "ledger findings: {:?}", r.findings);
}

#[tokio::test]
async fn a_month_in_seconds_blocks_are_authorized_captured_and_capped_exactly() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let f = flows::open(&app, &w.actor, &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00"), "cap": { "amount": "300.00", "currency": "USD" } }), None).await.expect("open");
    assert_eq!(f["status"], "active");
    assert_eq!(
        f["next_charge"]["amount"]["minor"], 12_000,
        "the first block is authorized before it runs"
    );
    assert_eq!(f["fees"]["ever"]["per_hour"], "0.60");
    assert_eq!(f["fees"]["ever"]["per_second"], "0.000167");
    let fid = f["id"].as_str().expect("flow id").to_string();

    advance(&app, &w, "2026-11-02T12:00:00Z").await;
    let f = flows::get(&app, &w.actor, &fid, false).await.expect("get");
    assert_eq!(
        f["status"], "closed",
        "the $300 cap closes the flow at 2 h 30 m"
    );
    assert_eq!(f["settled"]["amount"], "300.00");
    assert_eq!(f["charged"]["amount"], "300.00");
    assert_eq!(f["closed_at"], "2026-11-02T11:30:00.000000000Z");

    let ch = charges_of(&flows::charges(&app, &w.actor, &fid).await.expect("charges"));
    let captures: Vec<_> = ch.iter().filter(|c| c.0 == "capture").collect();
    assert_eq!(
        captures.iter().map(|c| c.2).collect::<Vec<_>>(),
        vec![12_000, 12_000, 6_000]
    );
    assert_eq!(
        captures.iter().map(|c| c.3).sum::<i64>(),
        150,
        "Ever's per-second fee: $0.60/h × 2.5 h"
    );
    let auths = ch
        .iter()
        .filter(|c| c.0 == "authorize" && c.1 == "succeeded")
        .count();
    assert_eq!(auths, 3, "one authorization per block, never stacked");

    // checkpoints: gross sums to the cap; the payee leg is the gross less Ever's fee, exactly
    let cps = flows::checkpoints(&app, &w.actor, &fid)
        .await
        .expect("checkpoints");
    let gross: i64 = cps["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|c| c["gross"]["minor"].as_i64().unwrap_or(0))
        .sum();
    let net: i64 = cps["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|c| c["net"]["minor"].as_i64().unwrap_or(0))
        .sum();
    assert_eq!(gross, 30_000);
    assert_eq!(net, 29_850);

    // the payer owes nothing: every booked second was charged
    let mut conn = app.pool.acquire().await.expect("conn");
    let payer = ever_pay_action::parse_id(IdKind::Payer, &w.payer).expect("pyr");
    let payee = ever_pay_action::parse_id(IdKind::Payee, &w.payee).expect("pye");
    let due = ever_pay_ledger::balance(&mut conn, &format!("due:{payer}:{payee}"), false)
        .await
        .expect("due");
    assert_eq!(due, 0);
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_declined_card_never_runs_and_nothing_is_booked() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4000000000000002", "2026-11-02T09:00:00Z").await;
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("60.00") }),
        None,
    )
    .await
    .expect("open");
    assert_eq!(f["status"], "paused");
    assert_eq!(f["paused_reason"], "charge_failed");
    let fid = f["id"].as_str().expect("id").to_string();
    advance(&app, &w, "2026-11-02T11:00:00Z").await;
    let f = flows::get(&app, &w.actor, &fid, false).await.expect("get");
    assert_eq!(
        f["settled"]["amount"], "0.00",
        "never advance: no second is booked without an authorization"
    );
    // nothing auto-resumes (the attended gate)
    assert_eq!(f["status"], "paused");
    let mut conn = app.pool.acquire().await.expect("conn");
    let n: i64 = sqlx::query_scalar(
        "select count(*) from ever_pay_ledger_posting where account_key like 'mirror:%'",
    )
    .fetch_one(&mut *conn)
    .await
    .expect("count");
    assert_eq!(n, 0, "no money reached the payee's mirror");
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_failed_capture_pauses_at_the_block_end_even_when_learned_later() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4000000000000341", "2026-11-02T09:00:00Z").await;
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00") }),
        None,
    )
    .await
    .expect("open");
    assert_eq!(f["status"], "active");
    let fid = f["id"].as_str().expect("id").to_string();
    advance(&app, &w, "2026-11-02T10:30:00Z").await;
    let f = flows::get(&app, &w.actor, &fid, true).await.expect("get");
    assert_eq!(f["status"], "paused");
    assert_eq!(f["paused_reason"], "charge_failed");
    assert_eq!(
        f["settled"]["amount"], "120.00",
        "the block was booked through its end"
    );
    assert_eq!(
        f["charged"]["amount"], "0.00",
        "the capture failed: the amount stays owed, never charged"
    );
    let segs = f["segments"].as_array().expect("segments");
    let last = segs.last().expect("a segment");
    assert_eq!(last["state"], "paused");
    assert_eq!(
        last["from"], "2026-11-02T10:00:00.000000000Z",
        "paused at the block end, not when the failure was learned"
    );
    ledger_clean(&app).await;
}

#[tokio::test]
async fn pause_resume_close_and_refund_on_the_payees_account() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00") }),
        None,
    )
    .await
    .expect("open");
    let fid = f["id"].as_str().expect("id").to_string();
    advance(&app, &w, "2026-11-02T09:14:32Z").await;
    let p = flows::pause(&app, &w.actor, &fid).await.expect("pause");
    assert_eq!(p["status"], "paused");
    // the worked example's 14 m 32 s: $29.06 booked, Ever $0.15, payee $28.91
    let cps = flows::checkpoints(&app, &w.actor, &fid).await.expect("cps");
    let c = &cps["data"][0];
    assert_eq!(c["gross"]["amount"], "29.06");
    assert_eq!(c["net"]["amount"], "28.91");
    assert_eq!(c["fees"]["ever"]["amount"], "0.15");
    // a paused flow accrues nothing
    advance(&app, &w, "2026-11-02T09:30:00Z").await;
    let f = flows::get(&app, &w.actor, &fid, false).await.expect("get");
    assert_eq!(f["accrued"]["amount"], "29.06");
    flows::resume(&app, &w.actor, &fid).await.expect("resume");
    advance(&app, &w, "2026-11-02T09:45:00Z").await;
    let f = flows::close(&app, &w.actor, &fid).await.expect("close");
    assert_eq!(f["status"], "closed");
    assert_eq!(f["settled"]["amount"], "59.06");
    assert_eq!(
        f["charged"]["amount"], "59.06",
        "the last block is captured for exactly what accrued"
    );
    // refund on the payee's own account reverses Ever's fee in proportion
    let ch = flows::charges(&app, &w.actor, &fid).await.expect("charges");
    let cap = ch["data"]
        .as_array()
        .expect("data")
        .iter()
        .find(|c| c["kind"] == "capture")
        .expect("capture")
        .clone();
    let r = rails::refund(
        &app,
        &w.actor,
        cap["id"].as_str().expect("id"),
        &json!({ "amount": "10.00" }),
        None,
    )
    .await
    .expect("refund");
    assert_eq!(r["status"], "succeeded");
    let again = rails::refund(
        &app,
        &w.actor,
        cap["id"].as_str().expect("id"),
        &json!({ "amount": "100.00" }),
        None,
    )
    .await;
    assert!(again.is_err(), "cannot refund more than was captured");
    ledger_clean(&app).await;
    let _ = Uuid::nil();
}

// ── races, caps, idempotency, schedules and mandates ─────────────────────────────────────────

async fn flow_counters(app: &App, fid: &str) -> (i64, i64) {
    let id = ever_pay_action::parse_id(IdKind::Flow, fid).expect("flw");
    sqlx::query_as::<_, (i64, i64)>(
        "select due_minor, charged_minor from ever_pay_flow where id = $1",
    )
    .bind(id)
    .fetch_one(&app.pool)
    .await
    .expect("flow row")
}

#[tokio::test]
async fn racing_block_ends_on_a_rate_rise_capture_once_and_authorize_once() {
    let Some(app) = app().await else { return };
    // the race is decided by scheduling: run it enough times that a lost interleaving shows (a
    // block_end that reached the settle claim after the rotation settled the next block, on
    // develop 2203811's CI, authorized a third block)
    for _ in 0..8 {
        race_a_rate_rise_against_two_block_ends(&app).await;
    }
    ledger_clean(&app).await;
}

async fn race_a_rate_rise_against_two_block_ends(app: &App) {
    let app = app.clone();
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00") }),
        None,
    )
    .await
    .expect("open");
    let fid_s = f["id"].as_str().expect("id").to_string();
    let fid = ever_pay_action::parse_id(IdKind::Flow, &fid_s).expect("flw");
    advance(&app, &w, "2026-11-02T09:30:00Z").await;
    // the rise rotates the block inline while the worker's block_end runs too
    let rise = json!({ "rate": usd("240.00") });
    let (a, b, c) = tokio::join!(
        flows::set_rate(&app, &w.actor, &fid_s, &rise),
        flows::block_end(&app, fid),
        flows::block_end(&app, fid),
    );
    a.expect("rate");
    b.expect("block_end");
    c.expect("block_end");
    advance(&app, &w, "2026-11-02T09:40:00Z").await;
    let f = flows::get(&app, &w.actor, &fid_s, false)
        .await
        .expect("get");
    assert_eq!(f["status"], "active");
    let ch = charges_of(
        &flows::charges(&app, &w.actor, &fid_s)
            .await
            .expect("charges"),
    );
    let caps: Vec<_> = ch.iter().filter(|c| c.0 == "capture").collect();
    assert_eq!(caps.len(), 1, "one capture for the first block: {ch:?}");
    assert_eq!((caps[0].1.as_str(), caps[0].2), ("succeeded", 6_000));
    assert_eq!(
        ch.iter()
            .filter(|c| c.0 == "authorize" && c.1 == "succeeded")
            .count(),
        2,
        "the first block and the one at the new rate, never a third"
    );
    assert!(ch.iter().all(|c| c.1 != "failed"), "{ch:?}");
    assert_eq!(f["charged"]["amount"], "60.00");
}

#[tokio::test]
async fn a_failure_reported_twice_reopens_what_is_owed_once() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00") }),
        None,
    )
    .await
    .expect("open");
    let fid = f["id"].as_str().expect("id").to_string();
    advance(&app, &w, "2026-11-02T10:00:30Z").await;
    let (due_before, charged_before) = flow_counters(&app, &fid).await;
    assert_eq!(charged_before, 12_000);
    let rail_ref: String = sqlx::query_scalar(
        "select provider_ref from ever_pay_charge where kind = 'capture' and status = 'succeeded'",
    )
    .fetch_one(&app.pool)
    .await
    .expect("capture ref");
    // the provider sends `charge.failed` and `payment_intent.payment_failed` for one outcome
    for evt in ["evt_charge_failed", "evt_payment_intent_failed"] {
        rails::process(
            &app,
            "fake",
            &ever_pay_rail_api::Notification {
                event_id: evt.into(),
                livemode: false,
                events: vec![ever_pay_rail_api::RailEvent::ChargeFailed {
                    account_ref: String::new(),
                    rail_ref: rail_ref.clone(),
                    code: "debit_returned".into(),
                }],
            },
        )
        .await
        .expect("process");
    }
    let (due_after, charged_after) = flow_counters(&app, &fid).await;
    // the $120 capture re-opened once, plus the 30 s booked when the failure paused the flow
    assert_eq!(due_after - due_before, 12_100, "re-opened once, not twice");
    assert_eq!(charged_after, 0);
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_cap_reached_after_a_short_pause_closes_exactly_at_the_cap() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    // $100/h is 25/9 nanominor per ns: the cap instant rounds up and accrual there passes the cap
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("100.00"), "cap": { "amount": "50.00", "currency": "USD" } }),
        None,
    )
    .await
    .expect("open");
    let fid = f["id"].as_str().expect("id").to_string();
    advance(&app, &w, "2026-11-02T09:00:10Z").await;
    flows::pause(&app, &w.actor, &fid).await.expect("pause");
    advance(&app, &w, "2026-11-02T09:00:17Z").await;
    flows::resume(&app, &w.actor, &fid).await.expect("resume");
    advance(&app, &w, "2026-11-02T10:00:00Z").await;
    let f = flows::get(&app, &w.actor, &fid, false).await.expect("get");
    assert_eq!(f["status"], "closed", "{f}");
    assert_eq!(f["settled"]["amount"], "50.00");
    assert_eq!(f["charged"]["amount"], "50.00");
    ledger_clean(&app).await;
}

#[tokio::test]
async fn an_idempotency_key_in_flight_is_refused_not_run_twice() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let body = br#"{"payer":"x"}"#;
    let first = ever_pay_action::idempotency::claim(
        &app,
        w.actor.account_id,
        "k-1",
        "POST",
        "/v1/flows",
        body,
    )
    .await
    .expect("claim");
    assert!(first.is_none(), "the first request runs");
    let second = ever_pay_action::idempotency::claim(
        &app,
        w.actor.account_id,
        "k-1",
        "POST",
        "/v1/flows",
        body,
    )
    .await;
    assert!(
        matches!(&second, Err(e) if e.to_string().contains("still running")),
        "{second:?}"
    );
}

#[tokio::test]
async fn a_capped_flow_holds_no_more_than_its_cap() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00"), "cap": { "amount": "45.00", "currency": "USD" } }),
        None,
    )
    .await
    .expect("open");
    assert_eq!(f["status"], "active");
    let fid = f["id"].as_str().expect("id").to_string();
    let ch = charges_of(&flows::charges(&app, &w.actor, &fid).await.expect("charges"));
    let auth = ch
        .iter()
        .find(|c| c.0 == "authorize" && c.1 == "succeeded")
        .expect("authorization");
    assert_eq!(auth.2, 4_500, "the cap, not the $120 block");
    advance(&app, &w, "2026-11-02T10:00:00Z").await;
    let f = flows::get(&app, &w.actor, &fid, false).await.expect("get");
    assert_eq!(f["status"], "closed");
    assert_eq!(f["sync"]["state"], "closed");
    assert_eq!(f["charged"]["amount"], "45.00");
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_scheduled_flow_accrues_from_its_start_not_from_when_the_worker_ran() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00"), "starts_at": "2026-11-02T09:30:00Z" }),
        None,
    )
    .await
    .expect("open");
    let fid = f["id"].as_str().expect("id").to_string();
    // the clock jumps past the start; the start job runs late, at 10:00
    advance(&app, &w, "2026-11-02T10:00:00Z").await;
    let f = flows::get(&app, &w.actor, &fid, false).await.expect("get");
    assert_eq!(f["status"], "active", "{f}");
    assert_eq!(
        f["accrued"]["amount"], "60.00",
        "30 minutes at $120/h, counted from starts_at"
    );
    ledger_clean(&app).await;
}

#[tokio::test]
async fn revoking_a_mandate_stops_its_flows_and_refuses_raises() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let m = ever_pay_action::mandates::create(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "max_rate": usd("200.00") }),
    )
    .await
    .expect("mandate");
    let mid = m["id"].as_str().expect("mandate id").to_string();
    let f = flows::open(
        &app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00"), "mandate": mid }),
        None,
    )
    .await
    .expect("open");
    let fid = f["id"].as_str().expect("id").to_string();
    assert_eq!(f["status"], "active");
    advance(&app, &w, "2026-11-02T09:10:00Z").await;
    ever_pay_action::mandates::revoke(&app, &w.actor, &mid)
        .await
        .expect("revoke");
    let f = flows::get(&app, &w.actor, &fid, false).await.expect("get");
    assert_eq!(f["status"], "paused", "the kill switch stops the flow: {f}");
    assert_eq!(f["paused_reason"], "mandate_revoked");
    let raise = flows::set_rate(&app, &w.actor, &fid, &json!({ "rate": usd("150.00") })).await;
    assert!(raise.is_err(), "no raise under a revoked mandate");
    ledger_clean(&app).await;
}

// ── refunds under races and crashes; one open flow per unique reference ───────────────────────

/// The capture of a closed $120/h flow that ran 30 minutes ($60.00), for the refund tests.
async fn captured_charge(app: &App, w: &World) -> String {
    let f = flows::open(
        app,
        &w.actor,
        &json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00") }),
        None,
    )
    .await
    .expect("open");
    let fid = f["id"].as_str().expect("id").to_string();
    advance(app, w, "2026-11-02T09:30:00Z").await;
    flows::close(app, &w.actor, &fid).await.expect("close");
    let ch = flows::charges(app, &w.actor, &fid).await.expect("charges");
    ch["data"]
        .as_array()
        .expect("data")
        .iter()
        .find(|c| c["kind"] == "capture" && c["status"] == "succeeded")
        .expect("capture")["id"]
        .as_str()
        .expect("id")
        .to_string()
}

async fn refunded_minor(app: &App, charge: &str) -> i64 {
    let cid = ever_pay_action::parse_id(IdKind::Charge, charge).expect("chg");
    sqlx::query_scalar("select coalesce(sum(amount_minor),0)::bigint from ever_pay_refund where charge_id = $1 and status = 'succeeded'")
        .bind(cid)
        .fetch_one(&app.pool)
        .await
        .expect("refunded")
}

#[tokio::test]
async fn two_refunds_racing_on_one_charge_book_exactly_what_they_report() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    // two refunds that both fit: before the claim they planned from the same total, shared the
    // provider key `rf:<charge>:0`, and the second booked $5.00 that never moved
    let (ten, fifteen) = (json!({ "amount": "10.00" }), json!({ "amount": "15.00" }));
    let (a, b) = tokio::join!(
        rails::refund(&app, &w.actor, &cap, &ten, None),
        rails::refund(&app, &w.actor, &cap, &fifteen, None),
    );
    let mut reported = 0;
    let mut refused = Vec::new();
    for (r, amount) in [(a, "10.00"), (b, "15.00")] {
        match r {
            Ok(v) => {
                assert_eq!(v["status"], "succeeded");
                reported += v["amount"]["minor"].as_i64().expect("minor");
            }
            Err(EverPayError::Conflict { slug, .. }) if slug == "refund_in_progress" => {
                refused.push(amount);
            }
            Err(e) => panic!("unexpected refusal: {e}"),
        }
    }
    assert_eq!(
        refunded_minor(&app, &cap).await,
        reported,
        "booked refunds are exactly the refunds reported as succeeded"
    );
    // the one refused "not now" goes through when sent again
    for amount in refused {
        rails::refund(&app, &w.actor, &cap, &json!({ "amount": amount }), None)
            .await
            .expect("refund sent again");
    }
    assert_eq!(refunded_minor(&app, &cap).await, 2_500);
    ledger_clean(&app).await;
}

#[test]
fn a_refund_in_progress_is_not_kept_under_the_idempotency_key() {
    assert!(EverPayError::conflict("refund_in_progress", "x").is_retry_later());
    assert!(EverPayError::conflict("refund_pending", "x").is_retry_later());
    assert!(!EverPayError::conflict("charge_not_refundable", "x").is_retry_later());
    assert!(!EverPayError::invalid("amount", "at most $1.00 can be refunded").is_retry_later());
    // a reused key's refusal is not kept either: it would lock the key's own request out
    assert!(!EverPayError::conflict("idempotency_key_reused", "x").is_kept_under_idempotency_key());
    assert!(!EverPayError::conflict("refund_pending", "x").is_kept_under_idempotency_key());
    assert!(EverPayError::conflict("charge_not_refundable", "x").is_kept_under_idempotency_key());
    // only a database that is briefly unavailable is "send it again"
    assert!(ever_pay_db::db_err(sqlx::Error::PoolTimedOut).is_transient_database());
    assert!(!ever_pay_db::db_err(sqlx::Error::RowNotFound).is_transient_database());
    assert!(!EverPayError::internal("ledger account in another currency").is_transient_database());
}

#[tokio::test]
async fn a_unique_reference_holds_one_open_flow_until_it_closes() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let body = json!({
        "payer": w.payer, "payee": w.payee, "rate": usd("120.00"),
        "reference": "slot_42", "unique_reference": true,
    });
    // two opens racing under different keys: exactly one flow
    let (a, b) = tokio::join!(
        flows::open(&app, &w.actor, &body, None),
        flows::open(&app, &w.actor, &body, None),
    );
    let (opened, refused) = match (a, b) {
        (Ok(f), Err(e)) | (Err(e), Ok(f)) => (f, e),
        (Ok(_), Ok(_)) => panic!("two open flows share one unique reference"),
        (Err(x), Err(y)) => panic!("both refused: {x} / {y}"),
    };
    let fid = opened["id"].as_str().expect("id").to_string();
    match refused {
        EverPayError::Conflict { slug, extra, .. } => {
            assert_eq!(slug, "flow_reference_in_use");
            assert_eq!(
                extra["flow"],
                fid.as_str(),
                "the refusal names the flow to adopt"
            );
        }
        e => panic!("unexpected refusal: {e}"),
    }
    // without a reference there is nothing to be unique on
    let bare = json!({ "payer": w.payer, "payee": w.payee, "rate": usd("120.00"), "unique_reference": true });
    assert!(matches!(
        flows::open(&app, &w.actor, &bare, None).await,
        Err(EverPayError::Invalid { .. })
    ));
    // a closed flow frees its reference
    flows::close(&app, &w.actor, &fid).await.expect("close");
    flows::open(&app, &w.actor, &body, None)
        .await
        .expect("open again after the close");
    ledger_clean(&app).await;
}

/// Leave the charge as a refund that died between the rail call and the booking would: claimed
/// long ago, with its plan written and nothing booked.
async fn leave_a_dead_refund(app: &App, charge: &str, amount: i64, key: Option<&str>) {
    let cid = ever_pay_action::parse_id(IdKind::Charge, charge).expect("chg");
    sqlx::query(
        "update ever_pay_charge set refunding_at = now() - interval '6 minutes',
           refunding_from = 0, refunding_amount = $2, refunding_requested = $2, refunding_key = $3,
           refunding_provider_key = 'rf:' || id::text || ':0:' || $2::text
           where id = $1",
    )
    .bind(cid)
    .bind(amount)
    .bind(key)
    .execute(&app.pool)
    .await
    .expect("dead refund");
    // the process died before the booking committed, so no answer was kept under the key either
    sqlx::query("delete from ever_pay_refund_result where charge_id = $1")
        .bind(cid)
        .execute(&app.pool)
        .await
        .expect("no kept answer");
}

#[tokio::test]
async fn a_refund_sent_again_after_its_first_try_died_is_finished_not_made_twice() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    // the first try moved $10.00 and the provider's `charge.refunded` booked it, but the process
    // died before it cleared its plan
    rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "10.00" }),
        Some("key-1"),
    )
    .await
    .expect("first try");
    leave_a_dead_refund(&app, &cap, 1_000, Some("key-1")).await;
    // the same request again (same Idempotency-Key): it finishes the $10.00 under its own
    // provider key; it does not plan a second one from the total that now shows the first
    let r = rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "10.00" }),
        Some("key-1"),
    )
    .await
    .expect("sent again");
    assert_eq!(r["amount"]["minor"], 1_000);
    assert_eq!(
        refunded_minor(&app, &cap).await,
        1_000,
        "one $10.00 refund, not two"
    );
    ledger_clean(&app).await;
}

#[tokio::test]
async fn another_refund_finishes_a_dead_one_first_then_is_sent_again_for_its_own() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    leave_a_dead_refund(&app, &cap, 1_000, Some("key-1")).await;
    let body = json!({ "amount": "5.00" });
    // one rail call per request: the dead $10.00 is finished, and this one is "send it again"
    match rails::refund(&app, &w.actor, &cap, &body, Some("key-2")).await {
        Err(e @ EverPayError::Conflict { .. }) => {
            assert!(e.is_retry_later(), "{e}");
            assert_eq!(e.slug(), "refund_in_progress");
        }
        other => panic!("expected refund_in_progress: {other:?}"),
    }
    assert_eq!(refunded_minor(&app, &cap).await, 1_000, "the dead $10.00");
    let r = rails::refund(&app, &w.actor, &cap, &body, Some("key-2"))
        .await
        .expect("a different refund, sent again");
    assert_eq!(r["amount"]["minor"], 500);
    assert_eq!(
        refunded_minor(&app, &cap).await,
        1_500,
        "the dead $10.00, then this $5.00"
    );
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_fresh_refund_claim_refuses_a_second_refund_and_a_stale_one_is_taken_over() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    let cid = ever_pay_action::parse_id(IdKind::Charge, &cap).expect("chg");
    let claim_at = |age_s: f64| {
        let pool = app.pool.clone();
        async move {
            sqlx::query(
                "update ever_pay_charge set refunding_at = now() - make_interval(secs => $2) where id = $1",
            )
            .bind(cid)
            .bind(age_s)
            .execute(&pool)
            .await
            .expect("claim");
        }
    };
    let body = json!({ "amount": "1.00" });
    claim_at(0.0).await;
    match rails::refund(&app, &w.actor, &cap, &body, None).await {
        Err(EverPayError::Conflict { slug, .. }) => assert_eq!(slug, "refund_in_progress"),
        other => panic!("a running refund must refuse a second: {other:?}"),
    }
    claim_at(240.0).await;
    assert!(
        rails::refund(&app, &w.actor, &cap, &body, None)
            .await
            .is_err(),
        "four minutes is still inside the window"
    );
    claim_at(360.0).await;
    rails::refund(&app, &w.actor, &cap, &body, None)
        .await
        .expect("a stale claim is taken over");
    assert_eq!(refunded_minor(&app, &cap).await, 100);
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_refund_the_provider_did_not_confirm_is_sent_again_and_made_once() {
    let Some((app, faults)) = app_with_refund_faults().await else {
        return;
    };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    let body = json!({ "amount": "10.00" });
    faults
        .transient
        .store(1, std::sync::atomic::Ordering::SeqCst);
    // the provider's answer is unknown: "send it again", never a 502 an Idempotency-Key would keep
    match rails::refund(&app, &w.actor, &cap, &body, Some("key-1")).await {
        Err(e @ EverPayError::Conflict { .. }) => {
            assert!(e.is_retry_later(), "{e}");
            assert!(e.to_string().contains("not confirmed"), "{e}");
        }
        other => panic!("expected refund_pending: {other:?}"),
    }
    assert_eq!(
        refunded_minor(&app, &cap).await,
        0,
        "nothing booked while unconfirmed"
    );
    // the same request again finishes the saved plan: one $10.00 refund
    let r = rails::refund(&app, &w.actor, &cap, &body, Some("key-1"))
        .await
        .expect("sent again");
    assert_eq!(r["amount"]["minor"], 1_000);
    assert_eq!(refunded_minor(&app, &cap).await, 1_000);
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_refund_another_request_finished_is_handed_back_to_its_own_key_not_made_again() {
    let Some((app, faults)) = app_with_refund_faults().await else {
        return;
    };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    let a = json!({ "amount": "3.00" });
    let b = json!({ "amount": "5.00" });
    // A: the provider does not confirm; its plan stays and the answer is "send it again"
    faults
        .transient
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let pending = rails::refund(&app, &w.actor, &cap, &a, Some("key-a"))
        .await
        .expect_err("unconfirmed");
    assert_eq!(pending.slug(), "refund_pending");
    // B, under its own key, finishes A's plan first and is itself "send it again"
    let first_b = rails::refund(&app, &w.actor, &cap, &b, Some("key-b"))
        .await
        .expect_err("finished A first");
    assert_eq!(first_b.slug(), "refund_in_progress");
    assert_eq!(refunded_minor(&app, &cap).await, 300, "A's $3.00, once");
    // A sent again: no plan is left, and its refund is handed back instead of made a second time
    let ra = rails::refund(&app, &w.actor, &cap, &a, Some("key-a"))
        .await
        .expect("A sent again");
    assert_eq!(ra["amount"]["minor"], 300);
    assert_eq!(
        refunded_minor(&app, &cap).await,
        300,
        "A was not made twice"
    );
    // the same key with another amount is a reused key, not a new refund
    let reused = rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "4.00" }),
        Some("key-a"),
    )
    .await
    .expect_err("reused key");
    assert_eq!(reused.slug(), "idempotency_key_reused");
    // so is "the rest" under a key that asked for $3.00
    let rest = rails::refund(&app, &w.actor, &cap, &json!({}), Some("key-a"))
        .await
        .expect_err("reused key, no amount");
    assert_eq!(rest.slug(), "idempotency_key_reused");
    // B sent again makes its own $5.00
    let rb = rails::refund(&app, &w.actor, &cap, &b, Some("key-b"))
        .await
        .expect("B sent again");
    assert_eq!(rb["amount"]["minor"], 500);
    assert_ne!(rb["id"], ra["id"]);
    assert_eq!(refunded_minor(&app, &cap).await, 800);
    ledger_clean(&app).await;
}

#[tokio::test]
async fn finishing_another_requests_refund_never_answers_with_its_outcome() {
    let Some((app, faults)) = app_with_refund_faults().await else {
        return;
    };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    let a = json!({ "amount": "3.00" });
    let b = json!({ "amount": "5.00" });
    faults
        .transient
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let pending = rails::refund(&app, &w.actor, &cap, &a, Some("key-a"))
        .await
        .expect_err("unconfirmed");
    assert_eq!(pending.slug(), "refund_pending");
    // the provider then refuses A's refund while B is the one finishing it: B's answer is still
    // "send it again", never A's refusal, which an Idempotency-Key would keep for B
    faults
        .refusals
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let first_b = rails::refund(&app, &w.actor, &cap, &b, Some("key-b"))
        .await
        .expect_err("finished A first");
    assert_eq!(first_b.slug(), "refund_in_progress");
    assert!(first_b.is_retry_later());
    assert_eq!(
        refunded_minor(&app, &cap).await,
        0,
        "A was refused: nothing moved"
    );
    // B sent again makes its own $5.00; A sent again plans its $3.00 afresh
    let rb = rails::refund(&app, &w.actor, &cap, &b, Some("key-b"))
        .await
        .expect("B sent again");
    assert_eq!(rb["amount"]["minor"], 500);
    let ra = rails::refund(&app, &w.actor, &cap, &a, Some("key-a"))
        .await
        .expect("A sent again");
    assert_eq!(ra["amount"]["minor"], 300);
    assert_eq!(refunded_minor(&app, &cap).await, 800);
    ledger_clean(&app).await;
}

#[tokio::test]
async fn a_plan_saved_by_the_previous_version_is_resent_under_the_key_it_was_sent_under() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    let cid = ever_pay_action::parse_id(IdKind::Charge, &cap).expect("chg");
    // the previous version saved neither what was asked for nor the provider key
    sqlx::query(
        "update ever_pay_charge set refunding_at = now() - interval '6 minutes',
           refunding_from = 0, refunding_amount = 1000, refunding_key = 'key-old' where id = $1",
    )
    .bind(cid)
    .execute(&app.pool)
    .await
    .expect("old plan");
    // its own request, sent again with an explicit amount, is not a reused key
    let r = rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "10.00" }),
        Some("key-old"),
    )
    .await
    .expect("old plan finished");
    assert_eq!(r["amount"]["minor"], 1_000);
    assert_eq!(refunded_minor(&app, &cap).await, 1_000);
    // and the provider was called under the key the previous version used
    let keys: Vec<String> =
        sqlx::query_scalar("select idempotency_key from ever_pay_refund where charge_id = $1")
            .bind(cid)
            .fetch_all(&app.pool)
            .await
            .expect("refund keys");
    assert_eq!(keys, vec![format!("rf:{cid}:0")]);
    ledger_clean(&app).await;
}

#[tokio::test]
async fn an_amount_that_is_not_a_decimal_string_is_refused_never_read_as_the_rest() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    for amount in [json!(10), json!({ "minor": 1000, "currency": "usd" })] {
        let e = rails::refund(&app, &w.actor, &cap, &json!({ "amount": amount }), None)
            .await
            .expect_err("refused");
        assert_eq!(e.slug(), "invalid_request", "{e}");
    }
    assert_eq!(refunded_minor(&app, &cap).await, 0, "nothing refunded");
}

#[tokio::test]
async fn a_failure_before_the_provider_is_called_leaves_no_plan_and_never_ends_a_saved_one() {
    let Some(app) = app().await else { return };
    let w = world(&app, "4242424242424242", "2026-11-02T09:00:00Z").await;
    let cap = captured_charge(&app, &w).await;
    let cid = ever_pay_action::parse_id(IdKind::Charge, &cap).expect("chg");
    let rail: String = sqlx::query_scalar("select rail from ever_pay_charge where id = $1")
        .bind(cid)
        .fetch_one(&app.pool)
        .await
        .expect("rail");
    let set_rail = |r: String| {
        let pool = app.pool.clone();
        async move {
            sqlx::query("update ever_pay_charge set rail = $2 where id = $1")
                .bind(cid)
                .bind(r)
                .execute(&pool)
                .await
                .expect("set rail");
        }
    };
    let plans = || {
        let pool = app.pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "select count(*) from ever_pay_charge where id = $1 and refunding_from is not null",
            )
            .bind(cid)
            .fetch_one(&pool)
            .await
            .expect("plans")
        }
    };
    set_rail("not-a-rail".into()).await;
    // a new refund is refused before anything is saved
    let e = rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "3.00" }),
        Some("key-a"),
    )
    .await
    .expect_err("no rail");
    assert_eq!(e.slug(), "rail_not_configured");
    assert_eq!(plans().await, 0, "no plan left unsent");
    // a saved plan that cannot be sent is never ended by a final refusal, its own or another's:
    // its own request is "send it again" (its money may have moved on an earlier try), another
    // request is told no refund was made for it
    leave_a_dead_refund(&app, &cap, 300, Some("key-a")).await;
    let own = rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "3.00" }),
        Some("key-a"),
    )
    .await
    .expect_err("cannot be sent");
    assert_eq!(own.slug(), "refund_pending");
    assert!(!own.is_kept_under_idempotency_key());
    let other = rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "5.00" }),
        Some("key-b"),
    )
    .await
    .expect_err("cannot be sent");
    assert_eq!(other.slug(), "refund_stuck");
    assert_eq!(plans().await, 1, "the plan stays");
    // once the rail is back, its own request finishes it: one $3.00 refund
    set_rail(rail).await;
    let r = rails::refund(
        &app,
        &w.actor,
        &cap,
        &json!({ "amount": "3.00" }),
        Some("key-a"),
    )
    .await
    .expect("finished");
    assert_eq!(r["amount"]["minor"], 300);
    assert_eq!(refunded_minor(&app, &cap).await, 300);
    assert_eq!(plans().await, 0);
    ledger_clean(&app).await;
}
