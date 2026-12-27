// SPDX-License-Identifier: Apache-2.0
//! Configuration from the environment — one prefix, safe defaults, no secret ever echoed.
//!
//! | Variable | Required | What it is |
//! |---|---|---|
//! | `EVER_PAY_STRIPE_SECRET_KEY` | yes | the platform's secret (`sk_`) or restricted (`rk_`) key |
//! | `EVER_PAY_STRIPE_PUBLISHABLE_KEY` | for the save-method page | `pk_` key served to the hosted page |
//! | `EVER_PAY_STRIPE_CONNECT_CLIENT_ID` | for connect | the Connect application id (`ca_…`) |
//! | `EVER_PAY_STRIPE_WEBHOOK_SECRET` | for `/hooks/stripe` | the platform endpoint's signing secret |
//! | `EVER_PAY_STRIPE_CONNECT_WEBHOOK_SECRET` | for `/hooks/stripe/connect` | the Connect endpoint's secret |
//! | `EVER_PAY_PUBLIC_URL` | for connect and 3DS | the API's public origin (`https://pay.example.com`) |
//! | `EVER_PAY_STRIPE_LIVE_MODE_ACK` | for a live key | must be `1` |
//! | `EVER_PAY_OPERATOR_ENTITY` | for a live key | the legal entity that operates this deployment |
//!
//! **A live key refuses to boot** unless the operator typed `EVER_PAY_STRIPE_LIVE_MODE_ACK=1` and
//! named the operator entity (constitution X: a real rail without a named operator entity refuses
//! to boot). Errors name the variable, never its value.

use std::fmt;

use thiserror::Error;

/// Variable names.
pub mod env {
    /// Secret or restricted key.
    pub const SECRET_KEY: &str = "EVER_PAY_STRIPE_SECRET_KEY";
    /// Publishable key.
    pub const PUBLISHABLE_KEY: &str = "EVER_PAY_STRIPE_PUBLISHABLE_KEY";
    /// Connect application id.
    pub const CONNECT_CLIENT_ID: &str = "EVER_PAY_STRIPE_CONNECT_CLIENT_ID";
    /// Platform endpoint signing secret.
    pub const WEBHOOK_SECRET: &str = "EVER_PAY_STRIPE_WEBHOOK_SECRET";
    /// Connect endpoint signing secret.
    pub const CONNECT_WEBHOOK_SECRET: &str = "EVER_PAY_STRIPE_CONNECT_WEBHOOK_SECRET";
    /// The API's public origin.
    pub const PUBLIC_URL: &str = "EVER_PAY_PUBLIC_URL";
    /// The live-mode acknowledgement.
    pub const LIVE_MODE_ACK: &str = "EVER_PAY_STRIPE_LIVE_MODE_ACK";
    /// The operator entity.
    pub const OPERATOR_ENTITY: &str = "EVER_PAY_OPERATOR_ENTITY";
}

/// A configuration the rail refuses to start on. The message names variables, never values.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("rail-stripe: {0}")]
pub struct ConfigError(pub String);

/// Which side of Stripe's line a key is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMode {
    /// `sk_test_` / `rk_test_` / `pk_test_`.
    Test,
    /// `sk_live_` / `rk_live_` / `pk_live_`.
    Live,
}

impl KeyMode {
    /// `test` or `live`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Live => "live",
        }
    }
}

/// A secret held in memory. `Debug` prints nothing of it.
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
pub struct StripeConfig {
    /// The platform's secret or restricted key.
    pub secret_key: Secret,
    /// Test or live, from the key's prefix.
    pub mode: KeyMode,
    /// Served to the hosted save-method page.
    pub publishable_key: Option<String>,
    /// The Connect application id (`ca_…`).
    pub connect_client_id: Option<String>,
    /// The platform endpoint's signing secret.
    pub webhook_secret: Option<Secret>,
    /// The Connect endpoint's signing secret.
    pub connect_webhook_secret: Option<Secret>,
    /// The API's public origin, without a trailing slash.
    pub public_url: Option<String>,
    /// The operator entity (required for a live key).
    pub operator_entity: Option<String>,
    /// Override of the Stripe API base (tests point it at a local server). `None` = Stripe.
    pub api_base: Option<String>,
    /// Override of the Connect OAuth base (`https://connect.stripe.com`). `None` = Stripe.
    pub connect_base: Option<String>,
}

/// Classify a secret or restricted key by prefix alone.
///
/// # Errors
/// A message naming `variable` — never the value — for any other shape.
pub fn classify_secret(variable: &str, key: &str) -> Result<KeyMode, ConfigError> {
    if key.starts_with("sk_test_") || key.starts_with("rk_test_") {
        Ok(KeyMode::Test)
    } else if key.starts_with("sk_live_") || key.starts_with("rk_live_") {
        Ok(KeyMode::Live)
    } else {
        Err(ConfigError(format!(
            "`{variable}` does not look like a Stripe secret or restricted key (sk_test_, rk_test_, \
             sk_live_, rk_live_); refusing to start on a key of unknown mode"
        )))
    }
}

/// Classify a publishable key.
///
/// # Errors
/// A message naming `variable` for any other shape.
pub fn classify_publishable(variable: &str, key: &str) -> Result<KeyMode, ConfigError> {
    if key.starts_with("pk_test_") {
        Ok(KeyMode::Test)
    } else if key.starts_with("pk_live_") {
        Ok(KeyMode::Live)
    } else {
        Err(ConfigError(format!(
            "`{variable}` does not look like a Stripe publishable key (pk_test_, pk_live_)"
        )))
    }
}

/// The live gate: a live key needs the typed acknowledgement and a named operator entity.
///
/// # Errors
/// What is missing, by variable name.
pub fn live_gate(
    mode: KeyMode,
    ack: Option<&str>,
    operator_entity: Option<&str>,
) -> Result<(), ConfigError> {
    if mode == KeyMode::Test {
        return Ok(());
    }
    if ack.map(str::trim) != Some("1") {
        return Err(ConfigError(format!(
            "`{}` holds a live key; set {}=1 to acknowledge that this deployment moves real money",
            env::SECRET_KEY,
            env::LIVE_MODE_ACK
        )));
    }
    if operator_entity.map(str::trim).is_none_or(str::is_empty) {
        return Err(ConfigError(format!(
            "`{}` holds a live key but {} is not set; a real rail without a named operator entity \
             refuses to start (constitution X)",
            env::SECRET_KEY,
            env::OPERATOR_ENTITY
        )));
    }
    Ok(())
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

impl StripeConfig {
    /// The configuration from the process environment.
    ///
    /// # Errors
    /// See [`StripeConfig::from_lookup`].
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// The configuration from any lookup (tests pass a map; the process passes the environment —
    /// mutating the environment is `unsafe` in edition 2024 and this workspace forbids it).
    ///
    /// # Errors
    /// A missing or malformed secret key, a publishable key of the other mode, a malformed public
    /// URL or Connect client id, or a live key without the gate.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let secret = non_empty(get(env::SECRET_KEY))
            .ok_or_else(|| ConfigError(format!("{} is not set", env::SECRET_KEY)))?;
        let mode = classify_secret(env::SECRET_KEY, &secret)?;
        let operator_entity = non_empty(get(env::OPERATOR_ENTITY));
        live_gate(
            mode,
            get(env::LIVE_MODE_ACK).as_deref(),
            operator_entity.as_deref(),
        )?;

        let publishable_key = non_empty(get(env::PUBLISHABLE_KEY));
        if let Some(pk) = &publishable_key {
            let pk_mode = classify_publishable(env::PUBLISHABLE_KEY, pk)?;
            if pk_mode != mode {
                return Err(ConfigError(format!(
                    "`{}` is a {} key while `{}` is a {} key: the hosted page and the server would \
                     work in different modes",
                    env::PUBLISHABLE_KEY,
                    pk_mode.as_str(),
                    env::SECRET_KEY,
                    mode.as_str()
                )));
            }
        }
        let connect_client_id = non_empty(get(env::CONNECT_CLIENT_ID));
        if let Some(id) = &connect_client_id
            && !id.starts_with("ca_")
        {
            return Err(ConfigError(format!(
                "`{}` must be a Connect application id (ca_…)",
                env::CONNECT_CLIENT_ID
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
            if mode == KeyMode::Live && parsed.scheme() != "https" {
                return Err(ConfigError(format!(
                    "`{}` must be https with a live key",
                    env::PUBLIC_URL
                )));
            }
        }
        Ok(Self {
            secret_key: Secret::new(secret),
            mode,
            publishable_key,
            connect_client_id,
            webhook_secret: non_empty(get(env::WEBHOOK_SECRET)).map(Secret::new),
            connect_webhook_secret: non_empty(get(env::CONNECT_WEBHOOK_SECRET)).map(Secret::new),
            public_url,
            operator_entity,
            api_base: None,
            connect_base: None,
        })
    }

    /// The OAuth redirect: `{EVER_PAY_PUBLIC_URL}/v1/connect/callback` (spec 004 mvp surface).
    #[must_use]
    pub fn connect_redirect_uri(&self) -> Option<String> {
        self.public_url
            .as_ref()
            .map(|u| format!("{u}/v1/connect/callback"))
    }

    /// Where Stripe sends a payer back after authenticating a card (3DS) on the first block.
    #[must_use]
    pub fn authentication_return_url(&self) -> Option<String> {
        self.public_url
            .as_ref()
            .map(|u| format!("{u}/p/authenticated"))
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
    fn a_test_key_starts_and_restricted_keys_are_allowed() -> Result<(), ConfigError> {
        let c = StripeConfig::from_lookup(lookup(&[(env::SECRET_KEY, "sk_test_abc")]))?;
        assert_eq!(c.mode, KeyMode::Test);
        let r = StripeConfig::from_lookup(lookup(&[(env::SECRET_KEY, "rk_test_abc")]))?;
        assert_eq!(r.mode, KeyMode::Test);
        Ok(())
    }

    /// Known-dirty control: a live key without the gate MUST refuse; the same key with both parts
    /// of the gate MUST start — so the refusal is about the gate, not about the key.
    #[test]
    fn a_live_key_refuses_without_the_ack_and_the_operator_entity() {
        for key in ["sk_live_SHOULD_NOT_LEAK", "rk_live_SHOULD_NOT_LEAK"] {
            let bare = StripeConfig::from_lookup(lookup(&[(env::SECRET_KEY, key)]));
            let err = bare.expect_err("a bare live key must refuse");
            assert!(err.0.contains(env::LIVE_MODE_ACK), "{err}");
            assert!(
                !err.0.contains("SHOULD_NOT_LEAK"),
                "the key was echoed: {err}"
            );

            let ack_only = StripeConfig::from_lookup(lookup(&[
                (env::SECRET_KEY, key),
                (env::LIVE_MODE_ACK, "1"),
            ]));
            let err = ack_only.expect_err("a live key with no operator entity must refuse");
            assert!(err.0.contains(env::OPERATOR_ENTITY), "{err}");

            let wrong_ack = StripeConfig::from_lookup(lookup(&[
                (env::SECRET_KEY, key),
                (env::LIVE_MODE_ACK, "true"),
                (env::OPERATOR_ENTITY, "Ever Technologies Ltd"),
            ]));
            assert!(wrong_ack.is_err(), "only the literal 1 acknowledges");

            let entity_only = StripeConfig::from_lookup(lookup(&[
                (env::SECRET_KEY, key),
                (env::OPERATOR_ENTITY, "Ever Technologies Ltd"),
            ]));
            assert!(entity_only.is_err());

            let gated = StripeConfig::from_lookup(lookup(&[
                (env::SECRET_KEY, key),
                (env::LIVE_MODE_ACK, "1"),
                (env::OPERATOR_ENTITY, "Ever Technologies Ltd"),
            ]))
            .expect("both parts of the gate open it");
            assert_eq!(gated.mode, KeyMode::Live);
        }
    }

    #[test]
    fn malformed_keys_refuse_without_echo() {
        let err = StripeConfig::from_lookup(lookup(&[(env::SECRET_KEY, "pk_test_NOT_A_SECRET")]))
            .expect_err("a publishable key is not a secret key");
        assert!(
            err.0.contains(env::SECRET_KEY) && !err.0.contains("NOT_A_SECRET"),
            "{err}"
        );
        assert!(
            StripeConfig::from_lookup(lookup(&[])).is_err(),
            "the secret key is required"
        );
        let mixed = StripeConfig::from_lookup(lookup(&[
            (env::SECRET_KEY, "sk_test_x"),
            (env::PUBLISHABLE_KEY, "pk_live_x"),
        ]));
        assert!(
            mixed.is_err(),
            "the publishable key must match the secret's mode"
        );
        let bad_ca = StripeConfig::from_lookup(lookup(&[
            (env::SECRET_KEY, "sk_test_x"),
            (env::CONNECT_CLIENT_ID, "acct_1"),
        ]));
        assert!(bad_ca.is_err());
        let bad_url = StripeConfig::from_lookup(lookup(&[
            (env::SECRET_KEY, "sk_test_x"),
            (env::PUBLIC_URL, "pay.example.com"),
        ]));
        assert!(bad_url.is_err());
    }

    #[test]
    fn the_redirect_uri_is_the_public_callback() -> Result<(), ConfigError> {
        let c = StripeConfig::from_lookup(lookup(&[
            (env::SECRET_KEY, "sk_test_x"),
            (env::PUBLIC_URL, "https://pay.example.com/"),
        ]))?;
        assert_eq!(
            c.connect_redirect_uri().as_deref(),
            Some("https://pay.example.com/v1/connect/callback")
        );
        Ok(())
    }

    #[test]
    fn debug_never_prints_a_secret() -> Result<(), ConfigError> {
        let c = StripeConfig::from_lookup(lookup(&[
            (env::SECRET_KEY, "sk_test_SECRET_VALUE"),
            (env::WEBHOOK_SECRET, "whsec_SECRET_VALUE"),
        ]))?;
        let printed = format!("{c:?}");
        assert!(!printed.contains("SECRET_VALUE"), "{printed}");
        Ok(())
    }
}
