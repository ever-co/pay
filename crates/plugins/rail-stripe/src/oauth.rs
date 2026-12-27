// SPDX-License-Identifier: Apache-2.0
//! Connect OAuth for **Standard** accounts (`connect.stripe.com`), which async-stripe does not
//! cover: the authorize URL, the code exchange and the deauthorization.
//!
//! The code exchange returns access and refresh tokens; they are **dropped unread**. Ever keeps
//! only the account id (`stripe_user_id`) and acts on the account with the platform key and the
//! `Stripe-Account` header (spec 005 US1: store the account id and the dashboard link only).

use std::time::Duration as StdDuration;

use serde::Deserialize;

use ever_pay_rail_api::RailError;

use crate::client::{TokenBucket, backoff};
use crate::config::{ConfigError, Secret, StripeConfig, env};

const CONNECT_BASE: &str = "https://connect.stripe.com";
const MAX_ATTEMPTS: u32 = 4;

/// The OAuth half of the rail.
pub(crate) struct OAuth {
    http: reqwest::Client,
    base: String,
    secret: Secret,
}

#[derive(Debug, Deserialize)]
struct TokenAnswer {
    stripe_user_id: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeauthorizeAnswer {
    stripe_user_id: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

impl OAuth {
    pub(crate) fn new(config: &StripeConfig) -> Result<Self, ConfigError> {
        let http = reqwest::Client::builder()
            .timeout(StdDuration::from_secs(30))
            .build()
            .map_err(|e| ConfigError(format!("the OAuth client could not be built: {e}")))?;
        Ok(Self {
            http,
            base: config
                .connect_base
                .clone()
                .unwrap_or_else(|| CONNECT_BASE.to_owned()),
            secret: config.secret_key.clone(),
        })
    }

    /// `https://connect.stripe.com/oauth/authorize?response_type=code&client_id=…&scope=read_write
    /// &state=…&redirect_uri={EVER_PAY_PUBLIC_URL}/v1/connect/callback[&stripe_user[email]=…]`.
    pub(crate) fn authorize_url(
        &self,
        config: &StripeConfig,
        state: &str,
        email: Option<&str>,
    ) -> Result<String, RailError> {
        let client_id = config.connect_client_id.as_deref().ok_or_else(|| {
            RailError::NotConfigured(format!("{} is not set", env::CONNECT_CLIENT_ID))
        })?;
        let redirect = config
            .connect_redirect_uri()
            .ok_or_else(|| RailError::NotConfigured(format!("{} is not set", env::PUBLIC_URL)))?;
        if state.is_empty() {
            return Err(RailError::Invalid(
                "the connect state must not be empty".into(),
            ));
        }
        let mut params = vec![
            ("response_type", "code"),
            ("client_id", client_id),
            ("scope", "read_write"),
            ("state", state),
            ("redirect_uri", redirect.as_str()),
        ];
        if let Some(e) = email {
            params.push(("stripe_user[email]", e));
        }
        url::Url::parse_with_params(&format!("{CONNECT_BASE}/oauth/authorize"), &params)
            .map(String::from)
            .map_err(|e| RailError::Invalid(format!("connect url: {e}")))
    }

    async fn post_form<T: for<'de> Deserialize<'de>>(
        &self,
        bucket: &TokenBucket,
        what: &str,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<(u16, T), RailError> {
        let url = format!("{}{path}", self.base);
        let mut n = 0;
        loop {
            bucket.acquire().await;
            let sent = self
                .http
                .post(&url)
                .basic_auth(self.secret.expose(), None::<&str>)
                .form(form)
                .send()
                .await;
            let transient = match sent {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if status != 429 && status < 500 {
                        let body = resp.json::<T>().await.map_err(|e| {
                            RailError::Invalid(format!("{what}: unreadable answer: {e}"))
                        })?;
                        return Ok((status, body));
                    }
                    format!("{what}: status {status}")
                }
                Err(e) => format!("{what}: {}", e.without_url()),
            };
            if n + 1 >= MAX_ATTEMPTS {
                return Err(RailError::Transient(transient));
            }
            tracing::warn!(
                call = what,
                attempt = n + 1,
                "stripe connect call failed transiently; retrying"
            );
            tokio::time::sleep(backoff(n)).await;
            n += 1;
        }
    }

    /// Exchange the authorization code; return the account id only.
    pub(crate) async fn exchange(
        &self,
        bucket: &TokenBucket,
        code: &str,
    ) -> Result<String, RailError> {
        if code.is_empty() {
            return Err(RailError::Invalid(
                "the connect callback carried no code".into(),
            ));
        }
        let (status, answer) = self
            .post_form::<TokenAnswer>(
                bucket,
                "connect.finish",
                "/oauth/token",
                &[("grant_type", "authorization_code"), ("code", code)],
            )
            .await?;
        match answer {
            TokenAnswer {
                stripe_user_id: Some(id),
                error: None,
                ..
            } if status < 300 && id.starts_with("acct_") => Ok(id),
            TokenAnswer {
                error,
                error_description,
                ..
            } => Err(RailError::Invalid(format!(
                "Stripe refused the connect code ({}): {}",
                error.unwrap_or_else(|| format!("status {status}")),
                error_description.unwrap_or_default()
            ))),
        }
    }

    /// Revoke Ever's access. An account already disconnected is a success.
    pub(crate) async fn deauthorize(
        &self,
        bucket: &TokenBucket,
        config: &StripeConfig,
        account_ref: &str,
    ) -> Result<(), RailError> {
        let client_id = config.connect_client_id.as_deref().ok_or_else(|| {
            RailError::NotConfigured(format!("{} is not set", env::CONNECT_CLIENT_ID))
        })?;
        let (status, answer) = self
            .post_form::<DeauthorizeAnswer>(
                bucket,
                "disconnect",
                "/oauth/deauthorize",
                &[("client_id", client_id), ("stripe_user_id", account_ref)],
            )
            .await?;
        match answer {
            DeauthorizeAnswer {
                stripe_user_id: Some(id),
                ..
            } if status < 300 && id == account_ref => Ok(()),
            // "This application is not connected to stripe account acct_…": already gone.
            DeauthorizeAnswer { error: Some(e), .. } if e == "invalid_client" => Ok(()),
            DeauthorizeAnswer {
                error,
                error_description,
                ..
            } => Err(RailError::Invalid(format!(
                "Stripe refused the disconnect ({}): {}",
                error.unwrap_or_else(|| format!("status {status}")),
                error_description.unwrap_or_default()
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn config(pairs: &[(&str, &str)]) -> Result<StripeConfig, ConfigError> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        StripeConfig::from_lookup(move |k| map.get(k).cloned())
    }

    #[test]
    fn the_authorize_url_is_standard_read_write_with_the_public_callback() -> Result<(), String> {
        let c = config(&[
            (env::SECRET_KEY, "sk_test_x"),
            (env::CONNECT_CLIENT_ID, "ca_TestClient"),
            (env::PUBLIC_URL, "https://pay.example.com"),
        ])
        .map_err(|e| e.0)?;
        let o = OAuth::new(&c).map_err(|e| e.0)?;
        let url = o
            .authorize_url(&c, "st_123", Some("ada@example.com"))
            .map_err(|e| e.to_string())?;
        let parsed = url::Url::parse(&url).map_err(|e| e.to_string())?;
        assert_eq!(parsed.host_str(), Some("connect.stripe.com"));
        assert_eq!(parsed.path(), "/oauth/authorize");
        let q: BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(q.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            q.get("client_id").map(String::as_str),
            Some("ca_TestClient")
        );
        assert_eq!(q.get("scope").map(String::as_str), Some("read_write"));
        assert_eq!(q.get("state").map(String::as_str), Some("st_123"));
        assert_eq!(
            q.get("redirect_uri").map(String::as_str),
            Some("https://pay.example.com/v1/connect/callback")
        );
        assert_eq!(
            q.get("stripe_user[email]").map(String::as_str),
            Some("ada@example.com")
        );
        assert!(!url.contains("sk_test"), "the secret never reaches a URL");
        Ok(())
    }

    #[test]
    fn connect_without_its_configuration_is_not_configured() -> Result<(), String> {
        let c = config(&[(env::SECRET_KEY, "sk_test_x")]).map_err(|e| e.0)?;
        let o = OAuth::new(&c).map_err(|e| e.0)?;
        assert!(matches!(
            o.authorize_url(&c, "s", None),
            Err(RailError::NotConfigured(_))
        ));
        Ok(())
    }
}
