// SPDX-License-Identifier: Apache-2.0
//! Dashboard sign-in identities on real Postgres: a Rauthy subject and an Ever ID subject are
//! bound in their own columns; the same verified e-mail is the same user through either provider;
//! another subject of the same provider for that e-mail is refused, and so is a subject already
//! bound to another user. Each test runs on its own throwaway database.

use std::sync::Arc;

use uuid::Uuid;

use ever_pay_action::{App, Config, SignInProvider, accounts};
use ever_pay_core::{EverPayError, SystemProvider};
use ever_pay_plugin_api::Plugin;
use ever_pay_plugin_host::Registry;

async fn app() -> Option<App> {
    let pool = ever_pay_db::test_pool().await?;
    let cfg = Config::from_lookup(|k| match k {
        "EVER_PAY_PUBLIC_URL" => Some("http://localhost:8790".into()),
        "EVER_PAY_DEV_LOGIN" => Some("1".into()),
        _ => None,
    })
    .ok()?;
    let plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(ever_pay_plugin_rail_fake::FakeRailPlugin::new(
            "http://localhost:8790",
        )),
        Box::new(ever_pay_plugin_funding_reserve::ReservePlugin),
        Box::new(ever_pay_plugin_funding_charge::ChargePlugin),
        Box::new(ever_pay_plugin_risk_basic::RiskBasicPlugin),
    ];
    Some(App {
        pool,
        cfg: Arc::new(cfg),
        reg: Arc::new(Registry::build(plugins).ok()?),
        ids: Arc::new(SystemProvider),
        hub: ever_pay_realtime::Hub::new(),
        secrets: ever_pay_auth::SecretBox::new("integration-tests-only-secret-0000000000").ok()?,
        http: reqwest::Client::new(),
    })
}

/// Sign in as the issuer would hand the user over: `(user, test account)`.
async fn sign_in(
    app: &App,
    email: &str,
    identity: Option<(SignInProvider, &str)>,
) -> ever_pay_core::Result<(Uuid, Uuid)> {
    let mut tx = app.pool.begin().await.expect("tx");
    let r = accounts::ensure_user(&mut tx, app, email, Some("Ada"), identity).await;
    if r.is_ok() {
        tx.commit().await.expect("commit");
    }
    r
}

async fn subjects(app: &App, user: Uuid) -> (Option<String>, Option<String>) {
    sqlx::query_as("select oidc_subject, ever_id_subject from ever_pay_user where id = $1")
        .bind(user)
        .fetch_one(&app.pool)
        .await
        .expect("user")
}

fn refused(r: ever_pay_core::Result<(Uuid, Uuid)>, says: &str) {
    match r {
        Err(EverPayError::Unauthenticated(m)) => assert_eq!(m, says),
        other => panic!("expected a refusal ({says}), got {other:?}"),
    }
}

#[tokio::test]
async fn the_same_verified_email_is_one_user_through_either_provider() {
    let Some(app) = app().await else { return };
    let (rauthy_user, rauthy_account) = sign_in(
        &app,
        "ada@example.com",
        Some((SignInProvider::Rauthy, "rauthy-sub-1")),
    )
    .await
    .expect("rauthy sign-in");
    assert_eq!(
        subjects(&app, rauthy_user).await,
        (Some("rauthy-sub-1".into()), None)
    );
    // Ever ID with the same verified e-mail (any case) reaches the same user and account, and
    // binds its own subject next to the Rauthy one
    let (ever_user, ever_account) = sign_in(
        &app,
        "Ada@Example.com",
        Some((SignInProvider::EverId, "301234567890123456")),
    )
    .await
    .expect("ever id sign-in");
    assert_eq!((ever_user, ever_account), (rauthy_user, rauthy_account));
    assert_eq!(
        subjects(&app, rauthy_user).await,
        (
            Some("rauthy-sub-1".into()),
            Some("301234567890123456".into())
        )
    );
    // both keep working, and so does the dev login for that e-mail
    for identity in [
        Some((SignInProvider::Rauthy, "rauthy-sub-1")),
        Some((SignInProvider::EverId, "301234567890123456")),
        None,
    ] {
        let (u, _) = sign_in(&app, "ada@example.com", identity)
            .await
            .expect("again");
        assert_eq!(u, rauthy_user);
    }
}

#[tokio::test]
async fn a_first_ever_id_sign_in_creates_the_user_with_its_subject_only() {
    let Some(app) = app().await else { return };
    let (user, _) = sign_in(
        &app,
        "grace@example.com",
        Some((SignInProvider::EverId, "309999999999999999")),
    )
    .await
    .expect("ever id sign-in");
    assert_eq!(
        subjects(&app, user).await,
        (None, Some("309999999999999999".into()))
    );
    // a later Rauthy sign-in with that e-mail binds the Rauthy subject to the same user
    let (again, _) = sign_in(
        &app,
        "grace@example.com",
        Some((SignInProvider::Rauthy, "rauthy-sub-9")),
    )
    .await
    .expect("rauthy sign-in");
    assert_eq!(again, user);
    assert_eq!(
        subjects(&app, user).await,
        (
            Some("rauthy-sub-9".into()),
            Some("309999999999999999".into())
        )
    );
}

#[tokio::test]
async fn another_subject_of_the_same_provider_for_a_bound_email_is_refused() {
    let Some(app) = app().await else { return };
    sign_in(
        &app,
        "lin@example.com",
        Some((SignInProvider::EverId, "301")),
    )
    .await
    .expect("ever id");
    sign_in(
        &app,
        "lin@example.com",
        Some((SignInProvider::Rauthy, "c-1")),
    )
    .await
    .expect("rauthy id");
    refused(
        sign_in(
            &app,
            "lin@example.com",
            Some((SignInProvider::EverId, "302")),
        )
        .await,
        "this e-mail belongs to another Ever ID",
    );
    refused(
        sign_in(
            &app,
            "lin@example.com",
            Some((SignInProvider::Rauthy, "c-2")),
        )
        .await,
        "this e-mail belongs to another Rauthy",
    );
}

#[tokio::test]
async fn a_subject_bound_to_another_user_is_refused() {
    let Some(app) = app().await else { return };
    sign_in(
        &app,
        "old@example.com",
        Some((SignInProvider::EverId, "305")),
    )
    .await
    .expect("ever id");
    // the issuer's account now reports another e-mail: it does not become a second user
    refused(
        sign_in(
            &app,
            "new@example.com",
            Some((SignInProvider::EverId, "305")),
        )
        .await,
        "this Ever ID is already linked to another Ever Pay user",
    );
    // the same string as a Rauthy subject is another identity, not a clash
    let (u, _) = sign_in(
        &app,
        "new@example.com",
        Some((SignInProvider::Rauthy, "305")),
    )
    .await
    .expect("rauthy id");
    assert_eq!(subjects(&app, u).await, (Some("305".into()), None));
    refused(
        sign_in(
            &app,
            "third@example.com",
            Some((SignInProvider::Rauthy, "305")),
        )
        .await,
        "this Rauthy is already linked to another Ever Pay user",
    );
}
