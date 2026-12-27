// SPDX-License-Identifier: Apache-2.0
//! Accounts, users, dashboard sessions (Ever ID or Rauthy / dev login) and API keys (spec 004
//! FR-032).
//! Every user gets a test account and its live twin on first sign-in, each with a default pipe.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, Row};
use uuid::Uuid;

use ever_pay_auth::{KeyKind, SecretBox, hash_token, mint_key, new_session_token};
use ever_pay_core::{EverPayError, IdKind, Result};
use ever_pay_db::db_err;

use crate::actor::{Actor, Credential, Need, audit};
use crate::render::{id, list, oid, ts};
use crate::{App, Config, OidcConfig, SignInProvider, parse_id};

/// Session lifetime.
pub const SESSION_DAYS: i64 = 30;
/// Portal session lifetime.
pub const PORTAL_HOURS: i64 = 24;

/// The column that binds one provider's subject to a user. A Rauthy subject and an Ever ID
/// subject are different identities, each bound in its own column.
const fn subject_column(provider: SignInProvider) -> &'static str {
    match provider {
        SignInProvider::Rauthy => "oidc_subject",
        SignInProvider::EverId => "ever_id_subject",
    }
}

/// Create (or find) a user and their test/live accounts. Returns `(user, test_account)`.
///
/// `identity` is the provider and subject of an OpenID Connect sign-in (`None` for the dev
/// login). A user is found by e-mail, which the issuer has verified: the first sign-in through a
/// provider binds that provider's subject, another subject of the same provider with the same
/// e-mail is refused, and a subject already bound to another user is refused.
pub async fn ensure_user(
    conn: &mut PgConnection,
    app: &App,
    email: &str,
    name: Option<&str>,
    identity: Option<(SignInProvider, &str)>,
) -> Result<(Uuid, Uuid)> {
    let email = email.trim().to_lowercase();
    if !email.contains('@') {
        return Err(EverPayError::invalid("email", "not an e-mail address"));
    }
    let provider = identity.map_or(SignInProvider::Rauthy, |(p, _)| p);
    let subject = identity.map(|(_, s)| s);
    let col = subject_column(provider);
    let found = sqlx::query_as::<_, (Uuid, Option<String>)>(sqlx::AssertSqlSafe(format!(
        "select id, {col} from ever_pay_user where email = $1"
    )))
    .bind(&email)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    if let Some(s) = subject {
        // the issuer's account changed its e-mail: the subject stays with the user it is bound to
        let owner: Option<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "select id from ever_pay_user where {col} = $1"
        )))
        .bind(s)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?;
        if owner.is_some_and(|o| found.as_ref().is_none_or(|(u, _)| *u != o)) {
            return Err(EverPayError::Unauthenticated(format!(
                "this {} is already linked to another Ever Pay user",
                provider.label()
            )));
        }
    }
    let user: Uuid = match found {
        // a user signed in through a provider is that subject's: another subject of the same
        // provider with the same e-mail is refused, and the first sign-in binds the subject
        Some((_, Some(bound))) if subject.is_some_and(|s| s != bound) => {
            return Err(EverPayError::Unauthenticated(format!(
                "this e-mail belongs to another {}",
                provider.label()
            )));
        }
        Some((u, None)) if subject.is_some() => {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "update ever_pay_user set {col} = $2 where id = $1"
            )))
            .bind(u)
            .bind(subject)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            u
        }
        Some((u, _)) => u,
        None => {
            let u = app.new_id();
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "insert into ever_pay_user (id, email, name, {col}) values ($1,$2,$3,$4)"
            )))
            .bind(u)
            .bind(&email)
            .bind(name)
            .bind(subject)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            u
        }
    };
    if let Some(a) = sqlx::query_scalar::<_, Uuid>(
        "select a.id from ever_pay_membership m join ever_pay_account a on a.id = m.account_id where m.user_id = $1 and a.mode = 'test' order by a.created_at limit 1",
    )
    .bind(user)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?
    {
        return Ok((user, a));
    }
    let label = name.map_or_else(|| email.clone(), str::to_string);
    let (test, _live) = create_account_pair(conn, app, &label).await?;
    for a in [test, _live] {
        sqlx::query("insert into ever_pay_membership (user_id, account_id, role) values ($1,$2,'owner') on conflict do nothing").bind(user).bind(a).execute(&mut *conn).await.map_err(db_err)?;
    }
    Ok((user, test))
}

/// Create a test account and its live twin with their default pipes. Returns `(test, live)`.
pub async fn create_account_pair(
    conn: &mut PgConnection,
    app: &App,
    name: &str,
) -> Result<(Uuid, Uuid)> {
    let test = app.new_id();
    let live = app.new_id();
    let fee = if app.cfg.zero_fee_account_names.iter().any(|n| n == name) {
        0
    } else {
        i32::try_from(app.cfg.default_ever_fee_ppm).unwrap_or(5_000)
    };
    for (a, mode, twin) in [(test, "test", live), (live, "live", test)] {
        sqlx::query("insert into ever_pay_account (id, name, mode, live_twin, holding_level, ever_fee_ppm) values ($1,$2,$3,$4,$5,$6)")
            .bind(a)
            .bind(name)
            .bind(mode)
            .bind(twin)
            .bind(app.cfg.holding.as_str())
            .bind(fee)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        crate::pipes::default_pipe(conn, app, a, mode == "live").await?;
    }
    Ok((test, live))
}

async fn new_session(
    conn: &mut PgConnection,
    app: &App,
    user: Option<Uuid>,
    account: Uuid,
    party: Option<(&str, Uuid)>,
    hours: i64,
) -> Result<String> {
    let token = new_session_token();
    sqlx::query("insert into ever_pay_session (id, token_hash, user_id, account_id, party_kind, party_id, expires_at) values ($1,$2,$3,$4,$5,$6, now() + make_interval(hours => $7))")
        .bind(app.new_id())
        .bind(hash_token(&token))
        .bind(user)
        .bind(account)
        .bind(party.map(|p| p.0))
        .bind(party.map(|p| p.1))
        .bind(i32::try_from(hours).unwrap_or(24))
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(token)
}

/// `POST /auth/dev-login {email}` — only with `EVER_PAY_DEV_LOGIN=1`.
pub async fn dev_login(app: &App, email: &str) -> Result<String> {
    if !app.cfg.dev_login {
        return Err(EverPayError::Forbidden(
            "development sign-in is off on this deployment".into(),
        ));
    }
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let (user, account) = ensure_user(&mut tx, app, email, None, None).await?;
    let token = new_session(&mut tx, app, Some(user), account, None, SESSION_DAYS * 24).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(token)
}

/// `POST /auth/switch {mode}` — move the session to the twin account.
pub async fn switch(app: &App, actor: &Actor, mode: &str) -> Result<String> {
    let Credential::Session { user_id, .. } = &actor.cred else {
        return Err(EverPayError::Forbidden(
            "only a dashboard session can switch modes".into(),
        ));
    };
    let want_live = match mode {
        "live" => true,
        "test" => false,
        _ => return Err(EverPayError::invalid("mode", "test | live")),
    };
    let target: Uuid = if want_live == actor.livemode {
        actor.account_id
    } else {
        sqlx::query_scalar::<_, Option<Uuid>>(
            "select live_twin from ever_pay_account where id = $1",
        )
        .bind(actor.account_id)
        .fetch_one(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("account"))?
    };
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let token = new_session(
        &mut tx,
        app,
        Some(*user_id),
        target,
        None,
        SESSION_DAYS * 24,
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(token)
}

/// `POST /auth/logout`.
pub async fn logout(app: &App, token: &str) -> Result<()> {
    sqlx::query("update ever_pay_session set expires_at = now() where token_hash = $1")
        .bind(hash_token(token))
        .execute(&app.pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// `GET /auth/me`.
pub async fn me(app: &App, actor: &Actor) -> Result<Value> {
    let a = sqlx::query(
        "select id, name, mode, live_twin, ever_fee_ppm from ever_pay_account where id = $1",
    )
    .bind(actor.account_id)
    .fetch_one(&app.pool)
    .await
    .map_err(db_err)?;
    let acct_id: Uuid = a.try_get("id").map_err(db_err)?;
    let user = match &actor.cred {
        Credential::Session { email, .. } => json!({ "email": email }),
        _ => Value::Null,
    };
    let party = match &actor.cred {
        Credential::Portal {
            party_kind,
            party_id,
        } => {
            json!({ "kind": party_kind, "id": id(if party_kind == "payee" { IdKind::Payee } else { IdKind::Payer }, *party_id) })
        }
        _ => Value::Null,
    };
    // what an API key is (the MCP server refuses live keys that are not agent keys bound to a
    // mandate, FR-043); never the key itself
    let credential = match &actor.cred {
        Credential::Key {
            kind,
            agent,
            mandate,
            scopes,
            ..
        } => json!({
            "kind": match kind {
                ever_pay_auth::KeyKind::Secret => "secret",
                ever_pay_auth::KeyKind::Restricted => "restricted",
                ever_pay_auth::KeyKind::Publishable => "publishable",
            },
            "livemode": actor.livemode,
            "agent": agent,
            "mandate": mandate.map(|m| id(IdKind::Mandate, m)),
            "scopes": scopes,
        }),
        Credential::Session { .. } => json!({ "kind": "session", "livemode": actor.livemode }),
        Credential::Portal { .. } => json!({ "kind": "portal", "livemode": actor.livemode }),
        Credential::System => json!({ "kind": "system", "livemode": actor.livemode }),
    };
    Ok(json!({
        "object": "session",
        "account": { "id": id(IdKind::Account, acct_id), "name": a.try_get::<String, _>("name").map_err(db_err)?, "livemode": actor.livemode, "twin": oid(IdKind::Account, a.try_get("live_twin").map_err(db_err)?) },
        "user": user,
        "party": party,
        "credential": credential,
        "admin": is_admin(app, actor),
    }))
}

/// Whether the actor may use the admin listener.
#[must_use]
pub fn is_admin(app: &App, actor: &Actor) -> bool {
    match &actor.cred {
        Credential::Session { email, .. } => app
            .cfg
            .admin_emails
            .iter()
            .any(|e| e.eq_ignore_ascii_case(email)),
        Credential::System => true,
        _ => false,
    }
}

/// A portal session for one payee or payer (`POST /v1/payees/{id}/portal_sessions`).
pub async fn portal_session(app: &App, actor: &Actor, kind: &str, party: Uuid) -> Result<Value> {
    actor.require(
        Need::Write,
        if kind == "payee" { "payees" } else { "payers" },
    )?;
    let table = if kind == "payee" {
        "ever_pay_payee"
    } else {
        "ever_pay_payer"
    };
    let exists: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "select exists(select 1 from {table} where id = $1 and account_id = $2)"
    )))
    .bind(party)
    .bind(actor.account_id)
    .fetch_one(&app.pool)
    .await
    .map_err(db_err)?;
    if !exists {
        return Err(EverPayError::NotFound("party"));
    }
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let token = new_session(
        &mut tx,
        app,
        None,
        actor.account_id,
        Some((kind, party)),
        PORTAL_HOURS,
    )
    .await?;
    audit(
        &mut tx,
        app,
        actor,
        "portal_session.create",
        Some((kind, party)),
        "allowed",
        json!({}),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(
        json!({ "object": "portal_session", "url": format!("{}/p/portal?token={token}", app.cfg.public_url.trim_end_matches('/')), "expires_in": PORTAL_HOURS * 3600 }),
    )
}

/// Exchange a portal token from the URL for the session cookie value (the same token).
pub async fn portal_exchange(app: &App, token: &str) -> Result<String> {
    crate::actor::from_session(app, token).await?;
    Ok(token.to_string())
}

// ── Sign-in through OpenID Connect: Ever ID (ZITADEL) and Rauthy ─────────────────────

/// A provider's client, or `403` when this deployment does not offer it.
fn offered(app: &App, provider: SignInProvider) -> Result<&OidcConfig> {
    app.cfg.offered(provider).ok_or_else(|| {
        EverPayError::Forbidden(format!("{} sign-in is not configured", provider.label()))
    })
}

async fn discovery(app: &App, oidc: &OidcConfig) -> Result<Value> {
    let url = format!(
        "{}/.well-known/openid-configuration",
        oidc.issuer.trim_end_matches('/')
    );
    app.http
        .get(url)
        .send()
        .await
        .map_err(EverPayError::internal)?
        .json::<Value>()
        .await
        .map_err(EverPayError::internal)
}

/// A path on this site to land on after sign-in, or `/`. Browsers read `/\host`, `/%09/host` and
/// the like as another site, so anything but a plain path is refused.
#[must_use]
pub fn safe_return(r: &str) -> &str {
    let lower = r.to_ascii_lowercase();
    let plain = r.starts_with('/')
        && !r.starts_with("//")
        && !r.contains('\\')
        && !r.chars().any(char::is_control)
        && !r[1..].starts_with('%')
        && !["%5c", "%09", "%0a", "%0d", "%2f%2f", "%00"]
            .iter()
            .any(|b| lower.contains(b));
    if plain { r } else { "/" }
}

/// The sign-in buttons a client shows, in order (`GET /v1/meta` `sign_in_providers`): each
/// offered provider's `id`, `label` and `login_url` (a path on this server; add `?return_to=`).
#[must_use]
pub fn sign_in_providers(cfg: &Config) -> Value {
    Value::Array(
        cfg.sign_in_providers
            .iter()
            .map(|p| json!({ "id": p.id(), "label": p.label(), "login_url": p.login_path() }))
            .collect(),
    )
}

/// Where `provider` sends the browser back on the deployment at `public_url`.
#[must_use]
pub fn callback_url(public_url: &str, provider: SignInProvider) -> String {
    format!(
        "{}{}",
        public_url.trim_end_matches('/'),
        provider.callback_path()
    )
}

/// The issuer's authorize URL for one sign-in: the code flow with PKCE S256, scopes
/// `openid email profile`, this provider's own callback.
pub fn authorize_url(
    authorization_endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> Result<String> {
    let mut u = url::Url::parse(authorization_endpoint).map_err(EverPayError::internal)?;
    u.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", "openid email profile")
        .append_pair("state", state)
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(u.to_string())
}

/// Seal what the callback needs into the state cookie: the provider, `state`, the PKCE verifier
/// and the (already safe) return path.
fn seal_state(
    secrets: &SecretBox,
    provider: SignInProvider,
    state: &str,
    verifier: &str,
    return_to: &str,
) -> Result<String> {
    let sealed = secrets.seal(
        json!({ "provider": provider.id(), "state": state, "verifier": verifier, "return_to": return_to })
            .to_string()
            .as_bytes(),
    )?;
    Ok(URL_SAFE_NO_PAD.encode(sealed))
}

/// What a sign-in's state cookie holds once it is checked.
#[derive(Debug)]
struct SignInState {
    verifier: String,
    return_to: String,
}

/// Open the state cookie and check it belongs to this callback: the same `state` and the same
/// provider, so a sign-in started with one issuer can never be finished at the other's callback.
/// A cookie sealed before providers were recorded is Rauthy's (the only provider then).
fn open_state(
    secrets: &SecretBox,
    provider: SignInProvider,
    state: &str,
    cookie: &str,
) -> Result<SignInState> {
    let bad = || EverPayError::Unauthenticated("bad sign-in state".into());
    let raw = URL_SAFE_NO_PAD.decode(cookie).map_err(|_| bad())?;
    let st: Value =
        serde_json::from_slice(&secrets.open(&raw).map_err(|_| bad())?).map_err(|_| bad())?;
    let sealed_for = st
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or(SignInProvider::Rauthy.id());
    if state.is_empty()
        || st.get("state").and_then(Value::as_str) != Some(state)
        || sealed_for != provider.id()
    {
        return Err(EverPayError::Unauthenticated(
            "sign-in state mismatch".into(),
        ));
    }
    Ok(SignInState {
        verifier: st
            .get("verifier")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        return_to: safe_return(st.get("return_to").and_then(Value::as_str).unwrap_or("/"))
            .to_string(),
    })
}

/// Start sign-in with `provider`: the authorize URL and the sealed state cookie (provider, state,
/// PKCE verifier, return path).
pub async fn oidc_start(
    app: &App,
    provider: SignInProvider,
    return_to: &str,
) -> Result<(String, String)> {
    let oidc = offered(app, provider)?;
    let d = discovery(app, oidc).await?;
    let auth = d
        .get("authorization_endpoint")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::Internal("issuer has no authorization endpoint".into()))?;
    let mut v = [0_u8; 32];
    rand::rng().fill_bytes(&mut v);
    let verifier = URL_SAFE_NO_PAD.encode(v);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = new_session_token();
    let redirect = callback_url(&app.cfg.public_url, provider);
    let url = authorize_url(auth, &oidc.client_id, &redirect, &state, &challenge)?;
    let sealed = seal_state(
        &app.secrets,
        provider,
        &state,
        &verifier,
        safe_return(return_to),
    )?;
    Ok((url, sealed))
}

/// The client credentials for HTTP Basic at the token endpoint. Ever ID's are form-encoded first
/// (RFC 6749 §2.3.1; ZITADEL decodes them); Rauthy's request stays as it has always been.
fn basic_credentials(provider: SignInProvider, oidc: &OidcConfig) -> (String, String) {
    match provider {
        SignInProvider::EverId => {
            let enc = |s: &str| -> String {
                url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
            };
            (enc(&oidc.client_id), enc(&oidc.client_secret))
        }
        SignInProvider::Rauthy => (oidc.client_id.clone(), oidc.client_secret.clone()),
    }
}

/// Finish sign-in at `provider`'s callback: check the state, exchange the code, read the user's
/// verified e-mail and subject, create the session. Returns `(session token, return_to)`.
pub async fn oidc_finish(
    app: &App,
    provider: SignInProvider,
    code: &str,
    state: &str,
    cookie: &str,
) -> Result<(String, String)> {
    let oidc = offered(app, provider)?;
    let st = open_state(&app.secrets, provider, state, cookie)?;
    let label = provider.label();
    let d = discovery(app, oidc).await?;
    let token_url = d
        .get("token_endpoint")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::Internal("issuer has no token endpoint".into()))?;
    let userinfo = d
        .get("userinfo_endpoint")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::Internal("issuer has no userinfo endpoint".into()))?;
    let redirect = callback_url(&app.cfg.public_url, provider);
    let (client_id, client_secret) = basic_credentials(provider, oidc);
    let tok: Value = app
        .http
        .post(token_url)
        .basic_auth(client_id, Some(client_secret))
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &redirect),
            ("code_verifier", &st.verifier),
        ])
        .send()
        .await
        .map_err(EverPayError::internal)?
        .json()
        .await
        .map_err(EverPayError::internal)?;
    let access = tok
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::Unauthenticated("the issuer refused the sign-in".into()))?;
    let info: Value = app
        .http
        .get(userinfo)
        .bearer_auth(access)
        .send()
        .await
        .map_err(EverPayError::internal)?
        .json()
        .await
        .map_err(EverPayError::internal)?;
    let email = info
        .get("email")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EverPayError::Unauthenticated(format!("{label} returned no e-mail")))?;
    if info.get("email_verified").and_then(Value::as_bool) != Some(true) {
        return Err(EverPayError::Unauthenticated(format!(
            "verify your e-mail address with {label} first"
        )));
    }
    // the subject is what a sign-in is bound to: without it there is nothing to bind
    let sub = info
        .get("sub")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EverPayError::Unauthenticated(format!("{label} returned no subject")))?;
    let name = info.get("name").and_then(|v| v.as_str());
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let (user, account) = ensure_user(&mut tx, app, email, name, Some((provider, sub))).await?;
    let token = new_session(&mut tx, app, Some(user), account, None, SESSION_DAYS * 24).await?;
    tx.commit().await.map_err(db_err)?;
    Ok((token, st.return_to))
}

// ── API keys ───────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, FromRow)]
struct KeyRow {
    id: Uuid,
    kind: String,
    name: Option<String>,
    agent: bool,
    mandate_id: Option<Uuid>,
    scopes: Vec<String>,
    prefix: String,
    last4: String,
    last_used_at: Option<time::OffsetDateTime>,
    revoked_at: Option<time::OffsetDateTime>,
    created_at: time::OffsetDateTime,
}

fn render_key(k: &KeyRow, livemode: bool, secret: Option<&str>) -> Value {
    let mut v = json!({
        "id": id(IdKind::ApiKey, k.id),
        "object": "api_key",
        "livemode": livemode,
        "kind": k.kind,
        "name": k.name,
        "agent": k.agent,
        "mandate": oid(IdKind::Mandate, k.mandate_id),
        "scopes": k.scopes,
        "redacted": format!("{}_…{}", k.prefix, k.last4),
        "last_used_at": k.last_used_at.map(ts),
        "status": match k.revoked_at {
            Some(r) if r > time::OffsetDateTime::now_utc() => "expiring",
            Some(_) => "revoked",
            None => "active",
        },
        "created": ts(k.created_at),
    });
    if let Some(s) = secret {
        v["secret"] = json!(s);
    }
    v
}

/// Insert a key; returns `(row id, plaintext)`.
pub async fn insert_key(
    conn: &mut PgConnection,
    app: &App,
    account: Uuid,
    livemode: bool,
    kind: KeyKind,
    name: Option<&str>,
    scopes: &[String],
    agent: bool,
    mandate: Option<Uuid>,
) -> Result<(Uuid, String)> {
    let k = mint_key(kind, livemode);
    let kid = app.new_id();
    sqlx::query("insert into ever_pay_api_key (id, account_id, kind, name, agent, mandate_id, scopes, prefix, last4, hash) values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
        .bind(kid)
        .bind(account)
        .bind(kind.as_str())
        .bind(name)
        .bind(agent)
        .bind(mandate)
        .bind(scopes)
        .bind(&k.prefix)
        .bind(&k.last4)
        .bind(&k.hash)
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok((kid, k.plaintext))
}

/// `POST /v1/api_keys {kind, name, scopes, agent, mandate}` — the key is shown once.
pub async fn create_key(app: &App, actor: &Actor, body: &Value) -> Result<Value> {
    actor.require(Need::Admin, "api_keys")?;
    let kind = match body
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("restricted")
    {
        "secret" => KeyKind::Secret,
        "publishable" => KeyKind::Publishable,
        "restricted" => KeyKind::Restricted,
        other => {
            return Err(EverPayError::invalid(
                "kind",
                format!("unknown key kind `{other}`"),
            ));
        }
    };
    let scopes: Vec<String> = body
        .get("scopes")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_else(|| {
            if kind == KeyKind::Restricted {
                vec!["*".into()]
            } else {
                vec![]
            }
        });
    let agent = body.get("agent").and_then(Value::as_bool).unwrap_or(false);
    let mandate = body
        .get("mandate")
        .and_then(|v| v.as_str())
        .map(|m| parse_id(IdKind::Mandate, m))
        .transpose()?;
    if agent && (kind != KeyKind::Restricted || mandate.is_none()) {
        return Err(EverPayError::invalid(
            "agent",
            "an agent key is a restricted key bound to a mandate",
        ));
    }
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let (kid, plaintext) = insert_key(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        kind,
        body.get("name").and_then(|v| v.as_str()),
        &scopes,
        agent,
        mandate,
    )
    .await?;
    audit(
        &mut tx,
        app,
        actor,
        "api_key.create",
        Some(("api_key", kid)),
        "allowed",
        json!({ "kind": kind.as_str(), "agent": agent }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    let row = load_key(app, actor, kid).await?;
    Ok(render_key(&row, actor.livemode, Some(&plaintext)))
}

async fn load_key(app: &App, actor: &Actor, kid: Uuid) -> Result<KeyRow> {
    sqlx::query_as::<_, KeyRow>("select id, kind, name, agent, mandate_id, scopes, prefix, last4, last_used_at, revoked_at, created_at from ever_pay_api_key where id = $1 and account_id = $2")
        .bind(kid)
        .bind(actor.account_id)
        .fetch_optional(&app.pool)
        .await
        .map_err(db_err)?
        .ok_or(EverPayError::NotFound("api_key"))
}

/// `GET /v1/api_keys`.
pub async fn list_keys(app: &App, actor: &Actor) -> Result<Value> {
    actor.require(Need::Admin, "api_keys")?;
    let rows = sqlx::query_as::<_, KeyRow>("select id, kind, name, agent, mandate_id, scopes, prefix, last4, last_used_at, revoked_at, created_at from ever_pay_api_key where account_id = $1 order by created_at desc")
        .bind(actor.account_id)
        .fetch_all(&app.pool)
        .await
        .map_err(db_err)?;
    Ok(list(
        rows.iter()
            .map(|k| render_key(k, actor.livemode, None))
            .collect(),
        false,
        None,
    ))
}

/// `POST /v1/api_keys/{id}/roll` — a new key with the same settings; the old one is revoked.
pub async fn roll_key(app: &App, actor: &Actor, key: &str) -> Result<Value> {
    actor.require(Need::Admin, "api_keys")?;
    let old = load_key(app, actor, parse_id(IdKind::ApiKey, key)?).await?;
    if old.revoked_at.is_some() {
        return Err(EverPayError::conflict(
            "api_key_revoked",
            "a revoked key cannot be rolled",
        ));
    }
    let kind = KeyKind::parse(&old.kind).unwrap_or(KeyKind::Restricted);
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let (kid, plaintext) = insert_key(
        &mut tx,
        app,
        actor.account_id,
        actor.livemode,
        kind,
        old.name.as_deref(),
        &old.scopes,
        old.agent,
        old.mandate_id,
    )
    .await?;
    // the old key keeps working for 24 hours so deployments can switch (spec 004)
    sqlx::query(
        "update ever_pay_api_key set revoked_at = now() + interval '24 hours' where id = $1",
    )
    .bind(old.id)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    audit(
        &mut tx,
        app,
        actor,
        "api_key.roll",
        Some(("api_key", old.id)),
        "allowed",
        json!({ "new": id(IdKind::ApiKey, kid) }),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(render_key(
        &load_key(app, actor, kid).await?,
        actor.livemode,
        Some(&plaintext),
    ))
}

/// `DELETE /v1/api_keys/{id}` — revoke, effective immediately.
pub async fn revoke_key(app: &App, actor: &Actor, key: &str) -> Result<Value> {
    actor.require(Need::Admin, "api_keys")?;
    let k = load_key(app, actor, parse_id(IdKind::ApiKey, key)?).await?;
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    sqlx::query(
        "update ever_pay_api_key set revoked_at = coalesce(revoked_at, now()) where id = $1",
    )
    .bind(k.id)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    audit(
        &mut tx,
        app,
        actor,
        "api_key.revoke",
        Some(("api_key", k.id)),
        "allowed",
        json!({}),
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(render_key(
        &load_key(app, actor, k.id).await?,
        actor.livemode,
        None,
    ))
}

/// CLI `dev-key`: create (or reuse) an account pair for `name` and create a secret test key.
pub async fn dev_key(app: &App, name: &str) -> Result<(Uuid, String)> {
    let mut tx = app.pool.begin().await.map_err(db_err)?;
    let existing: Option<Uuid> = sqlx::query_scalar("select id from ever_pay_account where name = $1 and mode = 'test' order by created_at limit 1").bind(name).fetch_optional(&mut *tx).await.map_err(db_err)?;
    let account = match existing {
        Some(a) => a,
        None => create_account_pair(&mut tx, app, name).await?.0,
    };
    let (_, key) = insert_key(
        &mut tx,
        app,
        account,
        false,
        KeyKind::Secret,
        Some("dev-key"),
        &[],
        false,
        None,
    )
    .await?;
    tx.commit().await.map_err(db_err)?;
    Ok((account, key))
}

#[cfg(test)]
mod sign_in_tests {
    use super::*;
    use std::sync::Arc;

    const PUBLIC: &str = "https://pay-app.ever.co/";

    fn secrets() -> SecretBox {
        SecretBox::new("unit-tests-only-secret-000000000000000000").expect("secret box")
    }

    #[test]
    fn each_provider_has_its_own_callback() {
        assert_eq!(
            callback_url(PUBLIC, SignInProvider::Rauthy),
            "https://pay-app.ever.co/auth/callback/rauthy"
        );
        assert_eq!(
            callback_url(PUBLIC, SignInProvider::EverId),
            "https://pay-app.ever.co/auth/callback/ever-id"
        );
        assert_eq!(
            callback_url("http://localhost:8790", SignInProvider::EverId),
            "http://localhost:8790/auth/callback/ever-id"
        );
    }

    fn query(url: &str) -> Vec<(String, String)> {
        url::Url::parse(url)
            .expect("url")
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    #[test]
    fn the_authorize_url_is_the_code_flow_with_pkce_for_each_provider() {
        for (endpoint, client, provider) in [
            (
                "https://auth.ever.co/oauth/v2/authorize",
                "312345678901234567",
                SignInProvider::EverId,
            ),
            (
                "https://auth.ever.co/oidc/authorize",
                "ever-pay",
                SignInProvider::Rauthy,
            ),
        ] {
            let redirect = callback_url(PUBLIC, provider);
            let u = authorize_url(endpoint, client, &redirect, "st4te", "ch4llenge")
                .expect("authorize url");
            assert!(u.starts_with(endpoint), "{u}");
            let q = query(&u);
            let get = |k: &str| {
                q.iter()
                    .find(|(n, _)| n == k)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or_default()
            };
            assert_eq!(get("response_type"), "code");
            assert_eq!(get("client_id"), client);
            assert_eq!(get("redirect_uri"), redirect);
            assert_eq!(get("scope"), "openid email profile");
            assert_eq!(get("state"), "st4te");
            assert_eq!(get("code_challenge"), "ch4llenge");
            assert_eq!(get("code_challenge_method"), "S256");
        }
        // an endpoint that already carries a query keeps it
        let u = authorize_url(
            "https://idp.test/authorize?tenant=a",
            "c",
            "https://x/cb",
            "s",
            "c",
        )
        .expect("authorize url");
        assert!(query(&u).contains(&("tenant".into(), "a".into())));
        assert!(authorize_url("not a url", "c", "r", "s", "c").is_err());
    }

    #[test]
    fn the_state_cookie_opens_only_at_its_own_providers_callback() {
        let b = secrets();
        let sealed = seal_state(&b, SignInProvider::EverId, "s1", "v1", "/flows").expect("seal");
        let ok = open_state(&b, SignInProvider::EverId, "s1", &sealed).expect("open");
        assert_eq!(ok.verifier, "v1");
        assert_eq!(ok.return_to, "/flows");
        // an Ever ID sign-in finished at Rauthy's callback (or the other way round) is refused
        let e = open_state(&b, SignInProvider::Rauthy, "s1", &sealed).expect_err("mismatch");
        assert!(matches!(e, EverPayError::Unauthenticated(_)), "{e}");
        assert_eq!(e.to_string(), "sign-in state mismatch");
        let rauthy = seal_state(&b, SignInProvider::Rauthy, "s2", "v2", "/").expect("seal");
        assert!(open_state(&b, SignInProvider::EverId, "s2", &rauthy).is_err());
        assert!(open_state(&b, SignInProvider::Rauthy, "s2", &rauthy).is_ok());
        // a wrong or missing state, a forged or foreign cookie
        assert!(open_state(&b, SignInProvider::EverId, "s2", &sealed).is_err());
        assert!(open_state(&b, SignInProvider::EverId, "", &sealed).is_err());
        assert!(open_state(&b, SignInProvider::EverId, "s1", "not-base64!").is_err());
        let other = SecretBox::new("another-deployment-secret-0000000000000000").expect("box");
        assert!(open_state(&other, SignInProvider::EverId, "s1", &sealed).is_err());
    }

    #[test]
    fn a_state_cookie_from_before_providers_is_rauthy_ids() {
        let b = secrets();
        let legacy = URL_SAFE_NO_PAD.encode(
            b.seal(
                json!({ "state": "s", "verifier": "v", "return_to": "/x" })
                    .to_string()
                    .as_bytes(),
            )
            .expect("seal"),
        );
        let st = open_state(&b, SignInProvider::Rauthy, "s", &legacy).expect("rauthy");
        assert_eq!(st.return_to, "/x");
        assert!(open_state(&b, SignInProvider::EverId, "s", &legacy).is_err());
    }

    #[test]
    fn ever_id_credentials_are_form_encoded_rauthy_ids_unchanged() {
        let c = OidcConfig {
            issuer: "https://auth.ever.co".into(),
            client_id: "3123@ever-pay".into(),
            client_secret: "a+b/c=d e".into(),
        };
        assert_eq!(
            basic_credentials(SignInProvider::EverId, &c),
            ("3123%40ever-pay".to_string(), "a%2Bb%2Fc%3Dd+e".to_string())
        );
        assert_eq!(
            basic_credentials(SignInProvider::Rauthy, &c),
            ("3123@ever-pay".to_string(), "a+b/c=d e".to_string())
        );
    }

    fn offline_cfg(pairs: &[(&str, &str)]) -> Config {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        Config::from_lookup(move |k| map.get(k).cloned()).expect("config")
    }

    /// An app that reaches no database and no issuer: every check below must refuse first.
    fn offline_app(pairs: &[(&str, &str)]) -> App {
        let cfg = offline_cfg(pairs);
        App {
            pool: sqlx::postgres::PgPoolOptions::new()
                .connect_lazy("postgres://nobody:nothing@127.0.0.1:9/none")
                .expect("lazy pool"),
            cfg: Arc::new(cfg),
            reg: Arc::new(ever_pay_plugin_host::Registry::build(Vec::new()).expect("registry")),
            ids: Arc::new(ever_pay_core::SystemProvider),
            hub: ever_pay_realtime::Hub::new(),
            secrets: secrets(),
            // an issuer call would fail: nothing listens on port 9
            http: reqwest::Client::new(),
        }
    }

    const BOTH: [(&str, &str); 7] = [
        ("EVER_PAY_PUBLIC_URL", PUBLIC),
        ("EVER_PAY_RAUTHY_ISSUER", "http://127.0.0.1:9/auth/v1"),
        ("EVER_PAY_RAUTHY_CLIENT_ID", "ever-pay"),
        ("EVER_PAY_RAUTHY_CLIENT_SECRET", "rauthy-secret"),
        ("EVER_PAY_EVER_ID_ISSUER", "http://127.0.0.1:9"),
        ("EVER_PAY_EVER_ID_CLIENT_ID", "3123"),
        ("EVER_PAY_EVER_ID_CLIENT_SECRET", "ever-secret"),
    ];

    #[test]
    fn meta_lists_the_offered_buttons_in_order() {
        let both = offline_cfg(&BOTH);
        assert_eq!(
            sign_in_providers(&both),
            json!([
                { "id": "ever_id", "label": "Ever ID", "login_url": "/auth/login/ever-id" },
                { "id": "rauthy", "label": "Rauthy", "login_url": "/auth/login/rauthy" },
            ])
        );
        let mut pairs = BOTH.to_vec();
        pairs.push(("EVER_PAY_SIGN_IN_PROVIDERS", "rauthy"));
        assert_eq!(
            sign_in_providers(&offline_cfg(&pairs)),
            json!([{ "id": "rauthy", "label": "Rauthy", "login_url": "/auth/login/rauthy" }])
        );
        assert_eq!(sign_in_providers(&offline_cfg(&[])), json!([]));
    }

    #[tokio::test]
    async fn a_callback_for_another_provider_is_refused_before_any_code_is_sent() {
        let app = offline_app(&BOTH);
        let rauthy_state =
            seal_state(&app.secrets, SignInProvider::Rauthy, "s", "v", "/").expect("seal");
        let e = oidc_finish(&app, SignInProvider::EverId, "code", "s", &rauthy_state)
            .await
            .expect_err("refused");
        assert_eq!(e.to_string(), "sign-in state mismatch");
        let ever_state =
            seal_state(&app.secrets, SignInProvider::EverId, "s", "v", "/").expect("seal");
        let e = oidc_finish(&app, SignInProvider::Rauthy, "code", "s", &ever_state)
            .await
            .expect_err("refused");
        assert_eq!(e.to_string(), "sign-in state mismatch");
    }

    #[tokio::test]
    async fn a_provider_switched_off_is_not_configured_at_login_and_callback() {
        let mut pairs = BOTH.to_vec();
        pairs.push(("EVER_PAY_SIGN_IN_PROVIDERS", "rauthy"));
        let app = offline_app(&pairs);
        let e = oidc_start(&app, SignInProvider::EverId, "/")
            .await
            .expect_err("off");
        assert!(matches!(e, EverPayError::Forbidden(_)), "{e}");
        assert_eq!(e.to_string(), "Ever ID sign-in is not configured");
        let st = seal_state(&app.secrets, SignInProvider::EverId, "s", "v", "/").expect("seal");
        let e = oidc_finish(&app, SignInProvider::EverId, "code", "s", &st)
            .await
            .expect_err("off");
        assert_eq!(e.to_string(), "Ever ID sign-in is not configured");
        let none = offline_app(&[]);
        let e = oidc_start(&none, SignInProvider::Rauthy, "/")
            .await
            .expect_err("off");
        assert_eq!(e.to_string(), "Rauthy sign-in is not configured");
    }
}
