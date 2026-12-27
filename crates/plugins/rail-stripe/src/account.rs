// SPDX-License-Identifier: Apache-2.0
//! A connected account's standing, in neutral terms — one rule set for a read (`account`,
//! `connect_finish`) and for an `account.updated` notification, so the two never disagree.

use std::str::FromStr;

use ever_pay_core::Currency;
use ever_pay_rail_api::ConnectedAccount;

/// What the mapping reads from Stripe's Account object, as plain values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AccountFacts {
    pub(crate) id: String,
    pub(crate) charges_enabled: bool,
    pub(crate) currently_due: Vec<String>,
    pub(crate) country: Option<String>,
    /// Lower-case ISO code as Stripe sends it (`usd`).
    pub(crate) default_currency: Option<String>,
    /// `controller.type`: `account` (the account controls itself — a Standard account connected by
    /// OAuth) or `application` (a platform controls it).
    pub(crate) controller_type: Option<String>,
    /// `controller.is_controller`: whether **this** platform is that controlling application.
    pub(crate) is_controller: Option<bool>,
    /// `controller.stripe_dashboard.type`: `full`, `express` or `none`.
    pub(crate) dashboard_type: Option<String>,
}

/// Stripe's Express dashboard sign-in page — what an Express-dashboard payee is sent to. A login
/// link would be single-use and short-lived, so none is minted on a read.
pub(crate) const EXPRESS_LOGIN_URL: &str = "https://connect.stripe.com/express_login";

/// The neutral account.
pub(crate) fn connected_account(f: AccountFacts) -> ConnectedAccount {
    // Another platform controls the account when a controlling *application* exists and it is not
    // us. A Standard account connected by OAuth controls itself (`type: account`).
    let controlled_elsewhere =
        f.controller_type.as_deref() == Some("application") && f.is_controller == Some(false);
    let dashboard_url = match f.dashboard_type.as_deref() {
        Some("none") => None,
        Some("express") => Some(EXPRESS_LOGIN_URL.to_owned()),
        // `full`, or absent on older objects: the payee's own Stripe Dashboard.
        _ => Some(format!("https://dashboard.stripe.com/{}", f.id)),
    };
    // On a Standard account Stripe collects the requirements in the payee's own dashboard.
    let requirements_url = if f.currently_due.is_empty() {
        None
    } else {
        dashboard_url.clone()
    };
    ConnectedAccount {
        account_ref: f.id,
        dashboard_url,
        charges_enabled: f.charges_enabled,
        requirements_due: f.currently_due,
        requirements_url,
        country: f.country,
        default_currency: f.default_currency.and_then(|c| Currency::from_str(&c).ok()),
        controlled_elsewhere,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard() -> AccountFacts {
        AccountFacts {
            id: "acct_1".into(),
            charges_enabled: true,
            country: Some("US".into()),
            default_currency: Some("usd".into()),
            controller_type: Some("account".into()),
            dashboard_type: Some("full".into()),
            ..AccountFacts::default()
        }
    }

    #[test]
    fn a_standard_account_can_receive() {
        let a = connected_account(standard());
        assert!(a.charges_enabled && !a.controlled_elsewhere);
        assert_eq!(
            a.dashboard_url.as_deref(),
            Some("https://dashboard.stripe.com/acct_1")
        );
        assert_eq!(a.requirements_url, None);
        assert_eq!(a.default_currency, Some(Currency::Usd));
    }

    #[test]
    fn another_platform_controlling_it_is_flagged() {
        let elsewhere = AccountFacts {
            controller_type: Some("application".into()),
            is_controller: Some(false),
            ..standard()
        };
        assert!(connected_account(elsewhere).controlled_elsewhere);
        let ours = AccountFacts {
            controller_type: Some("application".into()),
            is_controller: Some(true),
            ..standard()
        };
        assert!(
            !connected_account(ours).controlled_elsewhere,
            "an account we control is not elsewhere"
        );
    }

    #[test]
    fn requirements_point_at_the_dashboard_and_express_at_its_login() {
        let due = AccountFacts {
            charges_enabled: false,
            currently_due: vec!["external_account".into()],
            ..standard()
        };
        let a = connected_account(due);
        assert_eq!(a.requirements_url, a.dashboard_url);
        let express = AccountFacts {
            dashboard_type: Some("express".into()),
            ..standard()
        };
        assert_eq!(
            connected_account(express).dashboard_url.as_deref(),
            Some(EXPRESS_LOGIN_URL)
        );
        let none = AccountFacts {
            dashboard_type: Some("none".into()),
            ..standard()
        };
        assert_eq!(connected_account(none).dashboard_url, None);
        let unknown = AccountFacts {
            default_currency: Some("xof".into()),
            ..standard()
        };
        assert_eq!(
            connected_account(unknown).default_currency,
            None,
            "an unrepresentable currency is None"
        );
    }
}
