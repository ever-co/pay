// SPDX-License-Identifier: Apache-2.0
//! The rail against **real Stripe, in TEST mode** — the only proof that Stripe accepts the requests
//! the unit tests shape.
//!
//! `#[ignore]` by default; run with `cargo test -p ever-pay-plugin-rail-stripe -- --ignored` and:
//!
//! - `EVER_PAY_STRIPE_TEST_SECRET_KEY` — a `sk_test_` / `rk_test_` key (a live key is refused);
//! - `EVER_PAY_STRIPE_TEST_ACCOUNT` (optional) — a TEST connected account that can take charges.
//!
//! Without the account variable the suite reuses (or creates once) a TEST connected account marked
//! `metadata[ever_pay_test]=rail-stripe`, filled with Stripe's documented test values so charges
//! are enabled at once (a Standard account created by API has charges disabled until its owner
//! onboards; the direct-charge mechanics — `Stripe-Account`, application fee, clone — are the
//! same on a platform-controlled one).
//!
//! **When the TEST platform has not signed up for Connect**, no connected account can exist; the
//! suite then says so and runs the same calls against the platform's **own** account id in the
//! `Stripe-Account` header (Stripe accepts it): save, customer, authorize, capture, refund,
//! release, replay, balance — without the clone and without an application fee, which only exist
//! between a platform and a connected account. Keys are never printed.
//!
//! The flow is the `stripe_direct` card block of doc 06 §3.1: save `pm_card_visa` on the platform
//! customer, clone it to the payee's account, authorize $120.00, capture $29.06 with a $0.15
//! application fee, refund it reversing the fee; then authorize-and-release and an idempotent
//! replay, and a declined card.

#![allow(
    clippy::print_stderr,
    reason = "the skip and fallback notices must reach whoever runs the ignored suite"
)]

use std::time::Duration;

use ever_pay_core::{Currency, Money};
use ever_pay_plugin_rail_stripe::{KeyMode, StripeConfig, StripeRail, config::env};
use ever_pay_rail_api::{
    AuthorizeRequest, CaptureRequest, MerchantPayeeRail, MethodKind, RailError, RefundRequest,
    SavedMethod, SetupStart,
};

const KEY_ENV: &str = "EVER_PAY_STRIPE_TEST_SECRET_KEY";
const ACCOUNT_ENV: &str = "EVER_PAY_STRIPE_TEST_ACCOUNT";
const API: &str = "https://api.stripe.com/v1";

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn key() -> Option<String> {
    let key = std::env::var(KEY_ENV)
        .ok()
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty());
    if key.is_none() {
        eprintln!("SKIPPED: {KEY_ENV} is not set; this test needs a Stripe TEST secret key");
    }
    key
}

fn rail(key: &str) -> Result<StripeRail, Box<dyn std::error::Error>> {
    let config = StripeConfig::from_lookup(|name| match name {
        n if n == env::SECRET_KEY => Some(key.to_owned()),
        n if n == env::PUBLIC_URL => Some("https://pay.example.test".to_owned()),
        _ => None,
    })?;
    assert_eq!(
        config.mode,
        KeyMode::Test,
        "the TEST suite refuses a live key"
    );
    Ok(StripeRail::new(config)?)
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}:{nanos}")
}

async fn stripe(
    key: &str,
    method: reqwest::Method,
    path: &str,
    form: &[(&str, &str)],
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let resp = reqwest::Client::new()
        .request(method.clone(), format!("{API}{path}"))
        .basic_auth(key, None::<&str>)
        .form(form)
        .send()
        .await?;
    let status = resp.status();
    let body: serde_json::Value = resp.json().await?;
    if !status.is_success() {
        let message = body
            .pointer("/error/message")
            .and_then(|m| m.as_str())
            .unwrap_or("?");
        return Err(format!("{method} {path}: {status}: {message}").into());
    }
    Ok(body)
}

/// Where the direct charges land in this run.
#[derive(Debug, Clone)]
enum Payee {
    /// A real TEST connected account: clone + application fee.
    Connected(String),
    /// Connect is not enabled on this TEST platform: the platform's own id in `Stripe-Account`.
    Platform(String),
}

impl Payee {
    fn account(&self) -> &str {
        match self {
            Self::Connected(a) | Self::Platform(a) => a,
        }
    }
    fn fee(&self, minor: i64) -> i64 {
        match self {
            Self::Connected(_) => minor,
            Self::Platform(_) => 0,
        }
    }
}

async fn payee(key: &str, rail: &StripeRail) -> Result<Payee, Box<dyn std::error::Error>> {
    if let Ok(acct) = std::env::var(ACCOUNT_ENV)
        && acct.starts_with("acct_")
    {
        return Ok(Payee::Connected(acct));
    }
    let list = stripe(key, reqwest::Method::GET, "/accounts?limit=100", &[]).await;
    let list = match list {
        Ok(l) => l,
        Err(e) if e.to_string().contains("Connect") => {
            return platform_fallback(key, &e.to_string()).await;
        }
        Err(e) => return Err(e),
    };
    let reusable = list["data"].as_array().into_iter().flatten().find(|a| {
        a.pointer("/metadata/ever_pay_test")
            .and_then(|v| v.as_str())
            == Some("rail-stripe")
            && a["charges_enabled"].as_bool() == Some(true)
    });
    if let Some(a) = reusable.and_then(|a| a["id"].as_str()) {
        return Ok(Payee::Connected(a.to_owned()));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs()
        .to_string();
    let created = stripe(
        key,
        reqwest::Method::POST,
        "/accounts",
        &[
            ("country", "US"),
            ("email", "rail-stripe-test@example.com"),
            ("business_type", "individual"),
            ("controller[stripe_dashboard][type]", "none"),
            ("controller[fees][payer]", "application"),
            ("controller[losses][payments]", "application"),
            ("controller[requirement_collection]", "application"),
            ("capabilities[card_payments][requested]", "true"),
            ("capabilities[transfers][requested]", "true"),
            ("business_profile[mcc]", "5734"),
            ("business_profile[url]", "https://accessible.stripe.com"),
            ("individual[first_name]", "Jenny"),
            ("individual[last_name]", "Rosen"),
            ("individual[email]", "rail-stripe-test@example.com"),
            ("individual[phone]", "0000000000"),
            ("individual[dob][day]", "1"),
            ("individual[dob][month]", "1"),
            ("individual[dob][year]", "1901"),
            ("individual[ssn_last_4]", "0000"),
            ("individual[id_number]", "000000000"),
            ("individual[address][line1]", "address_full_match"),
            ("individual[address][city]", "San Francisco"),
            ("individual[address][state]", "CA"),
            ("individual[address][postal_code]", "94111"),
            ("external_account", "btok_us_verified"),
            ("tos_acceptance[date]", now.as_str()),
            ("tos_acceptance[ip]", "8.8.8.8"),
            ("metadata[ever_pay_test]", "rail-stripe"),
        ],
    )
    .await;
    let created = match created {
        Ok(c) => c,
        Err(e) if e.to_string().contains("signed up for Connect") => {
            return platform_fallback(key, &e.to_string()).await;
        }
        Err(e) => return Err(e),
    };
    let acct = created["id"].as_str().ok_or("no account id")?.to_owned();
    for _ in 0..20 {
        if rail.account(&acct).await?.charges_enabled {
            return Ok(Payee::Connected(acct));
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err(format!("test account {acct} did not enable charges").into())
}

async fn platform_fallback(key: &str, why: &str) -> Result<Payee, Box<dyn std::error::Error>> {
    let me = stripe(key, reqwest::Method::GET, "/account", &[]).await?;
    let own = me["id"]
        .as_str()
        .ok_or("no platform account id")?
        .to_owned();
    eprintln!(
        "NOTE: no TEST connected account is possible ({why}). Running the direct-charge calls against the \
         platform's own account in the Stripe-Account header — without the clone and the application fee. \
         Set {ACCOUNT_ENV} or sign the TEST platform up for Connect for the full run."
    );
    Ok(Payee::Platform(own))
}

/// Save a TEST card on the platform customer the way the hosted page would (Stripe.js confirms the
/// SetupIntent; here the server confirms it with the TEST payment method).
async fn save(
    rail: &StripeRail,
    key: &str,
    run: &str,
    test_pm: &str,
) -> Result<(SetupStart, SavedMethod), Box<dyn std::error::Error>> {
    let setup = rail
        .setup_start(
            None,
            MethodKind::Card,
            Some("payer@example.com"),
            "I authorise charges for the time worked.",
            &format!("{run}:setup"),
        )
        .await?;
    stripe(
        key,
        reqwest::Method::POST,
        &format!("/setup_intents/{}/confirm", setup.setup_ref),
        &[("payment_method", test_pm)],
    )
    .await?;
    let saved = rail
        .setup_finish(
            &setup,
            &serde_json::json!({ "setup_intent": setup.setup_ref }),
        )
        .await?;
    Ok((setup, saved))
}

/// The payer on the payee's account, and the method to charge there: a fresh clone on a connected
/// account; the saved method itself on the platform fallback (a method cannot be cloned onto the
/// account that already holds it).
async fn prepare(
    rail: &StripeRail,
    payee: &Payee,
    setup: &SetupStart,
    saved: &SavedMethod,
    run: &str,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    let acct = payee.account();
    let customer = rail
        .ensure_customer_on_account(acct, &setup.platform_customer_ref, &format!("{run}:pp"))
        .await?;
    let replay = rail
        .ensure_customer_on_account(acct, &setup.platform_customer_ref, &format!("{run}:pp"))
        .await?;
    assert_eq!(customer, replay, "the same key creates the customer once");
    match payee {
        Payee::Connected(_) => {
            let clone = rail
                .clone_method(
                    acct,
                    &setup.platform_customer_ref,
                    &saved.method_ref,
                    &customer,
                    &format!("{run}:b"),
                )
                .await?;
            assert_ne!(
                clone, saved.method_ref,
                "a clone is a new method on the payee's account"
            );
            Ok((customer, clone))
        }
        Payee::Platform(_) => Ok((
            setup.platform_customer_ref.clone(),
            saved.method_ref.clone(),
        )),
    }
}

#[tokio::test]
#[ignore = "needs EVER_PAY_STRIPE_TEST_SECRET_KEY (Stripe TEST mode)"]
async fn a_card_block_on_the_payees_account() -> TestResult {
    let Some(key) = key() else { return Ok(()) };
    let rail = rail(&key)?;
    let payee = payee(&key, &rail).await?;
    let acct = payee.account().to_owned();

    if let Payee::Connected(_) = &payee {
        let standing = rail.account(&acct).await?;
        assert!(standing.charges_enabled, "{standing:?}");
        assert!(!standing.controlled_elsewhere);
    }

    // 1. Save a card once on Ever's platform customer.
    let run = unique("it");
    let (setup, saved) = save(&rail, &key, &run, "pm_card_visa").await?;
    assert!(
        setup.platform_customer_ref.starts_with("cus_") && setup.setup_ref.starts_with("seti_")
    );
    assert!(setup.client_secret.is_some());
    assert_eq!(saved.kind, MethodKind::Card);
    assert_eq!(saved.last4.as_deref(), Some("4242"));
    assert_eq!(saved.brand.as_deref(), Some("visa"));
    assert!(saved.exp_year.is_some() && saved.funding.is_some());

    // 2. The payer on the payee's account; the method cloned there.
    let (customer, method) = prepare(&rail, &payee, &setup, &saved, &run).await?;

    // 3. Authorize the $120.00 block (merchant-initiated: the card is not new here).
    let auth = rail
        .authorize(AuthorizeRequest {
            account_ref: acct.clone(),
            customer_ref: customer.clone(),
            method_ref: method.clone(),
            amount: Money::from_minor(12_000, Currency::Usd),
            application_fee_minor: payee.fee(60),
            idempotency_key: format!("{run}:b:auth"),
            description: "rail-stripe TEST block".into(),
            first_use: false,
        })
        .await?;
    assert!(auth.rail_ref.starts_with("pi_"));
    assert_eq!(auth.amount_minor, 12_000);
    let now_ns = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos(),
    )?;
    assert!(
        auth.expires_at.ns() > now_ns,
        "the authorization lives into the future: {}",
        auth.expires_at
    );

    // 4. Capture $29.06 with a $0.15 application fee; the capture releases the remainder.
    let captured = rail
        .capture(CaptureRequest {
            account_ref: acct.clone(),
            rail_ref: auth.rail_ref.clone(),
            amount_minor: 2_906,
            application_fee_minor: payee.fee(15),
            idempotency_key: format!("{run}:b"),
        })
        .await?;
    assert_eq!(captured.rail_ref, auth.rail_ref);
    assert_eq!(captured.amount_minor, 2_906);
    assert_eq!(captured.application_fee_minor, payee.fee(15));
    assert!(captured.settled);
    eprintln!(
        "capture: Stripe reported a processing fee of {:?} minor units (the fixture's US estimate is {})",
        captured.rail_cost_minor,
        rail.economics(MethodKind::Card).fee_on(2_906)
    );

    // 5. Refund it, reversing Ever's fee.
    let refund = rail
        .refund(RefundRequest {
            account_ref: acct.clone(),
            rail_ref: auth.rail_ref.clone(),
            amount_minor: 2_906,
            refund_application_fee: matches!(payee, Payee::Connected(_)),
            idempotency_key: format!("{run}:b:refund"),
        })
        .await?;
    assert!(refund.rail_ref.starts_with("re_"));
    assert_eq!(refund.amount_minor, 2_906);

    // 6. The mirror read.
    let balance = rail.balance(&acct, Currency::Usd).await?;
    assert_eq!(balance.available.currency, Currency::Usd);
    eprintln!(
        "ran against {}",
        if matches!(payee, Payee::Connected(_)) {
            "a TEST connected account"
        } else {
            "the platform's own account"
        }
    );
    Ok(())
}

#[tokio::test]
#[ignore = "needs EVER_PAY_STRIPE_TEST_SECRET_KEY (Stripe TEST mode)"]
async fn authorize_then_release_and_replay() -> TestResult {
    let Some(key) = key() else { return Ok(()) };
    let rail = rail(&key)?;
    let payee = payee(&key, &rail).await?;
    let run = unique("rel");
    let (setup, saved) = save(&rail, &key, &run, "pm_card_visa").await?;
    let (customer, method) = prepare(&rail, &payee, &setup, &saved, &run).await?;
    let request = AuthorizeRequest {
        account_ref: payee.account().to_owned(),
        customer_ref: customer,
        method_ref: method,
        amount: Money::from_minor(12_000, Currency::Usd),
        application_fee_minor: payee.fee(60),
        idempotency_key: format!("{run}:b:auth"),
        description: "rail-stripe TEST release".into(),
        first_use: false,
    };
    let first = rail.authorize(request.clone()).await?;
    let again = rail.authorize(request).await?;
    assert_eq!(
        first.rail_ref, again.rail_ref,
        "the same idempotency key is the same authorization, never a second"
    );
    rail.release(payee.account(), &first.rail_ref).await?;
    rail.release(payee.account(), &first.rail_ref).await?; // already released: still a success
    Ok(())
}

#[tokio::test]
#[ignore = "needs EVER_PAY_STRIPE_TEST_SECRET_KEY (Stripe TEST mode)"]
async fn a_declined_card_is_a_decline() -> TestResult {
    let Some(key) = key() else { return Ok(()) };
    let rail = rail(&key)?;
    let payee = payee(&key, &rail).await?;
    let run = unique("dec");
    // Saving succeeds; every charge of it is declined.
    let (setup, saved) = save(&rail, &key, &run, "pm_card_chargeCustomerFail").await?;
    let (customer, method) = prepare(&rail, &payee, &setup, &saved, &run).await?;
    let outcome = rail
        .authorize(AuthorizeRequest {
            account_ref: payee.account().to_owned(),
            customer_ref: customer,
            method_ref: method,
            amount: Money::from_minor(12_000, Currency::Usd),
            application_fee_minor: payee.fee(60),
            idempotency_key: format!("{run}:b:auth"),
            description: "rail-stripe TEST decline".into(),
            first_use: false,
        })
        .await;
    let Err(RailError::Declined { code }) = &outcome else {
        return Err(format!("expected a decline, got {outcome:?}").into());
    };
    eprintln!("declined with the neutral code `{code}`");
    assert!(!code.is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "needs EVER_PAY_STRIPE_TEST_SECRET_KEY (Stripe TEST mode)"]
async fn the_first_block_of_a_new_card_asks_for_3ds_or_authorizes() -> TestResult {
    let Some(key) = key() else { return Ok(()) };
    let rail = rail(&key)?;
    let payee = payee(&key, &rail).await?;
    let run = unique("3ds");
    let (setup, saved) = save(&rail, &key, &run, "pm_card_visa").await?;
    let (customer, method) = prepare(&rail, &payee, &setup, &saved, &run).await?;
    let outcome = rail
        .authorize(AuthorizeRequest {
            account_ref: payee.account().to_owned(),
            customer_ref: customer,
            method_ref: method,
            amount: Money::from_minor(12_000, Currency::Usd),
            application_fee_minor: payee.fee(60),
            idempotency_key: format!("{run}:b:auth"),
            description: "rail-stripe TEST first block".into(),
            first_use: true,
        })
        .await;
    match outcome {
        // 3D Secure requested: the payer is sent to Stripe's hosted challenge.
        Err(RailError::NeedsPayer { code, url, .. }) => {
            assert_eq!(code, "authentication_required");
            assert!(
                url.as_deref().is_some_and(|u| u.starts_with("https://")),
                "a hosted challenge url: {url:?}"
            );
            eprintln!(
                "first use: 3D Secure requested, the payer is sent to Stripe's hosted challenge"
            );
        }
        // The card's issuer skipped the challenge (frictionless): an ordinary authorization.
        Ok(auth) => {
            eprintln!("first use: authorized without a challenge (frictionless)");
            rail.release(payee.account(), &auth.rail_ref).await?;
        }
        Err(other) => return Err(format!("unexpected: {other:?}").into()),
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs EVER_PAY_STRIPE_TEST_SECRET_KEY (Stripe TEST mode)"]
async fn a_charge_window_on_a_card() -> TestResult {
    let Some(key) = key() else { return Ok(()) };
    let rail = rail(&key)?;
    let payee = payee(&key, &rail).await?;
    let run = unique("win");
    // `charge` mode on a card (doc 06 §5.0: where the payer's trust allows). A bank debit needs a
    // US platform with ACH Direct Debit activated, which this suite does not assume.
    let (setup, saved) = save(&rail, &key, &run, "pm_card_visa").await?;
    let (customer, method) = prepare(&rail, &payee, &setup, &saved, &run).await?;
    let outcome = rail
        .charge(ever_pay_rail_api::ChargeRequest {
            account_ref: payee.account().to_owned(),
            customer_ref: customer,
            method_ref: method,
            amount: Money::from_minor(9_600, Currency::Usd),
            application_fee_minor: payee.fee(48),
            idempotency_key: format!("{run}:w:1"),
            description: "rail-stripe TEST window".into(),
        })
        .await?;
    assert!(outcome.rail_ref.starts_with("pi_"));
    assert_eq!(outcome.amount_minor, 9_600);
    assert_eq!(outcome.application_fee_minor, payee.fee(48));
    assert!(outcome.settled, "a card charge settles at once");
    Ok(())
}
