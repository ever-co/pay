// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-db` — the pool, the migrations (as data, embedded), the transactional outbox and the
//! job table (spec 001 FR-003). Events reach the outside only after commit; jobs are claimed with
//! `FOR UPDATE SKIP LOCKED` exactly once.

use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgConnection, PgPool, Row};
use std::str::FromStr;
use std::time::Duration as StdDuration;
use uuid::Uuid;

use ever_pay_core::{EverPayError, Result};

mod migrations;

pub use migrations::{REWORDED, Reworded, migrate};
pub use sqlx;

/// Map a sqlx error into the domain error.
pub fn db_err(e: sqlx::Error) -> EverPayError {
    if is_transient(&e) {
        EverPayError::Internal(format!("{}{e}", ever_pay_core::TRANSIENT_DATABASE))
    } else {
        EverPayError::Internal(format!("database: {e}"))
    }
}

/// A failure the same statement may not meet again: the pool or the connection, a serialization
/// failure, a deadlock, a server shutting down or out of connection slots.
fn is_transient(e: &sqlx::Error) -> bool {
    match e {
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_) => true,
        sqlx::Error::Database(d) => d.code().is_some_and(|c| {
            matches!(
                c.as_ref(),
                "40001" | "40P01" | "53300" | "57P01" | "57P02" | "57P03"
            ) || c.starts_with("08")
        }),
        _ => false,
    }
}

/// Connect a pool. Postgres unavailable at boot is a clear error, never a half-boot.
pub async fn connect(url: &str, max: u32) -> Result<PgPool> {
    // a migration on an empty database takes about two seconds; sqlx would log its whole SQL as
    // a slow statement at every boot, so only statements slower than five seconds are reported
    let opts = PgConnectOptions::from_str(url)
        .map_err(|e| EverPayError::Internal(format!("bad DATABASE_URL: {e}")))?
        .log_slow_statements(log::LevelFilter::Warn, StdDuration::from_secs(5));
    PgPoolOptions::new()
        .max_connections(max)
        // behind a session pooler every open connection holds a server connection on a shared
        // Postgres: give idle ones back quickly
        .min_connections(0)
        .idle_timeout(StdDuration::from_secs(30))
        .acquire_timeout(StdDuration::from_secs(10))
        .connect_with(opts)
        .await
        .map_err(|e| EverPayError::Internal(format!("cannot reach Postgres: {e}")))
}

/// Append an event to the outbox inside the caller's transaction.
pub async fn outbox(
    conn: &mut PgConnection,
    id: Uuid,
    account_id: Option<Uuid>,
    topic: &str,
    kind: &str,
    payload: &Value,
) -> Result<()> {
    sqlx::query("insert into ever_pay_outbox (id, account_id, topic, type, payload) values ($1, $2, $3, $4, $5)")
        .bind(id)
        .bind(account_id)
        .bind(topic)
        .bind(kind)
        .bind(payload)
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// A job row.
#[derive(Debug, Clone)]
pub struct Job {
    /// Id.
    pub id: Uuid,
    /// Kind (`block_boundary`, `window_charge`, `flow_stop`, `checkpoint`, `webhook_delivery`, …).
    pub kind: String,
    /// Subject (the flow id, the pair id, the delivery id).
    pub subject: String,
    /// When it is due, ns.
    pub run_at_ns: i64,
    /// The test clock it is bound to, if any.
    pub test_clock_id: Option<Uuid>,
    /// Payload.
    pub payload: Value,
    /// Attempts so far.
    pub attempts: i32,
}

/// Upsert a job keyed `(kind, subject)`: at most one per subject; a re-schedule moves `run_at`.
pub async fn schedule(
    conn: &mut PgConnection,
    id: Uuid,
    kind: &str,
    subject: &str,
    run_at_ns: i64,
    test_clock_id: Option<Uuid>,
    payload: &Value,
) -> Result<()> {
    sqlx::query(
        "insert into ever_pay_job (id, kind, subject, run_at_ns, test_clock_id, payload) values ($1,$2,$3,$4,$5,$6)
         on conflict (kind, subject) do update set run_at_ns = excluded.run_at_ns, payload = excluded.payload,
           test_clock_id = excluded.test_clock_id, claimed_at = null, claimed_by = null, attempts = 0, last_error = null",
    )
    .bind(id)
    .bind(kind)
    .bind(subject)
    .bind(run_at_ns)
    .bind(test_clock_id)
    .bind(payload)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Remove a job (a flow closed, so its stop job no longer applies).
pub async fn unschedule(conn: &mut PgConnection, kind: &str, subject: &str) -> Result<()> {
    sqlx::query("delete from ever_pay_job where kind = $1 and subject = $2")
        .bind(kind)
        .bind(subject)
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

fn job_from_row(r: &sqlx::postgres::PgRow) -> Result<Job> {
    Ok(Job {
        id: r.try_get("id").map_err(db_err)?,
        kind: r.try_get("kind").map_err(db_err)?,
        subject: r.try_get("subject").map_err(db_err)?,
        run_at_ns: r.try_get("run_at_ns").map_err(db_err)?,
        test_clock_id: r.try_get("test_clock_id").map_err(db_err)?,
        payload: r.try_get("payload").map_err(db_err)?,
        attempts: r.try_get("attempts").map_err(db_err)?,
    })
}

/// Claim up to `limit` real-time jobs due at `now_ns` (never clock-bound ones). A claim older than
/// `stale_after_s` is considered abandoned and may be re-claimed.
pub async fn claim_due(
    pool: &PgPool,
    now_ns: i64,
    limit: i64,
    worker: &str,
    stale_after_s: i64,
) -> Result<Vec<Job>> {
    let rows = sqlx::query(
        "update ever_pay_job set claimed_at = now(), claimed_by = $3, attempts = attempts + 1
         where id in (select id from ever_pay_job
                      where test_clock_id is null and run_at_ns <= $1
                        and (claimed_at is null or claimed_at < now() - ($4::bigint * interval '1 second'))
                      order by run_at_ns limit $2 for update skip locked)
         returning id, kind, subject, run_at_ns, test_clock_id, payload, attempts",
    )
    .bind(now_ns)
    .bind(limit)
    .bind(worker)
    .bind(stale_after_s)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(job_from_row).collect()
}

/// The earliest clock-bound job due at or before `until_ns` on a test clock, claimed.
pub async fn claim_next_clock_job(
    pool: &PgPool,
    clock: Uuid,
    until_ns: i64,
) -> Result<Option<Job>> {
    let row = sqlx::query(
        "update ever_pay_job set claimed_at = now(), claimed_by = 'test-clock', attempts = attempts + 1
         where id = (select id from ever_pay_job where test_clock_id = $1 and run_at_ns <= $2 and claimed_at is null
                     order by run_at_ns, kind, subject limit 1 for update skip locked)
         returning id, kind, subject, run_at_ns, test_clock_id, payload, attempts",
    )
    .bind(clock)
    .bind(until_ns)
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    row.as_ref().map(job_from_row).transpose()
}

/// Finish a job: delete it unless it was re-scheduled meanwhile (its `run_at` moved past the claim).
pub async fn complete(pool: &PgPool, job: &Job) -> Result<()> {
    sqlx::query(
        "delete from ever_pay_job where id = $1 and run_at_ns = $2 and claimed_at is not null",
    )
    .bind(job.id)
    .bind(job.run_at_ns)
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// A job failed: back off and release the claim.
pub async fn fail(pool: &PgPool, job: &Job, error: &str, retry_at_ns: i64) -> Result<()> {
    sqlx::query("update ever_pay_job set claimed_at = null, claimed_by = null, last_error = $2, run_at_ns = $3 where id = $1")
        .bind(job.id)
        .bind(error)
        .bind(retry_at_ns)
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// Throwaway test databases: create `ever_pay_test_<random>` on the server in `EVER_PAY_TEST_DATABASE_URL`
/// (or `postgres://postgres:postgres@127.0.0.1:55490/postgres`), migrate it, return its pool. Tests
/// call this and skip when no server answers, unless `EVER_PAY_REQUIRE_DB_TESTS=1` (CI), where a
/// missing database is a failure.
pub async fn test_pool() -> Option<PgPool> {
    let base = std::env::var("EVER_PAY_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:55490/postgres".into());
    let require = std::env::var("EVER_PAY_REQUIRE_DB_TESTS").is_ok_and(|v| v == "1");
    let admin = match connect(&base, 2).await {
        Ok(p) => p,
        Err(e) => {
            assert!(!require, "EVER_PAY_REQUIRE_DB_TESTS=1 but no database: {e}");
            return None;
        }
    };
    let name = format!("ever_pay_test_{}", Uuid::new_v4().simple());
    if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}")))
        .execute(&admin)
        .await
    {
        assert!(!require, "cannot create a test database: {e}");
        return None;
    }
    let url = match base.rfind('/') {
        Some(i) => format!("{}/{}", &base[..i], name),
        None => return None,
    };
    let pool = connect(&url, 8).await.ok()?;
    if let Err(e) = migrate(&pool).await {
        panic!("migrations failed on a fresh database: {e}");
    }
    Some(pool)
}
