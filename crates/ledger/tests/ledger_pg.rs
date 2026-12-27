// SPDX-License-Identifier: Apache-2.0
//! The ledger cannot lie (spec 001 US3) — on real Postgres, with a known-dirty control per guarantee.

use ever_pay_core::Currency;
use ever_pay_ledger::{AccountKind, NewEntry, Posting, hold, post, settle_hold, verify};
use uuid::Uuid;

fn entry(shard: &str, idem: &str, legs: Vec<Posting>) -> NewEntry {
    NewEntry {
        id: Uuid::new_v4(),
        shard: shard.into(),
        kind: "checkpoint".into(),
        reference: None,
        idempotency_key: idem.into(),
        occurred_at_ns: 1,
        currency: Currency::Usd,
        postings: legs,
        note: None,
        corrects: None,
    }
}

fn checkpoint_legs() -> Vec<Posting> {
    vec![
        Posting::debit("due:p:e", AccountKind::Memo, 2_906),
        Posting::credit("earned:e", AccountKind::Memo, 2_891),
        Posting::credit("fees:ever@p", AccountKind::Revenue, 15),
    ]
}

#[tokio::test]
async fn ledger_guarantees_hold_with_known_dirty_controls() {
    let Some(pool) = ever_pay_db::test_pool().await else {
        return;
    };
    let mut tx = pool.begin().await.expect("tx");
    let a = post(&mut tx, &entry("p", "k1", checkpoint_legs()))
        .await
        .expect("post");
    assert!(a.fresh && a.seq == 1);
    // idempotent replay
    let again = post(&mut tx, &entry("p", "k1", checkpoint_legs()))
        .await
        .expect("replay");
    assert!(!again.fresh && again.id == a.id);
    post(&mut tx, &entry("p", "k2", checkpoint_legs()))
        .await
        .expect("second");
    tx.commit().await.expect("commit");

    let report = verify(&pool).await.expect("verify");
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    assert_eq!(report.entries, 2);

    // known-dirty: an UPDATE is refused by the trigger
    let upd = sqlx::query("update ever_pay_ledger_posting set amount_minor = 1")
        .execute(&pool)
        .await;
    assert!(upd.is_err(), "append-only trigger must refuse updates");
    let del = sqlx::query("delete from ever_pay_ledger_entry")
        .execute(&pool)
        .await;
    assert!(del.is_err(), "append-only trigger must refuse deletes");

    // known-dirty: an unbalanced entry is refused at commit by the deferred trigger
    let mut tx = pool.begin().await.expect("tx");
    let id = Uuid::new_v4();
    sqlx::query("insert into ever_pay_ledger_entry (id, shard, seq, kind, idempotency_key, occurred_at_ns, hash) values ($1, $2, $3, $4, $5, $6, $7)")
        .bind(id).bind("x").bind(1_i64).bind("bad").bind("bad").bind(1_i64).bind(vec![0_u8])
        .execute(&mut *tx).await.expect("insert entry");
    sqlx::query("insert into ever_pay_ledger_posting (entry_id, idx, account_key, amount_minor, currency) values ($1, 0, 'due:p:e', 5, 'USD')")
        .bind(id).execute(&mut *tx).await.expect("insert posting");
    assert!(
        tx.commit().await.is_err(),
        "an unbalanced entry must not commit"
    );

    // known-dirty: tamper with the hash by bypassing the trigger → verify names the shard and seq
    sqlx::query(
        "alter table ever_pay_ledger_entry disable trigger ever_pay_ledger_entry_immutable",
    )
    .execute(&pool)
    .await
    .expect("disable");
    sqlx::query("update ever_pay_ledger_entry set kind = 'tampered' where shard = 'p' and seq = 2")
        .execute(&pool)
        .await
        .expect("tamper");
    sqlx::query("alter table ever_pay_ledger_entry enable trigger ever_pay_ledger_entry_immutable")
        .execute(&pool)
        .await
        .expect("enable");
    let report = verify(&pool).await.expect("verify");
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.shard == "p" && f.seq == Some(2)),
        "{:?}",
        report.findings
    );
}

#[tokio::test]
async fn holds_post_or_void_once() {
    let Some(pool) = ever_pay_db::test_pool().await else {
        return;
    };
    let mut tx = pool.begin().await.expect("tx");
    hold(
        &mut tx,
        Uuid::new_v4(),
        "p",
        "due:p:e",
        "auth:p",
        12_000,
        Currency::Usd,
        10,
        "h1",
    )
    .await
    .expect("hold");
    settle_hold(&mut tx, "h1", 2_906)
        .await
        .expect("post partial");
    assert!(
        settle_hold(&mut tx, "h1", 0).await.is_err(),
        "a hold settles once"
    );
    hold(
        &mut tx,
        Uuid::new_v4(),
        "p",
        "due:p:e",
        "auth:p",
        100,
        Currency::Usd,
        10,
        "h2",
    )
    .await
    .expect("hold");
    assert!(
        settle_hold(&mut tx, "h2", 101).await.is_err(),
        "cannot post above the hold"
    );
    tx.commit().await.expect("commit");
}
