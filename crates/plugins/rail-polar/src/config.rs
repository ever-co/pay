// SPDX-License-Identifier: Apache-2.0
//! Configuration from the environment. Errors name variables, never values.
//!
//! | Variable | Required | What it is |
//! |---|---|---|
//! | `EVER_PAY_POLAR_ACCESS_TOKEN` | yes | an organization access token (or OAuth token) for Polar's API |
//! | `EVER_PAY_POLAR_SANDBOX` | no | `1` = Polar's sandbox (`sandbox-api.polar.sh`); default production |
//! | `EVER_PAY_POLAR_WEBHOOK_SECRET` | for `/hooks/polar` | the endpoint's signing secret |
//! | `EVER_PAY_POLAR_OAUTH_CLIENT_ID` | for organisation connect | the OAuth client id |
//! | `EVER_PAY_PUBLIC_URL` | for organisation connect | the API's public origin |
//! | `EVER_PAY_OPERATOR_ENTITY` | for production | the legal entity operating this deployment |
//!
//! Production Polar is a real rail: without a named operator entity it refuses to start
//! (constitution X). The sandbox needs none.

use std::fmt;

use thiserror::Error;

/// Variable names.
pub mod env {
    /// Access token.
    pub const ACCESS_TOKEN: &str = "EVER_PAY_POLAR_ACCESS_TOKEN";
    /// Sandbox switch.
    pub const SANDBOX: &str = "EVER_PAY_POLAR_SANDBOX";
    /// Webhook signing secret.
    pub const WEBHOOK_SECRET: &str = "EVER_PAY_POLAR_WEBHOOK_SECRET";
    /// OAuth client id.
    pub const OAUTH_CLIENT_ID: &str = "EVER_PAY_POLAR_OAUTH_CLIENT_ID";
    /// Public origin.
    pub const PUBLIC_URL: &str = "EVER_PAY_PUBLIC_URL";
    /// Operator entity.
    pub const OPERATOR_ENTITY: &str = "EVER_PAY_OPERATOR_ENTITY";
}

/// Polar's production API.
pub const PRODUCTION_API: &str = "https://api.polar.sh";
/// Polar's isolated sandbox API.
pub const SANDBOX_API: &str = "https://sandbox-api.polar.sh";
/// Polar's production web origin (OAuth authorize page).
pub const PRODUCTION_WEB: &str = "https://polar.sh";
/// Polar's sandbox web origin.
pub const SANDBOX_WEB: &str = "https://sandbox.polar.sh";

/// A configuration the rail refuses to start on.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("rail-polar: {0}")]
pub struct ConfigError(pub String);

/// A secret held in memory; `Debug` prints nothing of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wrap a value.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    /// The value — for the HTTP client and the HMAC only.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// The rail's configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolarConfig {
    /// The API token.
    pub access_token: Secret,
    /// Sandbox or production.
    pub sandbox: bool,
    /// The webhook endpoint's signing secret.
    pub webhook_secret: Option<Secret>,
    /// The OAuth client id for organisation connect.
    pub oauth_client_id: Option<String>,
    /// The API's public origin, without a trailing slash.
    pub public_url: Option<String>,
    /// The operator entity (required in production).
    pub operator_entity: Option<String>,
    /// Override of the API base (tests point it at a local server). `None` = Polar.
    pub api_base: Option<String>,
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

impl PolarConfig {
    /// From the process environment.
    ///
    /// # Errors
    /// See [`PolarConfig::from_lookup`].
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// From any lookup.
    ///
    /// # Errors
    /// No token; a malformed sandbox switch or public URL; production without an operator entity.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let token = non_empty(get(env::ACCESS_TOKEN))
            .ok_or_else(|| ConfigError(format!("{} is not set", env::ACCESS_TOKEN)))?;
        let sandbox = match non_empty(get(env::SANDBOX)).as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            Some(_) => return Err(ConfigError(format!("{} must be 1 or 0", env::SANDBOX))),
        };
        let operator_entity = non_empty(get(env::OPERATOR_ENTITY));
        if !sandbox && operator_entity.is_none() {
            return Err(ConfigError(format!(
                "production Polar without {} refuses to start: a real rail needs a named operator entity (constitution X); \
                 set {}=1 for the sandbox",
                env::OPERATOR_ENTITY,
                env::SANDBOX
            )));
        }
        let public_url =
            non_empty(get(env::PUBLIC_URL)).map(|u| u.trim_end_matches('/').to_owned());
        if let Some(u) = &public_url {
            let parsed = url::Url::parse(u).map_err(|_| {
                ConfigError(format!("`{}` is not an absolute URL", env::PUBLIC_URL))
            })?;
            if !matches!(parsed.scheme(), "https" | "http") {
                return Err(ConfigError(format!(
                    "`{}` must be an http(s) URL",
                    env::PUBLIC_URL
                )));
            }
        }
        Ok(Self {
            access_token: Secret::new(token),
            sandbox,
            webhook_secret: non_empty(get(env::WEBHOOK_SECRET)).map(Secret::new),
            oauth_client_id: non_empty(get(env::OAUTH_CLIENT_ID)),
            public_url,
            operator_entity,
            api_base: None,
        })
    }

    /// The API base in use.
    #[must_use]
    pub fn api_base(&self) -> &str {
        match &self.api_base {
            Some(b) => b,
            None if self.sandbox => SANDBOX_API,
            None => PRODUCTION_API,
        }
    }

    /// The web origin in use (the OAuth authorize page).
    #[must_use]
    pub fn web_base(&self) -> &'static str {
        if self.sandbox {
            SANDBOX_WEB
        } else {
            PRODUCTION_WEB
        }
    }

    /// Whether the token is scoped to one organisation (an organization access token, or an
    /// OAuth token issued for an organisation): then Polar infers the organisation and the event
    /// carries no `organization_id`.
    #[must_use]
    pub fn organisation_scoped_token(&self) -> bool {
        let t = self.access_token.expose();
        t.starts_with("polar_oat_") || t.starts_with("polar_at_o_")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn the_sandbox_starts_without_an_operator() -> Result<(), ConfigError> {
        let c = PolarConfig::from_lookup(lookup(&[
            (env::ACCESS_TOKEN, "polar_oat_x"),
            (env::SANDBOX, "1"),
        ]))?;
        assert!(c.sandbox);
        assert_eq!(c.api_base(), SANDBOX_API);
        assert_eq!(c.web_base(), SANDBOX_WEB);
        assert!(c.organisation_scoped_token());
        Ok(())
    }

    /// Known-dirty control: production without an operator entity refuses; with one it starts.
    #[test]
    fn production_needs_a_named_operator() {
        let bare =
            PolarConfig::from_lookup(lookup(&[(env::ACCESS_TOKEN, "polar_oat_SHOULD_NOT_LEAK")]));
        let err = bare.expect_err("production without an operator must refuse");
        assert!(
            err.0.contains(env::OPERATOR_ENTITY) && !err.0.contains("SHOULD_NOT_LEAK"),
            "{err}"
        );
        let named = PolarConfig::from_lookup(lookup(&[
            (env::ACCESS_TOKEN, "polar_oat_x"),
            (env::OPERATOR_ENTITY, "Ever Technologies Ltd"),
        ]))
        .expect("named operator starts");
        assert_eq!(named.api_base(), PRODUCTION_API);
    }

    #[test]
    fn malformed_configuration_refuses() {
        assert!(
            PolarConfig::from_lookup(lookup(&[])).is_err(),
            "the token is required"
        );
        assert!(
            PolarConfig::from_lookup(lookup(&[(env::ACCESS_TOKEN, "t"), (env::SANDBOX, "yes")]))
                .is_err()
        );
        assert!(
            PolarConfig::from_lookup(lookup(&[
                (env::ACCESS_TOKEN, "t"),
                (env::SANDBOX, "1"),
                (env::PUBLIC_URL, "nope")
            ]))
            .is_err()
        );
    }

    #[test]
    fn debug_never_prints_a_secret() -> Result<(), ConfigError> {
        let c = PolarConfig::from_lookup(lookup(&[
            (env::ACCESS_TOKEN, "polar_oat_SECRET_VALUE"),
            (env::SANDBOX, "1"),
            (env::WEBHOOK_SECRET, "whsec_SECRET_VALUE"),
        ]))?;
        assert!(!format!("{c:?}").contains("SECRET_VALUE"));
        Ok(())
    }
}
