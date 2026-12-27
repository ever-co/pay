// SPDX-License-Identifier: Apache-2.0
//! `Idempotency-Key` on every `POST` (doc 08 §1): the first response is stored for 24 h and
//! replayed; the same key with different parameters is `409 idempotency_key_reused`.

use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

use ever_pay_core::{EverPayError, Result};
use ever_pay_db::db_err;

use crate::App;

/// A stored response.
#[derive(Debug, Clone)]
pub struct Stored {
    /// HTTP status.
    pub status: u16,
    /// Body.
    pub body: Value,
}

fn request_hash(method: &str, path: &str, body: &[u8]) -> Vec<u8> {
    let mut h = Sha256::new();
    h.update(method.as_bytes());
    h.update(b" ");
    h.update(path.as_bytes());
    h.update(b"\n");
    h.update(body);
    h.finalize().to_vec()
}

/// Look up a key: `Ok(Some)` replays, `Ok(None)` proceeds, `Err` refuses a reuse.
pub async fn lookup(
    app: &App,
    account: Uuid,
    key: &str,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<Option<Stored>> {
    if key.len() > 255 {
        return Err(EverPayError::invalid(
            "Idempotency-Key",
            "at most 255 characters",
        ));
    }
    let Some(r) = sqlx::query("select request_hash, status, body from ever_pay_idempotency where account_id = $1 and key = $2 and created_at > now() - interval '24 hours'")
        .bind(account)
        .bind(key)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
    else {
        return Ok(None);
    };
    let h: Vec<u8> = r.try_get("request_hash").map_err(db_err)?;
    if h != request_hash(method, path, body) {
        return Err(EverPayError::conflict(
            "idempotency_key_reused",
            "this Idempotency-Key was used with different parameters",
        ));
    }
    let status: Option<i32> = r.try_get("status").map_err(db_err)?;
    let body: Option<Value> = r.try_get("body").map_err(db_err)?;
    match (status, body) {
        (Some(s), Some(b)) => Ok(Some(Stored {
            status: u16::try_from(s).unwrap_or(200),
            body: b,
        })),
        _ => Err(EverPayError::conflict(
            "idempotency_key_in_flight",
            "a request with this Idempotency-Key is still running",
        )),
    }
}

/// Reserve a key before the request runs, so a retry that arrives while the first is still running
/// gets `409 idempotency_key_in_flight` instead of running twice. A reservation older than five
/// minutes with no stored answer (its process died; no handler waits on a rail that long) may be
/// taken over.
pub async fn claim(
    app: &App,
    account: Uuid,
    key: &str,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<Option<Stored>> {
    if key.len() > 255 {
        return Err(EverPayError::invalid(
            "Idempotency-Key",
            "at most 255 characters",
        ));
    }
    let fresh = sqlx::query(
        "insert into ever_pay_idempotency (account_id, key, request_hash) values ($1,$2,$3)
         on conflict (account_id, key) do update set request_hash = excluded.request_hash, status = null, body = null, created_at = now()
         where ever_pay_idempotency.created_at <= now() - interval '24 hours'
            or (ever_pay_idempotency.status is null and ever_pay_idempotency.created_at < now() - interval '5 minutes'
                and ever_pay_idempotency.request_hash = excluded.request_hash)",
    )
    .bind(account)
    .bind(key)
    .bind(request_hash(method, path, body))
    .execute(&app.pool)
    .await
    .map_err(db_err)?
    .rows_affected()
        == 1;
    if fresh {
        return Ok(None);
    }
    lookup(app, account, key, method, path, body).await
}

/// Give a reserved key back without storing an answer (a `403 confirmation_required` is retried
/// with the approval, under the same key).
pub async fn release(app: &App, account: Uuid, key: &str) -> Result<()> {
    sqlx::query(
        "delete from ever_pay_idempotency where account_id = $1 and key = $2 and status is null",
    )
    .bind(account)
    .bind(key)
    .execute(&app.pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Store the response for replay (5xx included, per the convention).
pub async fn store(
    app: &App,
    account: Uuid,
    key: &str,
    method: &str,
    path: &str,
    body: &[u8],
    status: u16,
    response: &Value,
) -> Result<()> {
    sqlx::query(
        "insert into ever_pay_idempotency (account_id, key, request_hash, status, body) values ($1,$2,$3,$4,$5)
         on conflict (account_id, key) do update set status = excluded.status, body = excluded.body",
    )
    .bind(account)
    .bind(key)
    .bind(request_hash(method, path, body))
    .bind(i32::from(status))
    .bind(response)
    .execute(&app.pool)
    .await
    .map_err(db_err)?;
    Ok(())
}
