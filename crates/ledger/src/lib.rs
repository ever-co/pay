// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-ledger` — the double-entry ledger that cannot lie (doc 05, spec 001 US3).
//!
//! Append-only (triggers refuse UPDATE/DELETE), zero-sum in one currency per entry (a deferred
//! constraint trigger checks it at commit), and **hash-chained per shard**: the shard is the payer
//! id for every entry that names a payer, else `platform` (doc 05 §6). The single committer of a
//! shard holds `pg_advisory_xact_lock(hashtext('ledger:' || shard))`. Corrections are compensating
//! entries naming the entry they correct, never edits. Only the engine and rail event handlers
//! post; a plugin can never reach this crate.

use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Row};
use std::collections::BTreeMap;
use uuid::Uuid;

use ever_pay_core::{Currency, EverPayError, Result};
use ever_pay_db::db_err;

/// What a positive balance means for an account (doc 05 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountKind {
    /// Debit-normal: money held.
    Asset,
    /// Credit-normal: money owed.
    Liability,
    /// Credit-normal: earned.
    Revenue,
    /// Debit-normal: spent.
    Expense,
    /// FX halves.
    Clearing,
    /// Profit and loss.
    Pnl,
    /// Facts the ledger holds no money for (accrual not yet charged, a payee's own balance).
    Memo,
}

impl AccountKind {
    /// Column value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Liability => "liability",
            Self::Revenue => "revenue",
            Self::Expense => "expense",
            Self::Clearing => "clearing",
            Self::Pnl => "pnl",
            Self::Memo => "memo",
        }
    }
}

/// One signed leg: debit positive, credit negative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posting {
    /// Account key (`due:{payer}:{payee}`, `earned:{payee}`, `fees:ever@{shard}`, …).
    pub account: String,
    /// The account's kind (fixed at first use).
    pub kind: AccountKind,
    /// Signed minor units.
    pub amount_minor: i64,
}

impl Posting {
    /// A debit (positive).
    pub fn debit(account: impl Into<String>, kind: AccountKind, amount_minor: i64) -> Self {
        Self {
            account: account.into(),
            kind,
            amount_minor,
        }
    }
    /// A credit (negative).
    pub fn credit(account: impl Into<String>, kind: AccountKind, amount_minor: i64) -> Self {
        Self {
            account: account.into(),
            kind,
            amount_minor: -amount_minor,
        }
    }
}

/// An entry to post.
#[derive(Debug, Clone)]
pub struct NewEntry {
    /// Id.
    pub id: Uuid,
    /// Shard: the payer id, or `platform`.
    pub shard: String,
    /// `checkpoint`, `charge_succeeded`, `charge_returned`, `refund`, `fee_reversal`, `adjustment`, …
    pub kind: String,
    /// Free reference (`flow:…`, `charge:…`).
    pub reference: Option<String>,
    /// Unique; a repeat returns the stored entry.
    pub idempotency_key: String,
    /// The effective instant.
    pub occurred_at_ns: i64,
    /// One currency per entry.
    pub currency: Currency,
    /// The legs.
    pub postings: Vec<Posting>,
    /// Explanation (operator adjustments must carry one).
    pub note: Option<String>,
    /// A compensating entry names what it corrects.
    pub corrects: Option<Uuid>,
}

/// A posted entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posted {
    /// Id.
    pub id: Uuid,
    /// Gapless sequence in its shard.
    pub seq: i64,
    /// Whether this call wrote it (false = idempotent replay).
    pub fresh: bool,
}

/// The platform shard.
pub const PLATFORM_SHARD: &str = "platform";

/// The hot account `key` kept per shard (`fees:ever@{shard}`), summed on read (doc 05 §6).
#[must_use]
pub fn hot(key: &str, shard: &str) -> String {
    format!("{key}@{shard}")
}

fn canonical(
    id: Uuid,
    shard: &str,
    seq: i64,
    kind: &str,
    reference: Option<&str>,
    idem: &str,
    occurred: i64,
    currency: &str,
    postings: &[(String, i64)],
) -> Vec<u8> {
    let mut s = format!(
        "{id}|{shard}|{seq}|{kind}|{}|{idem}|{occurred}|{currency}|",
        reference.unwrap_or("")
    );
    for (k, a) in postings {
        s.push_str(k);
        s.push(':');
        s.push_str(&a.to_string());
        s.push(';');
    }
    s.into_bytes()
}

fn chain(prev: Option<&[u8]>, body: &[u8]) -> Vec<u8> {
    let mut h = Sha256::new();
    h.update(prev.unwrap_or(&[]));
    h.update(body);
    h.finalize().to_vec()
}

/// Post an entry inside the caller's transaction. Refuses an empty, unbalanced or zero entry
/// before touching the database; the deferred trigger re-checks at commit.
pub async fn post(conn: &mut PgConnection, e: &NewEntry) -> Result<Posted> {
    if e.postings.len() < 2 {
        return Err(EverPayError::Internal(
            "a ledger entry needs at least two postings".into(),
        ));
    }
    let sum: i128 = e.postings.iter().map(|p| i128::from(p.amount_minor)).sum();
    if sum != 0 {
        return Err(EverPayError::Internal(format!(
            "ledger entry {} does not balance ({sum})",
            e.kind
        )));
    }
    sqlx::query("select pg_advisory_xact_lock(hashtext('ledger:' || $1))")
        .bind(&e.shard)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if let Some(r) =
        sqlx::query("select id, seq from ever_pay_ledger_entry where idempotency_key = $1")
            .bind(&e.idempotency_key)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?
    {
        return Ok(Posted {
            id: r.try_get("id").map_err(db_err)?,
            seq: r.try_get("seq").map_err(db_err)?,
            fresh: false,
        });
    }
    let last = sqlx::query(
        "select seq, hash from ever_pay_ledger_entry where shard = $1 order by seq desc limit 1",
    )
    .bind(&e.shard)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let (seq, prev): (i64, Option<Vec<u8>>) = match last {
        Some(r) => (
            r.try_get::<i64, _>("seq").map_err(db_err)? + 1,
            Some(r.try_get("hash").map_err(db_err)?),
        ),
        None => (1, None),
    };
    let legs: Vec<(String, i64)> = e
        .postings
        .iter()
        .map(|p| (p.account.clone(), p.amount_minor))
        .collect();
    let body = canonical(
        e.id,
        &e.shard,
        seq,
        &e.kind,
        e.reference.as_deref(),
        &e.idempotency_key,
        e.occurred_at_ns,
        e.currency.code(),
        &legs,
    );
    let hash = chain(prev.as_deref(), &body);
    for p in &e.postings {
        sqlx::query("insert into ever_pay_ledger_account (key, kind, currency, shard) values ($1,$2,$3,$4) on conflict (key) do nothing")
            .bind(&p.account)
            .bind(p.kind.as_str())
            .bind(e.currency.code())
            .bind(&e.shard)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
    }
    sqlx::query(
        "insert into ever_pay_ledger_entry (id, shard, seq, kind, reference, idempotency_key, occurred_at_ns, prev_hash, hash, note, corrects_entry_id)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(e.id)
    .bind(&e.shard)
    .bind(seq)
    .bind(&e.kind)
    .bind(&e.reference)
    .bind(&e.idempotency_key)
    .bind(e.occurred_at_ns)
    .bind(prev)
    .bind(&hash)
    .bind(&e.note)
    .bind(e.corrects)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    for (i, p) in e.postings.iter().enumerate() {
        let idx =
            i16::try_from(i).map_err(|_| EverPayError::Internal("too many postings".into()))?;
        sqlx::query("insert into ever_pay_ledger_posting (entry_id, idx, account_key, amount_minor, currency) values ($1,$2,$3,$4,$5)")
            .bind(e.id)
            .bind(idx)
            .bind(&p.account)
            .bind(p.amount_minor)
            .bind(e.currency.code())
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        let r = sqlx::query("update ever_pay_ledger_account set posted_minor = posted_minor + $2, version = version + 1 where key = $1 and currency = $3")
            .bind(&p.account)
            .bind(p.amount_minor)
            .bind(e.currency.code())
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        if r.rows_affected() != 1 {
            return Err(EverPayError::Internal(format!(
                "ledger account {} is in another currency",
                p.account
            )));
        }
    }
    Ok(Posted {
        id: e.id,
        seq,
        fresh: true,
    })
}

/// An account's posted balance (signed; debit positive). Hot accounts are summed across shards by
/// passing the base key with `prefix = true`.
pub async fn balance(conn: &mut PgConnection, key: &str, prefix: bool) -> Result<i64> {
    let row = if prefix {
        sqlx::query("select coalesce(sum(posted_minor),0)::bigint as b from ever_pay_ledger_account where key = $1 or key like $1 || '@%'")
            .bind(key)
            .fetch_one(&mut *conn)
            .await
    } else {
        sqlx::query("select coalesce(sum(posted_minor),0)::bigint as b from ever_pay_ledger_account where key = $1")
            .bind(key)
            .fetch_one(&mut *conn)
            .await
    }
    .map_err(db_err)?;
    row.try_get("b").map_err(db_err)
}

/// One finding of `verify-ledger`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Finding {
    /// The shard.
    pub shard: String,
    /// The sequence, when the finding is about an entry.
    pub seq: Option<i64>,
    /// What is wrong.
    pub problem: String,
}

/// The `verify-ledger` report.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Report {
    /// Shards walked.
    pub shards: usize,
    /// Entries checked.
    pub entries: usize,
    /// Everything that does not hold.
    pub findings: Vec<Finding>,
    /// The head hash of every shard (pin these externally for tamper evidence).
    pub heads: BTreeMap<String, String>,
}

/// Walk every shard: gapless sequences, the hash chain, zero-sum entries, and the running account
/// totals against the postings.
pub async fn verify(pool: &PgPool) -> Result<Report> {
    let mut report = Report::default();
    let shards: Vec<String> =
        sqlx::query_scalar("select distinct shard from ever_pay_ledger_entry order by shard")
            .fetch_all(pool)
            .await
            .map_err(db_err)?;
    report.shards = shards.len();
    for shard in shards {
        let rows = sqlx::query(
            "select e.id, e.seq, e.kind, e.reference, e.idempotency_key, e.occurred_at_ns, e.prev_hash, e.hash,
                    coalesce(json_agg(json_build_array(p.account_key, p.amount_minor, p.currency) order by p.idx) filter (where p.entry_id is not null), '[]') as legs
             from ever_pay_ledger_entry e left join ever_pay_ledger_posting p on p.entry_id = e.id
             where e.shard = $1 group by e.id order by e.seq",
        )
        .bind(&shard)
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
        let mut prev: Option<Vec<u8>> = None;
        let mut expect_seq = 1_i64;
        for r in rows {
            report.entries += 1;
            let id: Uuid = r.try_get("id").map_err(db_err)?;
            let seq: i64 = r.try_get("seq").map_err(db_err)?;
            let kind: String = r.try_get("kind").map_err(db_err)?;
            let reference: Option<String> = r.try_get("reference").map_err(db_err)?;
            let idem: String = r.try_get("idempotency_key").map_err(db_err)?;
            let occurred: i64 = r.try_get("occurred_at_ns").map_err(db_err)?;
            let prev_hash: Option<Vec<u8>> = r.try_get("prev_hash").map_err(db_err)?;
            let hash: Vec<u8> = r.try_get("hash").map_err(db_err)?;
            let legs_json: serde_json::Value = r.try_get("legs").map_err(db_err)?;
            let mut legs: Vec<(String, i64)> = vec![];
            let mut currency = String::new();
            let mut sum: i128 = 0;
            for l in legs_json.as_array().cloned().unwrap_or_default() {
                let k = l
                    .get(0)
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let a = l
                    .get(1)
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or_default();
                currency = l
                    .get(2)
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                sum += i128::from(a);
                legs.push((k, a));
            }
            let mut push = |problem: String| {
                report.findings.push(Finding {
                    shard: shard.clone(),
                    seq: Some(seq),
                    problem,
                })
            };
            if seq != expect_seq {
                push(format!("sequence gap: expected {expect_seq}, found {seq}"));
            }
            if prev_hash != prev {
                push("prev_hash does not link to the previous entry".into());
            }
            let body = canonical(
                id,
                &shard,
                seq,
                &kind,
                reference.as_deref(),
                &idem,
                occurred,
                &currency,
                &legs,
            );
            if chain(prev_hash.as_deref(), &body) != hash {
                push("hash does not match the entry's content (tampered)".into());
            }
            if sum != 0 {
                push(format!("entry does not balance ({sum})"));
            }
            prev = Some(hash);
            expect_seq = seq + 1;
        }
        if let Some(h) = prev {
            report.heads.insert(shard.clone(), hex::encode(h));
        }
    }
    let drift = sqlx::query(
        "select a.key, a.shard, a.posted_minor, coalesce(sum(p.amount_minor),0)::bigint as actual
         from ever_pay_ledger_account a left join ever_pay_ledger_posting p on p.account_key = a.key
         group by a.key having a.posted_minor <> coalesce(sum(p.amount_minor),0)",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    for r in drift {
        let key: String = r.try_get("key").map_err(db_err)?;
        let shard: String = r.try_get("shard").map_err(db_err)?;
        let posted: i64 = r.try_get("posted_minor").map_err(db_err)?;
        let actual: i64 = r.try_get("actual").map_err(db_err)?;
        report.findings.push(Finding {
            shard,
            seq: None,
            problem: format!("account {key} running total {posted} ≠ postings {actual}"),
        });
    }
    Ok(report)
}

/// Create a pending hold (card authorizations are holds, not postings — doc 05 §3).
pub async fn hold(
    conn: &mut PgConnection,
    id: Uuid,
    shard: &str,
    debit: &str,
    credit: &str,
    amount_minor: i64,
    currency: Currency,
    expires_at_ns: i64,
    idem: &str,
) -> Result<()> {
    sqlx::query(
        "insert into ever_pay_ledger_hold (id, shard, debit_key, credit_key, amount_minor, currency, state, expires_at_ns, idempotency_key)
         values ($1,$2,$3,$4,$5,$6,'pending',$7,$8) on conflict (idempotency_key) do nothing",
    )
    .bind(id)
    .bind(shard)
    .bind(debit)
    .bind(credit)
    .bind(amount_minor)
    .bind(currency.code())
    .bind(expires_at_ns)
    .bind(idem)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Post a hold (partially) or void it. A hold posts or voids **once**; a second call is refused.
pub async fn settle_hold(conn: &mut PgConnection, idem: &str, posted_minor: i64) -> Result<()> {
    let r = sqlx::query(
        "update ever_pay_ledger_hold set state = case when $2 > 0 then 'posted' else 'voided' end, posted_minor = $2
         where idempotency_key = $1 and state = 'pending' and $2 <= amount_minor",
    )
    .bind(idem)
    .bind(posted_minor)
    .execute(conn)
    .await
    .map_err(db_err)?;
    if r.rows_affected() != 1 {
        return Err(EverPayError::Internal(format!(
            "hold {idem} is not pending or the amount exceeds it"
        )));
    }
    Ok(())
}
