// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-worker` — the background roles: the job runner (block ends, window ends, stop
//! instants, webhook deliveries, the daily mirror check), the outbox dispatcher, and the hub
//! listener that feeds this node's live stream. Every loop survives errors and keeps going.

use std::time::Duration;

use ever_pay_action::App;

/// Which loops to run.
#[derive(Debug, Clone, Copy, Default)]
pub struct Roles {
    /// Jobs.
    pub worker: bool,
    /// Outbox → webhook deliveries and notices.
    pub webhooks: bool,
    /// Outbox → this node's hub (SSE).
    pub live: bool,
}

/// Seconds past midnight UTC when the daily mirror check runs.
pub const MIRROR_CHECK_AT_S: i64 = 3 * 3_600;

/// Spawn the loops; they run until the process exits.
pub fn spawn(app: &App, roles: Roles) {
    if roles.live {
        tokio::spawn(ever_pay_action::events::run_hub_listener(app.clone()));
    }
    if roles.webhooks {
        let a = app.clone();
        tokio::spawn(async move {
            loop {
                match ever_pay_action::events::dispatch_once(&a).await {
                    Ok(0) => tokio::time::sleep(Duration::from_millis(250)).await,
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "dispatcher");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
        });
    }
    if roles.worker {
        let a = app.clone();
        tokio::spawn(async move {
            let name = format!("worker-{}", std::process::id());
            if let Err(e) = schedule_mirror_check(&a).await {
                tracing::warn!(error = %e, "could not schedule the mirror check");
            }
            loop {
                match ever_pay_action::jobs::tick(&a, &name).await {
                    Ok(0) => tokio::time::sleep(Duration::from_millis(500)).await,
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "job tick");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
        });
    }
}

/// Keep exactly one `mirror_check` job scheduled for the next 03:00 UTC.
pub async fn schedule_mirror_check(app: &App) -> ever_pay_core::Result<()> {
    let now = app.now().ns();
    let day = 86_400_000_000_000_i64;
    let today = now - now.rem_euclid(day);
    let mut at = today + MIRROR_CHECK_AT_S * 1_000_000_000;
    if at <= now {
        at += day;
    }
    let mut conn = app.pool.acquire().await.map_err(ever_pay_db::db_err)?;
    let exists: bool = sqlx::query_scalar("select exists(select 1 from ever_pay_job where kind = 'mirror_check' and subject = 'daily')").fetch_one(&mut *conn).await.map_err(ever_pay_db::db_err)?;
    if !exists {
        ever_pay_db::schedule(
            &mut conn,
            app.new_id(),
            "mirror_check",
            "daily",
            at,
            None,
            &serde_json::json!({}),
        )
        .await?;
    }
    Ok(())
}
