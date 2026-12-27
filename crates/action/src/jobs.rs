// SPDX-License-Identifier: Apache-2.0
//! The job runner: one function per job kind, shared by the real-time worker and the test clocks.

use uuid::Uuid;

use ever_pay_core::{EverPayError, Result};
use ever_pay_db::Job;

use crate::App;

fn flow_id(job: &Job) -> Result<Uuid> {
    Uuid::parse_str(&job.subject)
        .map_err(|_| EverPayError::Internal(format!("job {} has a bad subject", job.kind)))
}

/// Run one job. Idempotent: every job re-derives what to do from the current state.
pub async fn run(app: &App, job: &Job) -> Result<()> {
    match job.kind.as_str() {
        "block_end" => crate::flows::block_end(app, flow_id(job)?).await,
        "window_end" => crate::flows::window_end(app, flow_id(job)?).await,
        "flow_stop" => crate::flows::flow_stop(app, flow_id(job)?).await,
        "flow_start" => crate::flows::flow_start(app, flow_id(job)?).await,
        "webhook_delivery" => crate::events::deliver(app, job).await.map(|_| ()),
        "mirror_check" => {
            crate::rails::expiring_methods(app).await?;
            crate::rails::mirror_check(app).await?;
            // re-arm for the next 03:00 UTC; `complete` keeps a job whose run_at moved
            let day = 86_400_000_000_000_i64;
            let now = app.now().ns();
            let next = now - now.rem_euclid(day) + day + 3 * 3_600_000_000_000;
            let mut conn = app.pool.acquire().await.map_err(ever_pay_db::db_err)?;
            ever_pay_db::schedule(
                &mut conn,
                app.new_id(),
                "mirror_check",
                "daily",
                next,
                None,
                &serde_json::json!({}),
            )
            .await
        }
        other => {
            tracing::warn!(kind = other, "unknown job kind; dropped");
            Ok(())
        }
    }
}

/// One worker tick: claim due real-time jobs and run them. Returns how many ran.
pub async fn tick(app: &App, worker: &str) -> Result<usize> {
    let jobs = ever_pay_db::claim_due(&app.pool, app.now().ns(), 50, worker, 300).await?;
    let n = jobs.len();
    for job in jobs {
        match run(app, &job).await {
            Ok(()) => ever_pay_db::complete(&app.pool, &job).await?,
            Err(e) => {
                let backoff = (30_i64 << job.attempts.clamp(0, 10)).min(3_600) * 1_000_000_000;
                tracing::warn!(kind = %job.kind, subject = %job.subject, attempts = job.attempts, error = %e, "job failed; retrying");
                if job.attempts >= 20 {
                    // never dropped (a block_end is money owed): hourly from here, as an error the
                    // admin console and the logs show until someone fixes the cause
                    tracing::error!(kind = %job.kind, subject = %job.subject, attempts = job.attempts, error = %e, "job keeps failing; retrying hourly");
                }
                ever_pay_db::fail(&app.pool, &job, &e.to_string(), app.now().ns() + backoff)
                    .await?;
            }
        }
    }
    Ok(n)
}
