// SPDX-License-Identifier: Apache-2.0
//! Who is acting, and the one authorization function every surface passes through (doc 03 §3).

use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use ever_pay_auth::{KeyKind, hash_token, key_mode};
use ever_pay_core::{EverPayError, Result};
use ever_pay_db::db_err;

use crate::App;

/// What a portal session may read; anything else (events, webhook endpoints, mandates, disputes,
/// test clocks) is the account's, not the party's.
const PORTAL_READS: &[&str] = &[
    "flows",
    "payers",
    "payees",
    "charges",
    "statements",
    "pipes",
    "live",
    "meta",
    "sessions",
];

/// The kind of credential behind an actor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// An API key.
    Key {
        /// Key id.
        id: Uuid,
        /// Kind.
        kind: KeyKind,
        /// Scopes (restricted keys).
        scopes: Vec<String>,
        /// Agent-tagged.
        agent: bool,
        /// Bound mandate.
        mandate: Option<Uuid>,
    },
    /// A dashboard session of a user.
    Session {
        /// The user.
        user_id: Uuid,
        /// The user's e-mail.
        email: String,
    },
    /// A payee's or payer's own portal session.
    Portal {
        /// `payee` | `payer`.
        party_kind: String,
        /// The party.
        party_id: Uuid,
    },
    /// The system itself (jobs, rail events).
    System,
}

/// An authenticated actor.
#[derive(Debug, Clone)]
pub struct Actor {
    /// The tenant.
    pub account_id: Uuid,
    /// Live or test.
    pub livemode: bool,
    /// The credential.
    pub cred: Credential,
}

/// What an action needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Reading the account's objects.
    Read,
    /// Writing them.
    Write,
    /// Moving money on a party's behalf (open/close flows, refunds).
    Money,
    /// Managing keys, webhooks and settings.
    Admin,
}

impl Actor {
    /// The system actor for an account.
    #[must_use]
    pub fn system(account_id: Uuid, livemode: bool) -> Self {
        Self {
            account_id,
            livemode,
            cred: Credential::System,
        }
    }

    /// The JSON recorded in audit rows.
    #[must_use]
    pub fn audit_json(&self) -> Value {
        match &self.cred {
            Credential::Key {
                id, kind, agent, ..
            } => {
                json!({"type":"api_key","id": ever_pay_core::Id(*id).display(ever_pay_core::IdKind::ApiKey),"kind": kind.as_str(),"agent": agent})
            }
            Credential::Session { email, .. } => json!({"type":"user","email": email}),
            Credential::Portal {
                party_kind,
                party_id,
            } => json!({"type":"portal","party_kind": party_kind,"party": party_id}),
            Credential::System => json!({"type":"system"}),
        }
    }

    /// The one authorization function. Publishable keys read only; restricted keys need the scope
    /// (`flows:write`, `payees:read`, …, or `*`); portal sessions see only their own party, checked
    /// by the caller with [`Actor::require_party`].
    pub fn require(&self, need: Need, resource: &str) -> Result<()> {
        match &self.cred {
            Credential::System | Credential::Session { .. } => Ok(()),
            Credential::Key {
                kind: KeyKind::Secret,
                ..
            } => Ok(()),
            Credential::Key {
                kind: KeyKind::Publishable,
                ..
            } => {
                if need == Need::Read && matches!(resource, "sessions" | "live" | "meta") {
                    Ok(())
                } else {
                    Err(EverPayError::Forbidden(
                        "a publishable key can only read hosted sessions and the live stream"
                            .into(),
                    ))
                }
            }
            Credential::Key {
                kind: KeyKind::Restricted,
                scopes,
                ..
            } => {
                let verb = match need {
                    Need::Read => "read",
                    Need::Write | Need::Money => "write",
                    Need::Admin => "admin",
                };
                let want = format!("{resource}:{verb}");
                let ok = scopes.iter().any(|s| {
                    s == "*"
                        || s == &want
                        || (verb == "read" && s == &format!("{resource}:write"))
                        || s == &format!("{resource}:*")
                });
                if ok {
                    Ok(())
                } else {
                    Err(EverPayError::Forbidden(format!(
                        "this key lacks the `{want}` scope"
                    )))
                }
            }
            Credential::Portal { .. } => {
                // a portal reads only party-scoped resources; each handler then checks the party
                // (`require_party`) and list handlers that are not party-scoped call `deny_portal`
                if (need == Need::Read && PORTAL_READS.contains(&resource)) || resource == "portal"
                {
                    Ok(())
                } else {
                    Err(EverPayError::Forbidden(
                        "a portal session can only read its own party".into(),
                    ))
                }
            }
        }
    }

    /// A secret or restricted API key: an integrator's server, not a person at a browser.
    #[must_use]
    pub fn is_server_key(&self) -> bool {
        matches!(
            self.cred,
            Credential::Key {
                kind: KeyKind::Secret | KeyKind::Restricted,
                ..
            }
        )
    }

    /// Refuse a portal session (account-wide lists and objects not scoped to one party).
    pub fn deny_portal(&self) -> Result<()> {
        match &self.cred {
            Credential::Portal { .. } => Err(EverPayError::Forbidden(
                "a portal session can only read its own party".into(),
            )),
            _ => Ok(()),
        }
    }

    /// A portal session may only touch its own party.
    pub fn require_party(&self, kind: &str, id: Uuid) -> Result<()> {
        match &self.cred {
            Credential::Portal {
                party_kind,
                party_id,
            } if party_kind != kind || *party_id != id => Err(EverPayError::NotFound("object")),
            _ => Ok(()),
        }
    }

    /// The mandate an agent key is bound to.
    #[must_use]
    pub fn mandate(&self) -> Option<Uuid> {
        match &self.cred {
            Credential::Key { mandate, .. } => *mandate,
            _ => None,
        }
    }

    /// Whether a human user is behind the actor (approvals need one).
    #[must_use]
    pub fn is_user(&self) -> bool {
        matches!(self.cred, Credential::Session { .. })
    }
}

/// Authenticate a bearer API key.
pub async fn from_key(app: &App, key: &str) -> Result<Actor> {
    let Some((kind, livemode)) = key_mode(key) else {
        return Err(EverPayError::Unauthenticated("not an Ever Pay key".into()));
    };
    let row = sqlx::query(
        "select k.id, k.account_id, k.kind, k.scopes, k.agent, k.mandate_id, a.mode from ever_pay_api_key k join ever_pay_account a on a.id = k.account_id
         where k.hash = $1 and (k.revoked_at is null or k.revoked_at > now())",
    )
    .bind(hash_token(key))
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?
    .ok_or_else(|| EverPayError::Unauthenticated("unknown or revoked key".into()))?;
    let mode: String = row.try_get("mode").map_err(db_err)?;
    if (mode == "live") != livemode {
        return Err(EverPayError::Unauthenticated(
            "the key's mode does not match its account".into(),
        ));
    }
    let id: Uuid = row.try_get("id").map_err(db_err)?;
    let _ = sqlx::query("update ever_pay_api_key set last_used_at = now() where id = $1")
        .bind(id)
        .execute(&app.pool)
        .await;
    let stored_kind: String = row.try_get("kind").map_err(db_err)?;
    Ok(Actor {
        account_id: row.try_get("account_id").map_err(db_err)?,
        livemode,
        cred: Credential::Key {
            id,
            kind: KeyKind::parse(&stored_kind).unwrap_or(kind),
            scopes: row.try_get("scopes").map_err(db_err)?,
            agent: row.try_get("agent").map_err(db_err)?,
            mandate: row.try_get("mandate_id").map_err(db_err)?,
        },
    })
}

/// Authenticate a session cookie (dashboard or portal).
pub async fn from_session(app: &App, token: &str) -> Result<Actor> {
    let row = sqlx::query(
        "select s.account_id, s.user_id, s.party_kind, s.party_id, a.mode, u.email from ever_pay_session s
         join ever_pay_account a on a.id = s.account_id left join ever_pay_user u on u.id = s.user_id
         where s.token_hash = $1 and s.expires_at > now()",
    )
    .bind(hash_token(token))
    .fetch_optional(&app.pool)
    .await
    .map_err(db_err)?
    .ok_or_else(|| EverPayError::Unauthenticated("session expired".into()))?;
    let mode: String = row.try_get("mode").map_err(db_err)?;
    let party_kind: Option<String> = row.try_get("party_kind").map_err(db_err)?;
    let cred = if let Some(kind) = party_kind {
        Credential::Portal {
            party_kind: kind,
            party_id: row
                .try_get::<Option<Uuid>, _>("party_id")
                .map_err(db_err)?
                .ok_or_else(|| EverPayError::Internal("portal session without party".into()))?,
        }
    } else {
        Credential::Session {
            user_id: row
                .try_get::<Option<Uuid>, _>("user_id")
                .map_err(db_err)?
                .ok_or_else(|| EverPayError::Internal("session without user".into()))?,
            email: row
                .try_get::<Option<String>, _>("email")
                .map_err(db_err)?
                .unwrap_or_default(),
        }
    };
    Ok(Actor {
        account_id: row.try_get("account_id").map_err(db_err)?,
        livemode: mode == "live",
        cred,
    })
}

/// Write an audit row (append-only).
pub async fn audit(
    conn: &mut sqlx::PgConnection,
    app: &App,
    actor: &Actor,
    action: &str,
    object: Option<(&str, Uuid)>,
    decision: &str,
    detail: Value,
) -> Result<()> {
    sqlx::query("insert into ever_pay_audit (id, account_id, actor, action, object_type, object_id, decision, detail) values ($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(app.new_id())
        .bind(actor.account_id)
        .bind(actor.audit_json())
        .bind(action)
        .bind(object.map(|o| o.0))
        .bind(object.map(|o| o.1))
        .bind(decision)
        .bind(detail)
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(())
}
