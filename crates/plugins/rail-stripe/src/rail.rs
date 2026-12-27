// SPDX-License-Identifier: Apache-2.0
//! [`MerchantPayeeRail`] over Stripe Connect **Standard** accounts and **direct charges**.
//!
//! | contract | Stripe |
//! |---|---|
//! | `connect_start` | `https://connect.stripe.com/oauth/authorize?scope=read_write…` |
//! | `connect_finish` | `POST connect.stripe.com/oauth/token` → `stripe_user_id`; tokens dropped unread |
//! | `account` | `GET /v1/accounts/{acct}` |
//! | `disconnect` | `POST connect.stripe.com/oauth/deauthorize` |
//! | `setup_start` | Customer + SetupIntent (`usage=off_session`) on the **platform** account |
//! | `setup_finish` | `GET /v1/setup_intents/{seti}` (expanded method), must be `succeeded` |
//! | `ensure_customer_on_account` | `POST /v1/customers` with `Stripe-Account` |
//! | `clone_method` | `POST /v1/payment_methods {customer, payment_method}` + attach, with `Stripe-Account` |
//! | `authorize` | PaymentIntent `capture_method=manual confirm=true` + `application_fee_amount` |
//! | `capture` | `POST /v1/payment_intents/{pi}/capture {amount_to_capture, application_fee_amount}` |
//! | `release` | `POST /v1/payment_intents/{pi}/cancel` (already cancelled = success) |
//! | `charge` | PaymentIntent `confirm=true off_session=true` (bank debit under the cloned mandate) |
//! | `refund` | `POST /v1/refunds {refund_application_fee}` with `Stripe-Account` |
//! | `balance` | `GET /v1/balance` with `Stripe-Account` |
//!
//! Every write carries the caller's idempotency key (suffixed when one contract call makes two
//! Stripe writes). Every reference handed back is a Stripe id as an opaque string; the charge
//! reference is the PaymentIntent id throughout. Nothing here holds a database handle.

use std::collections::HashMap;

use async_trait::async_trait;
use sha2::{Digest as _, Sha256};
use stripe::{AccountId, Client, ClientBuilder, RequestStrategy, StripeError, StripeRequest as _};
use stripe_connect::account::RetrieveAccount;
use stripe_core::balance::RetrieveForMyAccountBalance;
use stripe_core::customer::{CreateCustomer, RetrieveCustomer, RetrieveCustomerReturned};
use stripe_core::payment_intent::{
    CancelPaymentIntent, CapturePaymentIntent, CreatePaymentIntent, CreatePaymentIntentOffSession,
    CreatePaymentIntentPaymentMethodOptions, CreatePaymentIntentPaymentMethodOptionsCard,
    CreatePaymentIntentPaymentMethodOptionsCardRequestThreeDSecure, RetrievePaymentIntent,
};
use stripe_core::refund::CreateRefund;
use stripe_core::setup_intent::{
    CreateSetupIntent, CreateSetupIntentPaymentMethodOptions,
    CreateSetupIntentPaymentMethodOptionsCard,
    CreateSetupIntentPaymentMethodOptionsCardRequestThreeDSecure,
    CreateSetupIntentPaymentMethodOptionsUsBankAccount,
    CreateSetupIntentPaymentMethodOptionsUsBankAccountFinancialConnections,
    CreateSetupIntentPaymentMethodOptionsUsBankAccountFinancialConnectionsPermissions,
    CreateSetupIntentPaymentMethodOptionsUsBankAccountVerificationMethod, CreateSetupIntentUsage,
    RetrieveSetupIntent,
};
use stripe_payment::payment_method::{
    AttachPaymentMethod, CreatePaymentMethod, RetrievePaymentMethod,
};
use stripe_shared::{
    PaymentIntent, PaymentIntentCaptureMethod, PaymentIntentStatus, PaymentMethod,
    SetupIntentStatus,
};

use ever_pay_core::{Currency, Instant, Money};
use ever_pay_rail_api::{
    Authorization, AuthorizeRequest, CaptureRequest, ChargeOutcome, ChargeRequest, ConnectStart,
    ConnectedAccount, Endpoint, MerchantPayeeRail, MethodKind, Notification, ProviderBalance,
    RailEconomics, RailError, RefundOutcome, RefundRequest, SavedMethod, SetupStart,
};

use crate::account::{AccountFacts, connected_account};
use crate::client::{TokenBucket, idempotency, map_error, with_retries};
use crate::config::{ConfigError, KeyMode, StripeConfig};
use crate::economics::{Pricing, pricing};
use crate::oauth::OAuth;
use crate::webhook;

const NS_PER_S: i64 = 1_000_000_000;

/// Attempts per call, the first included.
const MAX_ATTEMPTS: u32 = 4;

/// The Stripe rail. Construct once; share as `Arc<dyn MerchantPayeeRail>`.
pub struct StripeRail {
    config: StripeConfig,
    client: Client,
    oauth: OAuth,
    pricing: Pricing,
    bucket: TokenBucket,
}

/// Manual: the client holds the secret key, so only the mode and what is configured are printed.
impl std::fmt::Debug for StripeRail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripeRail")
            .field("mode", &self.config.mode)
            .field("connect", &self.config.connect_client_id.is_some())
            .field("pricing_checked_on", &self.pricing.checked_on)
            .finish_non_exhaustive()
    }
}

impl StripeRail {
    /// The rail from the process environment.
    ///
    /// # Errors
    /// See [`StripeConfig::from_lookup`] — including the live-key refusal.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::new(StripeConfig::from_env()?)
    }

    /// The rail from a configuration.
    ///
    /// # Errors
    /// An unreadable pricing fixture or an HTTP client that cannot be built.
    pub fn new(config: StripeConfig) -> Result<Self, ConfigError> {
        let pricing = pricing(config.mode).map_err(ConfigError)?;
        // async-stripe's client has no timeout by default; a hung attempt must end and be retried
        // (with the same idempotency key) rather than hold a job forever.
        let mut builder = ClientBuilder::new(config.secret_key.expose())
            .timeout(std::time::Duration::from_secs(30));
        if let Some(base) = &config.api_base {
            builder = builder.url(base.clone());
        }
        let client = builder
            .build()
            .map_err(|e| ConfigError(format!("the Stripe client could not be built: {e}")))?;
        let oauth = OAuth::new(&config)?;
        let bucket = TokenBucket::new(pricing.card.request_budget_per_second);
        if config.mode == KeyMode::Live {
            tracing::warn!(
                operator = config.operator_entity.as_deref().unwrap_or_default(),
                "rail-stripe: LIVE key — real money moves on connected accounts under this operator"
            );
        }
        Ok(Self {
            config,
            client,
            oauth,
            pricing,
            bucket,
        })
    }

    /// Test or live.
    #[must_use]
    pub fn mode(&self) -> KeyMode {
        self.config.mode
    }

    async fn call<T, F, Fut>(&self, what: &str, attempt: F) -> Result<T, RailError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, StripeError>>,
    {
        with_retries(&self.bucket, MAX_ATTEMPTS, what, attempt)
            .await
            .map_err(|e| map_error(what, e))
    }

    fn horizon_ns(&self) -> i64 {
        self.pricing
            .card
            .authorization_horizon_ns
            .unwrap_or_default()
    }

    async fn retrieve_intent(
        &self,
        account: &AccountId,
        id: &str,
        what: &str,
    ) -> Result<PaymentIntent, RailError> {
        let req = RetrievePaymentIntent::new(id)
            .expand(vec!["latest_charge.balance_transaction".to_owned()]);
        self.call(what, || {
            req.customize()
                .account_id(account.clone())
                .request_strategy(RequestStrategy::Once)
                .send(&self.client)
        })
        .await
    }
}

/// USD only.
fn stripe_currency(currency: Currency) -> Result<stripe_types::Currency, RailError> {
    match currency {
        Currency::Usd => Ok(stripe_types::Currency::USD),
        other => Err(RailError::Invalid(format!(
            "{other} is not offered (USD only)"
        ))),
    }
}

fn account_id(account_ref: &str) -> Result<AccountId, RailError> {
    if account_ref.starts_with("acct_") {
        Ok(AccountId::from(account_ref))
    } else {
        Err(RailError::Invalid(format!(
            "`{account_ref}` is not a Stripe account reference"
        )))
    }
}

fn suffixed(key: &str, suffix: &str) -> Result<RequestStrategy, RailError> {
    idempotency(&format!("{key}:{suffix}"))
}

fn secs_to_instant(secs: i64) -> Instant {
    Instant::from_ns(secs.saturating_mul(NS_PER_S))
}

/// Where the card's authorization lapses: the charge's `capture_before` when Stripe states it,
/// else the intent's creation plus the method's horizon (Visa MIT: 4 d 18 h).
fn expires_at(intent: &PaymentIntent, horizon_ns: i64) -> Instant {
    let stated = intent
        .latest_charge
        .as_ref()
        .and_then(|c| c.as_object())
        .and_then(|c| c.payment_method_details.as_ref())
        .and_then(|d| d.card.as_ref())
        .and_then(|card| card.capture_before);
    match stated {
        Some(secs) => secs_to_instant(secs),
        None => Instant::from_ns(
            intent
                .created
                .saturating_mul(NS_PER_S)
                .saturating_add(horizon_ns),
        ),
    }
}

/// The processing fee Stripe deducted, when the balance transaction was expanded.
fn rail_cost(intent: &PaymentIntent) -> Option<i64> {
    intent
        .latest_charge
        .as_ref()
        .and_then(|c| c.as_object())
        .and_then(|c| c.balance_transaction.as_ref())
        .and_then(|bt| bt.as_object())
        .map(|bt| bt.fee)
}

/// The payer's next step when Stripe asks for one: the hosted redirect when it gave one.
fn next_action_url(intent: &PaymentIntent) -> Option<String> {
    intent
        .next_action
        .as_ref()
        .and_then(|a| a.redirect_to_url.as_ref())
        .and_then(|r| r.url.clone())
}

fn last_decline(intent: &PaymentIntent) -> String {
    intent
        .last_payment_error
        .as_deref()
        .map_or_else(|| "card_declined".to_owned(), crate::client::decline_code)
}

fn check_amount(
    amount_minor: i64,
    fee_minor: i64,
    economics: &RailEconomics,
) -> Result<(), RailError> {
    if amount_minor < economics.min_amount_minor {
        return Err(RailError::Invalid(format!(
            "{amount_minor} minor units is below the rail's minimum of {}",
            economics.min_amount_minor
        )));
    }
    if fee_minor < 0 || fee_minor >= amount_minor {
        return Err(RailError::Invalid(
            "the application fee must be at least zero and less than the amount".into(),
        ));
    }
    Ok(())
}

fn saved_method(pm: &PaymentMethod) -> Result<SavedMethod, RailError> {
    if let Some(card) = &pm.card {
        return Ok(SavedMethod {
            method_ref: pm.id.to_string(),
            kind: MethodKind::Card,
            brand: Some(card.brand.clone()),
            last4: Some(card.last4.clone()),
            exp_month: u8::try_from(card.exp_month).ok(),
            exp_year: u16::try_from(card.exp_year).ok(),
            funding: Some(card.funding.clone()),
            country: card.country.clone(),
        });
    }
    if let Some(bank) = &pm.us_bank_account {
        return Ok(SavedMethod {
            method_ref: pm.id.to_string(),
            kind: MethodKind::UsBankAccount,
            brand: bank.bank_name.clone(),
            last4: bank.last4.clone(),
            exp_month: None,
            exp_year: None,
            funding: None,
            country: Some("US".to_owned()),
        });
    }
    Err(RailError::Invalid(format!(
        "payment method `{}` is neither a card nor a US bank account",
        pm.id
    )))
}

fn metadata(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[async_trait]
impl MerchantPayeeRail for StripeRail {
    fn id(&self) -> &'static str {
        "stripe"
    }

    fn economics(&self, method: MethodKind) -> RailEconomics {
        self.pricing.of(method).clone()
    }

    fn methods(&self) -> Vec<MethodKind> {
        vec![MethodKind::Card, MethodKind::UsBankAccount]
    }

    /// `return_url` is where the action layer sends the payee after the callback; Stripe itself
    /// always returns to the registered `{EVER_PAY_PUBLIC_URL}/v1/connect/callback`.
    async fn connect_start(
        &self,
        state: &str,
        _return_url: &str,
        email: Option<&str>,
    ) -> Result<ConnectStart, RailError> {
        Ok(ConnectStart {
            url: self.oauth.authorize_url(&self.config, state, email)?,
        })
    }

    async fn connect_finish(&self, code: &str) -> Result<ConnectedAccount, RailError> {
        let account_ref = self.oauth.exchange(&self.bucket, code).await?;
        self.account(&account_ref).await
    }

    async fn account(&self, account_ref: &str) -> Result<ConnectedAccount, RailError> {
        let id = account_id(account_ref)?;
        let req = RetrieveAccount::new(id);
        let a = self
            .call("account", || {
                req.customize()
                    .request_strategy(RequestStrategy::Once)
                    .send(&self.client)
            })
            .await?;
        let controller = a.controller.as_ref();
        Ok(connected_account(AccountFacts {
            id: a.id.to_string(),
            charges_enabled: a.charges_enabled.unwrap_or(false),
            currently_due: a
                .requirements
                .as_ref()
                .and_then(|r| r.currently_due.clone())
                .unwrap_or_default(),
            country: a.country.clone(),
            default_currency: a.default_currency.as_ref().map(ToString::to_string),
            controller_type: controller.map(|c| c.type_.as_str().to_owned()),
            is_controller: controller.and_then(|c| c.is_controller),
            dashboard_type: controller
                .and_then(|c| c.stripe_dashboard.as_ref())
                .map(|d| d.type_.as_str().to_owned()),
        }))
    }

    async fn disconnect(&self, account_ref: &str) -> Result<(), RailError> {
        account_id(account_ref)?;
        self.oauth
            .deauthorize(&self.bucket, &self.config, account_ref)
            .await
    }

    async fn setup_start(
        &self,
        customer_ref: Option<&str>,
        kind: MethodKind,
        email: Option<&str>,
        mandate_text: &str,
        idempotency_key: &str,
    ) -> Result<SetupStart, RailError> {
        let customer = match customer_ref {
            Some(c) => c.to_owned(),
            None => {
                let mut req = CreateCustomer::new().metadata(metadata(&[("ever_pay", "payer")]));
                if let Some(e) = email {
                    req = req.email(e);
                }
                let strategy = suffixed(idempotency_key, "customer")?;
                let c = self
                    .call("setup.customer", || {
                        req.customize()
                            .request_strategy(strategy.clone())
                            .send(&self.client)
                    })
                    .await?;
                c.id.to_string()
            }
        };
        let mandate_digest = hex::encode(Sha256::digest(mandate_text.as_bytes()));
        let mut req = CreateSetupIntent::new()
            .customer(customer.clone())
            .usage(CreateSetupIntentUsage::OffSession)
            .payment_method_types(vec![kind.as_str().to_owned()])
            .metadata(metadata(&[
                ("ever_pay_kind", kind.as_str()),
                ("ever_pay_mandate_sha256", &mandate_digest),
            ]));
        if kind == MethodKind::Card {
            // The 3D Secure challenge happens here, with the payer present on the hosted page:
            // it is the card's first use, and later blocks are merchant-initiated.
            let mut card = CreateSetupIntentPaymentMethodOptionsCard::new();
            card.request_three_d_secure =
                Some(CreateSetupIntentPaymentMethodOptionsCardRequestThreeDSecure::Any);
            let mut options = CreateSetupIntentPaymentMethodOptions::new();
            options.card = Some(card);
            req = req.payment_method_options(options);
        }
        if kind == MethodKind::UsBankAccount {
            let mut fc =
                CreateSetupIntentPaymentMethodOptionsUsBankAccountFinancialConnections::new();
            fc.permissions = Some(vec![CreateSetupIntentPaymentMethodOptionsUsBankAccountFinancialConnectionsPermissions::PaymentMethod]);
            let mut bank = CreateSetupIntentPaymentMethodOptionsUsBankAccount::new();
            bank.financial_connections = Some(fc);
            bank.verification_method = Some(
                CreateSetupIntentPaymentMethodOptionsUsBankAccountVerificationMethod::Automatic,
            );
            let mut options = CreateSetupIntentPaymentMethodOptions::new();
            options.us_bank_account = Some(bank);
            req = req.payment_method_options(options);
        }
        let strategy = suffixed(idempotency_key, "setup")?;
        let si = self
            .call("setup.start", || {
                req.customize()
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        Ok(SetupStart {
            platform_customer_ref: customer,
            setup_ref: si.id.to_string(),
            client_secret: si.client_secret.clone(),
            publishable_key: self.config.publishable_key.clone(),
        })
    }

    async fn setup_finish(
        &self,
        setup: &SetupStart,
        payload: &serde_json::Value,
    ) -> Result<SavedMethod, RailError> {
        let seti = payload
            .get("setup_intent")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| RailError::Invalid("the page returned no `setup_intent`".into()))?;
        if seti != setup.setup_ref {
            return Err(RailError::Invalid(
                "the returned setup does not belong to this session".into(),
            ));
        }
        let req = RetrieveSetupIntent::new(seti).expand(vec!["payment_method".to_owned()]);
        let si = self
            .call("setup.finish", || {
                req.customize()
                    .request_strategy(RequestStrategy::Once)
                    .send(&self.client)
            })
            .await?;
        let customer = si.customer.as_ref().map(|c| c.id().to_string());
        if customer.as_deref() != Some(setup.platform_customer_ref.as_str()) {
            return Err(RailError::Invalid(
                "the setup belongs to another customer".into(),
            ));
        }
        match &si.status {
            SetupIntentStatus::Succeeded => {}
            SetupIntentStatus::RequiresAction => {
                let url = si
                    .next_action
                    .as_ref()
                    .and_then(|a| a.verify_with_microdeposits.as_ref())
                    .map(|m| m.hosted_verification_url.clone());
                return Err(RailError::NeedsPayer {
                    code: "verification_required".into(),
                    url,
                    rail_ref: None,
                });
            }
            SetupIntentStatus::Processing => {
                return Err(RailError::Transient(
                    "the payment method is still being verified".into(),
                ));
            }
            other => {
                return Err(RailError::NeedsPayer {
                    code: format!("setup_{}", other.as_str()),
                    url: None,
                    rail_ref: None,
                });
            }
        }
        let pm = si
            .payment_method
            .as_ref()
            .and_then(|p| p.as_object())
            .ok_or_else(|| {
                RailError::Invalid("the succeeded setup carries no payment method".into())
            })?;
        saved_method(pm)
    }

    async fn ensure_customer_on_account(
        &self,
        account_ref: &str,
        platform_customer_ref: &str,
        idempotency_key: &str,
    ) -> Result<String, RailError> {
        let account = account_id(account_ref)?;
        // Copy what makes the payee's receipts and dashboard readable: the email and the name.
        let read = RetrieveCustomer::new(platform_customer_ref);
        let platform = self
            .call("customer.read", || {
                read.customize()
                    .request_strategy(RequestStrategy::Once)
                    .send(&self.client)
            })
            .await?;
        let (email, name) = match &platform {
            RetrieveCustomerReturned::Customer(c) => (c.email.clone(), c.name.clone()),
            RetrieveCustomerReturned::DeletedCustomer(_) => {
                return Err(RailError::Invalid(format!(
                    "platform customer `{platform_customer_ref}` was deleted"
                )));
            }
        };
        let mut req = CreateCustomer::new().metadata(metadata(&[(
            "ever_pay_platform_customer",
            platform_customer_ref,
        )]));
        if let Some(e) = email {
            req = req.email(e);
        }
        if let Some(n) = name {
            req = req.name(n);
        }
        let strategy = idempotency(idempotency_key)?;
        let c = self
            .call("customer.on_account", || {
                req.customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        Ok(c.id.to_string())
    }

    async fn clone_method(
        &self,
        account_ref: &str,
        platform_customer_ref: &str,
        method_ref: &str,
        account_customer_ref: &str,
        idempotency_key: &str,
    ) -> Result<String, RailError> {
        let account = account_id(account_ref)?;
        let create = CreatePaymentMethod::new()
            .customer(platform_customer_ref)
            .payment_method(method_ref);
        let strategy = suffixed(idempotency_key, "clone")?;
        let cloned = self
            .call("method.clone", || {
                create
                    .customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        let attach = AttachPaymentMethod::new(cloned.id.clone()).customer(account_customer_ref);
        let strategy = suffixed(idempotency_key, "attach")?;
        let attached = self
            .call("method.attach", || {
                attach
                    .customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        Ok(attached.id.to_string())
    }

    async fn authorize(&self, req: AuthorizeRequest) -> Result<Authorization, RailError> {
        let account = account_id(&req.account_ref)?;
        check_amount(
            req.amount.minor,
            req.application_fee_minor,
            &self.pricing.card,
        )?;
        let mut create =
            CreatePaymentIntent::new(req.amount.minor, stripe_currency(req.amount.currency)?)
                .customer(req.customer_ref.clone())
                .payment_method(req.method_ref.clone())
                .payment_method_types(vec!["card".to_owned()])
                .capture_method(PaymentIntentCaptureMethod::Manual)
                .confirm(true)
                .description(req.description.clone())
                .metadata(metadata(&[("ever_pay_key", &req.idempotency_key)]))
                .expand(vec!["latest_charge".to_owned()]);
        if req.application_fee_minor > 0 {
            create = create.application_fee_amount(req.application_fee_minor);
        }
        if req.first_use {
            // The first authorization of a new card is customer-initiated (the payer is opening the
            // flow) and is challenged with 3D Secure; later blocks are
            // merchant-initiated under the terms on file.
            let mut card = CreatePaymentIntentPaymentMethodOptionsCard::new();
            card.request_three_d_secure =
                Some(CreatePaymentIntentPaymentMethodOptionsCardRequestThreeDSecure::Any);
            let mut options = CreatePaymentIntentPaymentMethodOptions::new();
            options.card = Some(card);
            create = create.payment_method_options(options);
            if let Some(url) = self.config.authentication_return_url() {
                create = create.return_url(url);
            }
        } else {
            create = create.off_session(CreatePaymentIntentOffSession::Bool(true));
        }
        let strategy = idempotency(&req.idempotency_key)?;
        let pi = self
            .call("authorize", || {
                create
                    .customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        match &pi.status {
            PaymentIntentStatus::RequiresCapture => Ok(Authorization {
                rail_ref: pi.id.to_string(),
                amount_minor: pi.amount_capturable.max(pi.amount),
                expires_at: expires_at(&pi, self.horizon_ns()),
            }),
            PaymentIntentStatus::RequiresAction => Err(RailError::NeedsPayer {
                code: "authentication_required".into(),
                url: next_action_url(&pi),
                rail_ref: Some(pi.id.to_string()),
            }),
            PaymentIntentStatus::RequiresPaymentMethod => Err(RailError::Declined {
                code: last_decline(&pi),
            }),
            PaymentIntentStatus::Processing => Err(RailError::Transient(
                "the authorization is still processing".into(),
            )),
            other => Err(RailError::Invalid(format!(
                "authorize left payment `{}` in state `{}`",
                pi.id,
                other.as_str()
            ))),
        }
    }

    async fn capture(&self, req: CaptureRequest) -> Result<ChargeOutcome, RailError> {
        let account = account_id(&req.account_ref)?;
        if req.amount_minor <= 0 {
            return Err(RailError::Invalid(
                "nothing to capture; release the authorization instead".into(),
            ));
        }
        if req.application_fee_minor < 0 || req.application_fee_minor >= req.amount_minor {
            return Err(RailError::Invalid(
                "the application fee must be at least zero and less than the capture".into(),
            ));
        }
        let mut capture = CapturePaymentIntent::new(req.rail_ref.as_str())
            .amount_to_capture(req.amount_minor)
            .expand(vec!["latest_charge.balance_transaction".to_owned()]);
        if req.application_fee_minor > 0 {
            capture = capture.application_fee_amount(req.application_fee_minor);
        }
        let strategy = idempotency(&req.idempotency_key)?;
        let pi = self
            .call("capture", || {
                capture
                    .customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        if !matches!(pi.status, PaymentIntentStatus::Succeeded) {
            return Err(RailError::Invalid(format!(
                "capture left payment `{}` in state `{}`",
                pi.id,
                pi.status.as_str()
            )));
        }
        Ok(ChargeOutcome {
            rail_ref: pi.id.to_string(),
            amount_minor: pi.amount_received,
            application_fee_minor: pi.application_fee_amount.unwrap_or(0),
            rail_cost_minor: rail_cost(&pi),
            settled: true,
        })
    }

    async fn release(&self, account_ref: &str, rail_ref: &str) -> Result<(), RailError> {
        let account = account_id(account_ref)?;
        let cancel = CancelPaymentIntent::new(rail_ref);
        let strategy = idempotency(&format!("release:{rail_ref}"))?;
        let cancelled = self
            .call("release", || {
                cancel
                    .customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await;
        match cancelled {
            Ok(_) => Ok(()),
            Err(error) => {
                // Releasing is idempotent: an intent already cancelled (a retried job, a race with
                // expiry) means the money is back. Confirmed against Stripe, never assumed.
                let current = self
                    .retrieve_intent(&account, rail_ref, "release.check")
                    .await;
                match current {
                    Ok(pi) if matches!(pi.status, PaymentIntentStatus::Canceled) => Ok(()),
                    _ => Err(error),
                }
            }
        }
    }

    async fn charge(&self, req: ChargeRequest) -> Result<ChargeOutcome, RailError> {
        let account = account_id(&req.account_ref)?;
        check_amount(
            req.amount.minor,
            req.application_fee_minor,
            &self.pricing.us_bank_account,
        )?;
        // The cloned method's own type decides (a bank debit per window; a card in `charge` mode
        // where the payer's trust allows, doc 06 §5.0). Offering both would be refused by an
        // account that has not activated bank debits, even for a card.
        let read = RetrievePaymentMethod::new(req.method_ref.as_str());
        let pm = self
            .call("charge.method", || {
                read.customize()
                    .account_id(account.clone())
                    .request_strategy(RequestStrategy::Once)
                    .send(&self.client)
            })
            .await?;
        let kind = saved_method(&pm)?.kind;
        let mut create =
            CreatePaymentIntent::new(req.amount.minor, stripe_currency(req.amount.currency)?)
                .customer(req.customer_ref.clone())
                .payment_method(req.method_ref.clone())
                .payment_method_types(vec![kind.as_str().to_owned()])
                .confirm(true)
                .off_session(CreatePaymentIntentOffSession::Bool(true))
                .description(req.description.clone())
                .metadata(metadata(&[("ever_pay_key", &req.idempotency_key)]))
                .expand(vec!["latest_charge.balance_transaction".to_owned()]);
        if req.application_fee_minor > 0 {
            create = create.application_fee_amount(req.application_fee_minor);
        }
        let strategy = idempotency(&req.idempotency_key)?;
        let pi = self
            .call("charge", || {
                create
                    .customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        let settled = match &pi.status {
            PaymentIntentStatus::Succeeded => true,
            // A bank debit settles in days and reports by `charge.succeeded` / `charge.failed`.
            PaymentIntentStatus::Processing => false,
            PaymentIntentStatus::RequiresAction => {
                return Err(RailError::NeedsPayer {
                    code: "action_required".into(),
                    url: next_action_url(&pi),
                    rail_ref: Some(pi.id.to_string()),
                });
            }
            PaymentIntentStatus::RequiresPaymentMethod => {
                return Err(RailError::Declined {
                    code: last_decline(&pi),
                });
            }
            other => {
                return Err(RailError::Invalid(format!(
                    "charge left payment `{}` in state `{}`",
                    pi.id,
                    other.as_str()
                )));
            }
        };
        Ok(ChargeOutcome {
            rail_ref: pi.id.to_string(),
            amount_minor: pi.amount,
            application_fee_minor: pi.application_fee_amount.unwrap_or(0),
            rail_cost_minor: rail_cost(&pi),
            settled,
        })
    }

    async fn refund(&self, req: RefundRequest) -> Result<RefundOutcome, RailError> {
        let account = account_id(&req.account_ref)?;
        if req.amount_minor <= 0 {
            return Err(RailError::Invalid("a refund is a positive amount".into()));
        }
        let mut create = CreateRefund::new()
            .amount(req.amount_minor)
            .refund_application_fee(req.refund_application_fee);
        create = if req.rail_ref.starts_with("ch_") || req.rail_ref.starts_with("py_") {
            create.charge(req.rail_ref.clone())
        } else {
            create.payment_intent(req.rail_ref.clone())
        };
        let strategy = idempotency(&req.idempotency_key)?;
        let refund = self
            .call("refund", || {
                create
                    .customize()
                    .account_id(account.clone())
                    .request_strategy(strategy.clone())
                    .send(&self.client)
            })
            .await?;
        if matches!(refund.status.as_deref(), Some("failed" | "canceled")) {
            return Err(RailError::Declined {
                code: refund
                    .failure_reason
                    .clone()
                    .unwrap_or_else(|| "refund_failed".to_owned()),
            });
        }
        Ok(RefundOutcome {
            rail_ref: refund.id.to_string(),
            amount_minor: refund.amount,
        })
    }

    async fn balance(
        &self,
        account_ref: &str,
        currency: Currency,
    ) -> Result<ProviderBalance, RailError> {
        let account = account_id(account_ref)?;
        let wanted = stripe_currency(currency)?;
        let req = RetrieveForMyAccountBalance::new();
        let b = self
            .call("balance", || {
                req.customize()
                    .account_id(account.clone())
                    .request_strategy(RequestStrategy::Once)
                    .send(&self.client)
            })
            .await?;
        let sum = |amounts: &[stripe_core::BalanceAmount]| -> i64 {
            amounts
                .iter()
                .filter(|a| a.currency == wanted)
                .map(|a| a.amount)
                .fold(0_i64, i64::saturating_add)
        };
        Ok(ProviderBalance {
            available: Money::from_minor(sum(&b.available), currency),
            pending: Money::from_minor(sum(&b.pending), currency),
        })
    }

    fn verify_notification(
        &self,
        endpoint: Endpoint,
        headers: &[(String, String)],
        body: &[u8],
        now: Instant,
    ) -> Result<Notification, RailError> {
        let (secret, variable) = match endpoint {
            Endpoint::Platform => (
                &self.config.webhook_secret,
                crate::config::env::WEBHOOK_SECRET,
            ),
            Endpoint::Connect => (
                &self.config.connect_webhook_secret,
                crate::config::env::CONNECT_WEBHOOK_SECRET,
            ),
        };
        let secret = secret
            .as_ref()
            .ok_or_else(|| RailError::NotConfigured(format!("{variable} is not set")))?;
        webhook::verify_signature(
            secret.expose(),
            webhook::header(headers, "stripe-signature"),
            body,
            now,
        )?;
        webhook::map_event(body)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    use super::*;

    #[test]
    fn amounts_are_checked_before_any_call() -> Result<(), String> {
        let p = pricing(KeyMode::Test)?;
        assert!(check_amount(12_000, 60, &p.card).is_ok());
        assert!(
            check_amount(49, 0, &p.card).is_err(),
            "below Stripe's $0.50 minimum"
        );
        assert!(
            check_amount(12_000, 12_000, &p.card).is_err(),
            "the fee must be less than the amount"
        );
        assert!(check_amount(12_000, -1, &p.card).is_err());
        assert!(stripe_currency(Currency::Eur).is_err(), "USD only");
        assert!(account_id("cus_1").is_err());
        Ok(())
    }

    /// A one-request-per-connection HTTP server answering from a script and recording requests.
    async fn mock(
        script: Vec<(u16, &'static str)>,
    ) -> Result<(String, Arc<Mutex<Vec<String>>>), std::io::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}/", listener.local_addr()?);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let mut script: VecDeque<(u16, &'static str)> = script.into();
        tokio::spawn(async move {
            while let Some((status, body)) = script.pop_front() {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(n) = sock.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text[..end]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if buf.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                log.lock()
                    .await
                    .push(String::from_utf8_lossy(&buf).to_string());
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        Ok((base, seen))
    }

    /// The transport rule end to end through async-stripe: a 503 is retried, and the retry carries
    /// the caller's `Idempotency-Key` and the payee's `Stripe-Account` again.
    #[tokio::test]
    async fn a_503_is_retried_with_the_same_idempotency_key_on_the_payees_account()
    -> Result<(), Box<dyn std::error::Error>> {
        let platform = r#"{"id":"cus_Platform1","object":"customer","created":1793455200,"livemode":false,"email":"payer@example.com","name":"Acme Ltd"}"#;
        let down = r#"{"error":{"type":"api_error","message":"temporarily down"}}"#;
        let created =
            r#"{"id":"cus_OnAccount1","object":"customer","created":1793455200,"livemode":false}"#;
        let (base, seen) = mock(vec![(200, platform), (503, down), (200, created)]).await?;
        let mut config = StripeConfig::from_lookup(|k| {
            (k == crate::config::env::SECRET_KEY).then(|| "sk_test_unit".to_owned())
        })?;
        config.api_base = Some(base);
        let rail = StripeRail::new(config)?;

        let id = rail
            .ensure_customer_on_account("acct_1Payee", "cus_Platform1", "pp:pair_01")
            .await?;
        assert_eq!(id, "cus_OnAccount1");

        let seen = seen.lock().await;
        assert_eq!(seen.len(), 3, "read, failed create, retried create");
        assert!(
            seen[0].starts_with("GET /v1/customers/cus_Platform1"),
            "{}",
            seen[0]
        );
        assert!(
            !seen[0].to_ascii_lowercase().contains("stripe-account:"),
            "the platform customer is read on the platform"
        );
        for create in &seen[1..] {
            let lower = create.to_ascii_lowercase();
            assert!(create.starts_with("POST /v1/customers "), "{create}");
            assert!(
                lower.contains("idempotency-key: pp:pair_01"),
                "the caller's key on every attempt: {create}"
            );
            assert!(
                lower.contains("stripe-account: acct_1payee"),
                "on the payee's account: {create}"
            );
            let body = create.split("\r\n\r\n").nth(1).unwrap_or_default();
            assert!(
                body.contains("email=payer%40example.com")
                    || body.contains("email=payer@example.com"),
                "the email is copied: {body}"
            );
            assert!(
                body.contains("ever_pay_platform_customer") && body.contains("=cus_Platform1"),
                "linked to the platform customer: {body}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_card_decline_is_not_retried() -> Result<(), Box<dyn std::error::Error>> {
        let declined = r#"{"error":{"type":"card_error","code":"card_declined","decline_code":"insufficient_funds","message":"Your card has insufficient funds."}}"#;
        let (base, seen) = mock(vec![(402, declined)]).await?;
        let mut config = StripeConfig::from_lookup(|k| {
            (k == crate::config::env::SECRET_KEY).then(|| "sk_test_unit".to_owned())
        })?;
        config.api_base = Some(base);
        let rail = StripeRail::new(config)?;
        let outcome = rail
            .authorize(AuthorizeRequest {
                account_ref: "acct_1Payee".into(),
                customer_ref: "cus_OnAccount1".into(),
                method_ref: "pm_clone".into(),
                amount: Money::from_minor(12_000, Currency::Usd),
                application_fee_minor: 60,
                idempotency_key: "blk:flw_1:1:auth".into(),
                description: "block".into(),
                first_use: false,
            })
            .await;
        assert!(
            matches!(&outcome, Err(RailError::Declined { code }) if code == "insufficient_funds"),
            "{outcome:?}"
        );
        let seen = seen.lock().await;
        assert_eq!(seen.len(), 1, "a decline is final");
        let form = &seen[0];
        for field in [
            "capture_method=manual",
            "confirm=true",
            "off_session=true",
            "application_fee_amount=60",
            "amount=12000",
            "currency=usd",
            "payment_method=pm_clone",
        ] {
            assert!(
                form.contains(field),
                "the authorization carries `{field}`: {form}"
            );
        }
        assert!(
            !form.contains("request_three_d_secure"),
            "no 3DS request on a merchant-initiated block"
        );
        Ok(())
    }
}
