// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-action` — the ONE action layer (doc 03 §3). Every operation exists once here
//! with its authorization, idempotency and effects; the REST API, the dashboard, the MCP server and
//! the CLI are thin projections of it. Rails are never called inside a database transaction: an
//! action commits its facts, calls the rail, then commits the rail's answer.

pub mod accounts;
pub mod actor;
pub mod clocks;
pub mod events;
pub mod flows;
pub mod idempotency;
pub mod jobs;
pub mod mandates;
pub mod parties;
pub mod pipes;
pub mod rails;
pub mod render;
pub mod statements;

use std::sync::Arc;

use sqlx::PgPool;
use uuid::Uuid;

use ever_pay_auth::SecretBox;
use ever_pay_core::{EverPayError, Id, Instant, Result, TimeIdProvider};
use ever_pay_pipe_api::{Flags, HoldingLevel};
use ever_pay_plugin_host::Registry;
use ever_pay_realtime::Hub;

pub use actor::Actor;
pub use ever_pay_core;
pub use ever_pay_db;

/// One OpenID Connect issuer's client: Rauthy or Ever ID (ZITADEL).
#[derive(Debug, Clone)]
pub struct OidcConfig {
    /// Issuer, e.g. `https://auth.ever.co` (Ever ID) or a Rauthy instance's `https://<host>/auth/v1`.
    pub issuer: String,
    /// Client id.
    pub client_id: String,
    /// Client secret.
    pub client_secret: String,
}

impl OidcConfig {
    /// `<prefix>_ISSUER`, `<prefix>_CLIENT_ID` and `<prefix>_CLIENT_SECRET`, all three set and
    /// non-empty; anything less is "not configured".
    fn from_lookup(get: &impl Fn(&str) -> Option<String>, prefix: &str) -> Option<Self> {
        let v = |k: &str| get(&format!("{prefix}_{k}")).filter(|s| !s.is_empty());
        Some(Self {
            issuer: v("ISSUER")?,
            client_id: v("CLIENT_ID")?,
            client_secret: v("CLIENT_SECRET")?,
        })
    }
}

/// A dashboard sign-in provider. A Rauthy subject and an Ever ID subject are different
/// identities; a user reached through either with the same verified e-mail is the same user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignInProvider {
    /// Ever ID: ZITADEL at `auth.ever.co` (`EVER_PAY_EVER_ID_*`).
    EverId,
    /// Rauthy, the second OSS provider (`EVER_PAY_RAUTHY_*`; its issuer may be any OIDC server,
    /// `auth.ever.co` included).
    Rauthy,
}

impl SignInProvider {
    /// Every provider, in the default button order: Ever ID first.
    pub const ALL: [Self; 2] = [Self::EverId, Self::Rauthy];

    /// The id in `EVER_PAY_SIGN_IN_PROVIDERS` and `GET /v1/meta`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::EverId => "ever_id",
            Self::Rauthy => "rauthy",
        }
    }

    /// The name people read ("Sign in with Ever ID").
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::EverId => "Ever ID",
            Self::Rauthy => "Rauthy",
        }
    }

    /// Parse an id (case and surrounding spaces ignored).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.id().eq_ignore_ascii_case(s.trim()))
    }

    /// Where sign-in starts with this provider. `/auth/login` starts the first offered one.
    #[must_use]
    pub const fn login_path(self) -> &'static str {
        match self {
            Self::EverId => "/auth/login/ever-id",
            Self::Rauthy => "/auth/login/rauthy",
        }
    }

    /// Where the issuer sends the browser back: one path per provider, so a code one issuer
    /// granted is never sent to the other's token endpoint.
    #[must_use]
    pub const fn callback_path(self) -> &'static str {
        match self {
            Self::EverId => "/auth/callback/ever-id",
            Self::Rauthy => "/auth/callback/rauthy",
        }
    }

    /// The prefix of the provider's three settings.
    #[must_use]
    pub const fn env_prefix(self) -> &'static str {
        match self {
            Self::EverId => "EVER_PAY_EVER_ID",
            Self::Rauthy => "EVER_PAY_RAUTHY",
        }
    }
}

/// The sign-in switch: `EVER_PAY_SIGN_IN_PROVIDERS` (comma-separated ids, in button order), or
/// every configured provider in [`SignInProvider::ALL`]'s order when unset or empty. An unknown
/// id, an id listed twice and a listed provider without its three settings are start-up errors.
fn sign_in_providers(
    raw: Option<&str>,
    configured: impl Fn(SignInProvider) -> bool,
) -> Result<Vec<SignInProvider>> {
    const VAR: &str = "EVER_PAY_SIGN_IN_PROVIDERS";
    let names: Vec<&str> = raw
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if names.is_empty() {
        return Ok(SignInProvider::ALL
            .into_iter()
            .filter(|p| configured(*p))
            .collect());
    }
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let p = SignInProvider::parse(name).ok_or_else(|| {
            EverPayError::invalid(
                VAR,
                format!("{VAR}: unknown sign-in provider `{name}` (known: ever_id, rauthy)"),
            )
        })?;
        if out.contains(&p) {
            return Err(EverPayError::invalid(
                VAR,
                format!("{VAR}: `{}` is listed twice", p.id()),
            ));
        }
        if !configured(p) {
            let pre = p.env_prefix();
            return Err(EverPayError::invalid(
                VAR,
                format!(
                    "{VAR} lists `{}` but {pre}_ISSUER, {pre}_CLIENT_ID and {pre}_CLIENT_SECRET are not all set",
                    p.id()
                ),
            ));
        }
        out.push(p);
    }
    Ok(out)
}

/// The address of one of the operator's own pages, or `None` when `var` is unset or empty. There is no
/// default: a self-hosted deployment has its own terms, never ours. Anything that is not an
/// `http(s)` address is a start-up error.
fn page_url(var: &'static str, raw: Option<String>) -> Result<Option<String>> {
    let Some(value) = raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let is_web = url::Url::parse(&value).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
    if !is_web {
        return Err(EverPayError::invalid(
            var,
            format!("{var} must be an http(s) address, not `{value}`"),
        ));
    }
    Ok(Some(value))
}

/// Deployment configuration (environment variables with one prefix, safe defaults — constitution X).
#[derive(Debug, Clone)]
pub struct Config {
    /// Where the dashboard, the hosted pages and `/v1` are served (`EVER_PAY_PUBLIC_URL`).
    pub public_url: String,
    /// Sign in without OIDC (`EVER_PAY_DEV_LOGIN=1`) — self-host and local only.
    pub dev_login: bool,
    /// The licence-shaped flags (all off by default).
    pub flags: Flags,
    /// The deployment's holding level (`EVER_PAY_HOLDING`, default `party`).
    pub holding: HoldingLevel,
    /// The rail test-mode accounts use (`EVER_PAY_RAIL_DEFAULT`: `fake` unless Stripe TEST keys).
    pub test_rail: String,
    /// The rail live-mode accounts use (`stripe`).
    pub live_rail: String,
    /// The legal entity operating this deployment (required for a real rail; constitution X).
    pub operator_entity: Option<String>,
    /// Rauthy sign-in, when configured (`EVER_PAY_RAUTHY_ISSUER`, `_CLIENT_ID`, `_CLIENT_SECRET`).
    pub oidc: Option<OidcConfig>,
    /// Ever ID sign-in, when configured (`EVER_PAY_EVER_ID_ISSUER`, `_CLIENT_ID`,
    /// `_CLIENT_SECRET`).
    pub ever_id: Option<OidcConfig>,
    /// The sign-in providers this deployment offers, in button order
    /// (`EVER_PAY_SIGN_IN_PROVIDERS`; unset: every configured provider, Ever ID first). A
    /// provider that is configured but not listed is refused.
    pub sign_in_providers: Vec<SignInProvider>,
    /// The operator's Terms, linked on the sign-in page (`EVER_PAY_TERMS_URL`; unset: not named).
    pub terms_url: Option<String>,
    /// The operator's Privacy Policy, linked on the sign-in page (`EVER_PAY_PRIVACY_URL`; unset:
    /// not named).
    pub privacy_url: Option<String>,
    /// Staff e-mails allowed on the admin listener.
    pub admin_emails: Vec<String>,
    /// A bearer token for the admin API (break-glass).
    pub admin_token: Option<String>,
    /// Ever's default fee as parts per million of a flow's rate (5,000 = 0.5%; shown only as an
    /// amount per second and per hour).
    pub default_ever_fee_ppm: u32,
    /// Accounts whose flows carry no Ever fee (Ever's own products), by account name.
    pub zero_fee_account_names: Vec<String>,
    /// Deliver webhooks to private, loopback and link-local addresses
    /// (`EVER_PAY_WEBHOOK_ALLOW_PRIVATE=1`) — local development only; off, an endpoint that
    /// resolves to one is refused at delivery so a tenant cannot reach the cluster's insides.
    pub webhook_allow_private: bool,
    /// Internal hosts a webhook may be delivered to although they resolve to private addresses
    /// (`EVER_PAY_WEBHOOK_ALLOW_HOSTS`, exact names, comma-separated — e.g. a sibling app's
    /// in-cluster service), so the rest of the guard stays on.
    pub webhook_allow_hosts: Vec<String>,
}

impl Config {
    /// Read from the environment through `get`.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let public_url =
            get("EVER_PAY_PUBLIC_URL").unwrap_or_else(|| "http://localhost:8790".into());
        let holding =
            HoldingLevel::parse(&get("EVER_PAY_HOLDING").unwrap_or_else(|| "party".into()))?;
        let oidc = OidcConfig::from_lookup(&get, SignInProvider::Rauthy.env_prefix());
        let ever_id = OidcConfig::from_lookup(&get, SignInProvider::EverId.env_prefix());
        let sign_in_providers =
            sign_in_providers(get("EVER_PAY_SIGN_IN_PROVIDERS").as_deref(), |p| match p {
                SignInProvider::EverId => ever_id.is_some(),
                SignInProvider::Rauthy => oidc.is_some(),
            })?;
        let list = |k: &str| {
            get(k)
                .map(|v| {
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(Self {
            public_url,
            dev_login: matches!(get("EVER_PAY_DEV_LOGIN").as_deref(), Some("1" | "true")),
            flags: Flags::from_lookup(&get),
            holding,
            test_rail: get("EVER_PAY_RAIL_DEFAULT").unwrap_or_else(|| "fake".into()),
            live_rail: get("EVER_PAY_RAIL_LIVE").unwrap_or_else(|| "stripe".into()),
            operator_entity: get("EVER_PAY_OPERATOR_ENTITY").filter(|s| !s.is_empty()),
            oidc,
            ever_id,
            sign_in_providers,
            terms_url: page_url("EVER_PAY_TERMS_URL", get("EVER_PAY_TERMS_URL"))?,
            privacy_url: page_url("EVER_PAY_PRIVACY_URL", get("EVER_PAY_PRIVACY_URL"))?,
            admin_emails: list("EVER_PAY_ADMIN_EMAILS"),
            admin_token: get("EVER_PAY_ADMIN_TOKEN").filter(|s| s.len() >= 32),
            default_ever_fee_ppm: get("EVER_PAY_EVER_FEE_PPM")
                .and_then(|v| v.parse().ok())
                .unwrap_or(5_000)
                .min(5_000),
            zero_fee_account_names: list("EVER_PAY_ZERO_FEE_ACCOUNTS"),
            webhook_allow_hosts: list("EVER_PAY_WEBHOOK_ALLOW_HOSTS"),
            webhook_allow_private: matches!(
                get("EVER_PAY_WEBHOOK_ALLOW_PRIVATE").as_deref(),
                Some("1" | "true")
            ),
        })
    }

    /// A provider's client when this deployment offers it (configured and switched on).
    #[must_use]
    pub fn offered(&self, provider: SignInProvider) -> Option<&OidcConfig> {
        if !self.sign_in_providers.contains(&provider) {
            return None;
        }
        match provider {
            SignInProvider::EverId => self.ever_id.as_ref(),
            SignInProvider::Rauthy => self.oidc.as_ref(),
        }
    }

    /// The provider `/auth/login` starts: the first offered one (Ever ID by default), else Ever ID
    /// (whose start then answers "not configured").
    #[must_use]
    pub fn default_login(&self) -> SignInProvider {
        self.sign_in_providers
            .first()
            .copied()
            .unwrap_or(SignInProvider::EverId)
    }

    /// How people sign in, for clients that read one value (`GET /v1/meta` `sign_in`): the first
    /// offered provider, else `dev` (`EVER_PAY_DEV_LOGIN=1`), else `none`.
    #[must_use]
    pub fn sign_in(&self) -> &'static str {
        match self.sign_in_providers.first() {
            Some(p) => p.id(),
            None if self.dev_login => "dev",
            None => "none",
        }
    }
}

/// Everything an action needs.
#[derive(Clone)]
pub struct App {
    /// The database.
    pub pool: PgPool,
    /// Configuration.
    pub cfg: Arc<Config>,
    /// The plugins' contributions.
    pub reg: Arc<Registry>,
    /// Time and ids for every write.
    pub ids: Arc<dyn TimeIdProvider>,
    /// The realtime hub of this node.
    pub hub: Hub,
    /// The secret box.
    pub secrets: SecretBox,
    /// Outbound HTTP (webhooks, OIDC).
    pub http: reqwest::Client,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("cfg", &self.cfg)
            .field("reg", &self.reg)
            .finish_non_exhaustive()
    }
}

impl App {
    /// A new id.
    #[must_use]
    pub fn new_id(&self) -> Uuid {
        self.ids.new_id().uuid()
    }

    /// Real time now.
    #[must_use]
    pub fn now(&self) -> Instant {
        self.ids.now()
    }

    /// Now for an object bound to a test clock (or real time).
    pub async fn now_for(&self, clock: Option<Uuid>) -> Result<Instant> {
        let Some(c) = clock else {
            return Ok(self.now());
        };
        let ns: Option<i64> =
            sqlx::query_scalar("select frozen_ns from ever_pay_test_clock where id = $1")
                .bind(c)
                .fetch_optional(&self.pool)
                .await
                .map_err(ever_pay_db::db_err)?;
        ns.map(Instant).ok_or(EverPayError::NotFound("test_clock"))
    }

    /// The rail an account's mode uses.
    #[must_use]
    pub fn rail_for_mode(&self, livemode: bool) -> String {
        if livemode {
            self.cfg.live_rail.clone()
        } else {
            self.cfg.test_rail.clone()
        }
    }

    /// A rail by id, or a `409` naming what is missing.
    pub fn rail(&self, id: &str) -> Result<Arc<dyn ever_pay_rail_api::MerchantPayeeRail>> {
        self.reg.rail(id).ok_or_else(|| {
            EverPayError::conflict_with(
                "rail_not_configured",
                format!("the `{id}` rail is not configured on this deployment"),
                serde_json::json!({ "rail": id }),
            )
        })
    }
}

/// Parse a prefixed id or a bare uuid.
pub fn parse_id(kind: ever_pay_core::IdKind, s: &str) -> Result<Uuid> {
    if let Ok(u) = Uuid::parse_str(s) {
        return Ok(u);
    }
    Ok(Id::parse(kind, s)?.uuid())
}

#[cfg(test)]
mod sign_in_config_tests {
    use super::{Config, SignInProvider};
    use std::collections::HashMap;

    const RAUTHY: [(&str, &str); 3] = [
        ("EVER_PAY_RAUTHY_ISSUER", "https://auth-stage.ever.co"),
        ("EVER_PAY_RAUTHY_CLIENT_ID", "ever-pay"),
        ("EVER_PAY_RAUTHY_CLIENT_SECRET", "rauthy-secret"),
    ];
    const EVER: [(&str, &str); 3] = [
        ("EVER_PAY_EVER_ID_ISSUER", "https://auth.ever.co"),
        ("EVER_PAY_EVER_ID_CLIENT_ID", "312345678901234567"),
        ("EVER_PAY_EVER_ID_CLIENT_SECRET", "ever-secret"),
    ];

    fn cfg(pairs: &[(&str, &str)]) -> ever_pay_core::Result<Config> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        Config::from_lookup(move |k| map.get(k).cloned())
    }

    fn with(
        sets: &[&[(&'static str, &'static str)]],
        extra: &[(&'static str, &'static str)],
    ) -> Vec<(&'static str, &'static str)> {
        sets.iter()
            .flat_map(|s| s.iter().copied())
            .chain(extra.iter().copied())
            .collect()
    }

    fn ids(c: &Config) -> Vec<&'static str> {
        c.sign_in_providers.iter().map(|p| p.id()).collect()
    }

    #[test]
    fn nothing_configured_offers_nothing_as_before() {
        let c = cfg(&[]).expect("config");
        assert!(c.sign_in_providers.is_empty());
        assert!(c.oidc.is_none() && c.ever_id.is_none());
        assert_eq!(c.sign_in(), "none");
        let dev = cfg(&[("EVER_PAY_DEV_LOGIN", "1")]).expect("config");
        assert_eq!(dev.sign_in(), "dev");
        assert_eq!(dev.default_login(), SignInProvider::EverId);
    }

    #[test]
    fn the_operator_names_its_own_terms_and_privacy_policy() {
        let unset = cfg(&[]).expect("config");
        assert_eq!((unset.terms_url, unset.privacy_url), (None, None));
        let empty = cfg(&[("EVER_PAY_TERMS_URL", " "), ("EVER_PAY_PRIVACY_URL", "")]);
        assert_eq!(empty.expect("config").terms_url, None);

        let one = cfg(&[("EVER_PAY_TERMS_URL", " https://example.com/terms ")]).expect("config");
        assert_eq!(one.terms_url.as_deref(), Some("https://example.com/terms"));
        assert_eq!(one.privacy_url, None);

        for bad in ["javascript:alert(1)", "/privacy", "example.com/privacy"] {
            let e = cfg(&[("EVER_PAY_PRIVACY_URL", bad)]).expect_err(bad);
            assert!(e.to_string().contains("EVER_PAY_PRIVACY_URL"), "{e}");
        }
    }

    #[test]
    fn rauthy_only_behaves_exactly_as_before() {
        let c = cfg(&RAUTHY).expect("config");
        assert_eq!(ids(&c), ["rauthy"]);
        assert_eq!(c.sign_in(), "rauthy");
        assert_eq!(c.default_login(), SignInProvider::Rauthy);
        let rauthy = c.offered(SignInProvider::Rauthy).expect("rauthy offered");
        assert_eq!(rauthy.client_id, "ever-pay");
        assert_eq!(rauthy.issuer, "https://auth-stage.ever.co");
        assert!(c.offered(SignInProvider::EverId).is_none());
    }

    #[test]
    fn switch_unset_offers_every_configured_provider_ever_id_first() {
        let c = cfg(&with(&[&RAUTHY, &EVER], &[])).expect("config");
        assert_eq!(ids(&c), ["ever_id", "rauthy"]);
        assert_eq!(c.sign_in(), "ever_id");
        // `/auth/login` starts the first offered provider: Ever ID
        assert_eq!(c.default_login(), SignInProvider::EverId);
        let ever = c.offered(SignInProvider::EverId).expect("ever id offered");
        assert_eq!(ever.issuer, "https://auth.ever.co");
        assert_eq!(ever.client_id, "312345678901234567");
        // an empty switch is the same as no switch
        for empty in ["", " ", " , ,"] {
            let e = cfg(&with(
                &[&RAUTHY, &EVER],
                &[("EVER_PAY_SIGN_IN_PROVIDERS", empty)],
            ))
            .expect("config");
            assert_eq!(ids(&e), ["ever_id", "rauthy"], "switch {empty:?}");
        }
    }

    #[test]
    fn the_switch_picks_and_orders_the_providers() {
        let only_rauthy = cfg(&with(
            &[&RAUTHY, &EVER],
            &[("EVER_PAY_SIGN_IN_PROVIDERS", "rauthy")],
        ))
        .expect("config");
        assert_eq!(ids(&only_rauthy), ["rauthy"]);
        assert!(only_rauthy.ever_id.is_some(), "configured but switched off");
        assert!(only_rauthy.offered(SignInProvider::EverId).is_none());

        let only_ever = cfg(&with(
            &[&RAUTHY, &EVER],
            &[("EVER_PAY_SIGN_IN_PROVIDERS", "ever_id")],
        ))
        .expect("config");
        assert_eq!(ids(&only_ever), ["ever_id"]);
        assert!(only_ever.offered(SignInProvider::Rauthy).is_none());
        assert_eq!(only_ever.sign_in(), "ever_id");
        // an old `/auth/login` link reaches the provider that is offered
        assert_eq!(only_ever.default_login(), SignInProvider::EverId);

        let both = cfg(&with(
            &[&RAUTHY, &EVER],
            &[("EVER_PAY_SIGN_IN_PROVIDERS", " Rauthy , ever_id ")],
        ))
        .expect("config");
        assert_eq!(ids(&both), ["rauthy", "ever_id"]);
        assert_eq!(both.sign_in(), "rauthy");

        let ever_alone = cfg(&with(&[&EVER], &[])).expect("config");
        assert_eq!(ids(&ever_alone), ["ever_id"]);
        assert_eq!(ever_alone.default_login(), SignInProvider::EverId);
    }

    #[test]
    fn an_unknown_duplicate_or_unconfigured_provider_fails_at_start_up() {
        for (switch, sets, needle) in [
            (
                "ever_id,gitlab",
                &[&RAUTHY[..], &EVER[..]][..],
                "unknown sign-in provider `gitlab`",
            ),
            (
                "rauthy_id",
                &[&RAUTHY[..]][..],
                "unknown sign-in provider `rauthy_id`",
            ),
            ("ever_id,ever_id", &[&EVER[..]][..], "listed twice"),
            (
                "ever_id",
                &[&RAUTHY[..]][..],
                "EVER_PAY_EVER_ID_ISSUER, EVER_PAY_EVER_ID_CLIENT_ID and EVER_PAY_EVER_ID_CLIENT_SECRET",
            ),
            ("rauthy,ever_id", &[&EVER[..]][..], "EVER_PAY_RAUTHY_ISSUER"),
            ("ever_id", &[][..], "lists `ever_id`"),
        ] {
            let pairs: Vec<(&str, &str)> = sets
                .iter()
                .flat_map(|s| s.iter().copied())
                .chain([("EVER_PAY_SIGN_IN_PROVIDERS", switch)])
                .collect();
            let err = cfg(&pairs).expect_err(switch).to_string();
            assert!(err.contains(needle), "{switch}: {err}");
            assert!(
                err.contains("EVER_PAY_SIGN_IN_PROVIDERS"),
                "{switch}: {err}"
            );
            assert!(
                !err.contains("ever-secret") && !err.contains("rauthy-secret"),
                "never echo a secret: {err}"
            );
        }
    }

    #[test]
    fn a_provider_without_all_three_settings_is_not_configured() {
        // the secret has not reached the environment yet: Ever ID is off, Rauthy unaffected
        let c = cfg(&with(&[&RAUTHY], &EVER[..2])).expect("config");
        assert!(c.ever_id.is_none());
        assert_eq!(ids(&c), ["rauthy"]);
        let empty_secret = cfg(&with(
            &[&RAUTHY, &EVER[..2]],
            &[("EVER_PAY_EVER_ID_CLIENT_SECRET", "")],
        ))
        .expect("config");
        assert!(empty_secret.ever_id.is_none());
        // listed while incomplete: refused
        assert!(
            cfg(&with(
                &[&RAUTHY, &EVER[..2]],
                &[("EVER_PAY_SIGN_IN_PROVIDERS", "ever_id,rauthy")]
            ))
            .is_err()
        );
    }

    #[test]
    fn provider_ids_paths_and_labels() {
        assert_eq!(
            SignInProvider::parse("ever_id"),
            Some(SignInProvider::EverId)
        );
        assert_eq!(
            SignInProvider::parse(" RAUTHY "),
            Some(SignInProvider::Rauthy)
        );
        assert_eq!(SignInProvider::parse("ever-id"), None);
        assert_eq!(SignInProvider::EverId.login_path(), "/auth/login/ever-id");
        assert_eq!(
            SignInProvider::EverId.callback_path(),
            "/auth/callback/ever-id"
        );
        assert_eq!(SignInProvider::Rauthy.login_path(), "/auth/login/rauthy");
        assert_eq!(
            SignInProvider::Rauthy.callback_path(),
            "/auth/callback/rauthy"
        );
        assert_eq!(SignInProvider::EverId.label(), "Ever ID");
        assert_eq!(SignInProvider::Rauthy.label(), "Rauthy");
        assert_eq!(SignInProvider::ALL[0], SignInProvider::EverId);
    }
}
