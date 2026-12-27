// SPDX-License-Identifier: Apache-2.0
//! `rail-fake` — the sandbox rail: the same `MerchantPayeeRail` contract as Stripe with scripted,
//! deterministic outcomes (constitution IV: two implementations from day one). Its economics copy
//! Stripe's published prices so quotes on the sandbox read like real ones.
//!
//! Scripted test instruments (the card number or bank account typed on the fake hosted page):
//!
//! | Number | Behaviour |
//! |---|---|
//! | `4242424242424242` | succeeds |
//! | `4000000000000002` | every authorization is declined (`card_declined`) |
//! | `4000000000009995` | declined (`insufficient_funds`) |
//! | `4000002760003184` | needs the payer to authenticate (3DS) |
//! | `4000000000000341` | authorizes, but every capture fails |
//! | `5555555555554444` | succeeds (Mastercard) |
//! | `4000000000000077` | prepaid card (refused by the risk gate) |
//! | bank `000123456789` | debits succeed |
//! | bank `000111111113` | every debit fails (`insufficient_funds`) |

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use ever_pay_core::{Currency, Instant, Money};
use ever_pay_plugin_api::{Manifest, Plugin, Registrar};
use ever_pay_rail_api::{
    Authorization, AuthorizeRequest, CaptureRequest, ChargeOutcome, ChargeRequest, ConnectStart,
    ConnectedAccount, Endpoint, MerchantPayeeRail, MethodKind, Notification, ProviderBalance,
    RailEconomics, RailError, RefundOutcome, RefundRequest, SavedMethod, SetupStart,
};

/// The sandbox rail.
#[derive(Debug, Clone)]
pub struct FakeRail {
    public_url: String,
    accept_inbound: bool,
    refund_faults: Arc<AtomicU32>,
    refund_refusals: Arc<AtomicU32>,
}

fn short(s: &str) -> String {
    let h = Sha256::digest(s.as_bytes());
    hex::encode(&h[..8])
}

/// Scenario encoded in a method or charge reference.
fn scenario(r: &str) -> &str {
    for s in [
        "decline",
        "nofunds",
        "needs3ds",
        "failcapture",
        "prepaid",
        "bankfail",
    ] {
        if r.contains(&format!("_{s}_")) {
            return s;
        }
    }
    "ok"
}

impl FakeRail {
    /// A fake rail whose hosted connect page lives under `public_url`.
    #[must_use]
    pub fn new(public_url: impl Into<String>) -> Self {
        Self {
            public_url: public_url.into(),
            accept_inbound: false,
            refund_faults: Arc::new(AtomicU32::new(0)),
            refund_refusals: Arc::new(AtomicU32::new(0)),
        }
    }

    /// The count of refunds still to refuse outright (zero unless a test sets it): nothing moves.
    #[must_use]
    pub fn refund_refusals(&self) -> Arc<AtomicU32> {
        self.refund_refusals.clone()
    }

    /// The count of refunds still to answer with a transient failure (zero unless a test sets it):
    /// the retry path of a refund whose outcome the provider did not confirm.
    #[must_use]
    pub fn refund_faults(&self) -> Arc<AtomicU32> {
        self.refund_faults.clone()
    }

    /// Accept unsigned notifications on `/hooks/fake` (local test harnesses only). Off by default:
    /// the sandbox rail's notification is plain JSON, so anyone could forge one.
    #[must_use]
    pub fn accepting_inbound(mut self, on: bool) -> Self {
        self.accept_inbound = on;
        self
    }

    /// Economics: Stripe's published US prices, dated 2026-10-31 (doc 06 §2.1).
    #[must_use]
    pub fn economics_for(method: MethodKind) -> RailEconomics {
        match method {
            MethodKind::Card => RailEconomics {
                method,
                currency: Currency::Usd,
                min_amount_minor: 50,
                fixed_fee_minor: 30,
                proportional_ppm: 29_000,
                fee_cap_minor: None,
                target_fee_share_ppm: 31_500,
                authorization_horizon_ns: Some((4 * 86_400 + 18 * 3_600) * 1_000_000_000),
                reversal_window_ns: 120 * 86_400 * 1_000_000_000,
                request_budget_per_second: 1_000,
                source: "fake rail: Stripe US list prices as published 2026-10-31".into(),
            },
            MethodKind::UsBankAccount => RailEconomics {
                method,
                currency: Currency::Usd,
                min_amount_minor: 50,
                fixed_fee_minor: 0,
                proportional_ppm: 8_000,
                fee_cap_minor: Some(500),
                target_fee_share_ppm: 8_000,
                authorization_horizon_ns: None,
                reversal_window_ns: 60 * 86_400 * 1_000_000_000,
                request_budget_per_second: 1_000,
                source: "fake rail: Stripe US ACH Direct Debit list prices as published 2026-10-31"
                    .into(),
            },
        }
    }
}

#[async_trait]
impl MerchantPayeeRail for FakeRail {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn economics(&self, method: MethodKind) -> RailEconomics {
        Self::economics_for(method)
    }

    fn methods(&self) -> Vec<MethodKind> {
        vec![MethodKind::Card, MethodKind::UsBankAccount]
    }

    async fn connect_start(
        &self,
        state: &str,
        _return_url: &str,
        _email: Option<&str>,
    ) -> Result<ConnectStart, RailError> {
        Ok(ConnectStart {
            url: format!(
                "{}/p/connect/{state}",
                self.public_url.trim_end_matches('/')
            ),
        })
    }

    async fn connect_finish(&self, code: &str) -> Result<ConnectedAccount, RailError> {
        if code.contains("restricted") {
            return Ok(ConnectedAccount {
                account_ref: format!("acct_fake_{}", short(code)),
                dashboard_url: Some(format!("{}/p/fake-dashboard", self.public_url)),
                charges_enabled: false,
                requirements_due: vec!["individual.verification.document".into()],
                requirements_url: Some(format!("{}/p/fake-dashboard", self.public_url)),
                country: Some("US".into()),
                default_currency: Some(Currency::Usd),
                controlled_elsewhere: false,
            });
        }
        Ok(ConnectedAccount {
            account_ref: format!("acct_fake_{}", short(code)),
            dashboard_url: Some(format!("{}/p/fake-dashboard", self.public_url)),
            charges_enabled: true,
            requirements_due: vec![],
            requirements_url: None,
            country: Some("US".into()),
            default_currency: Some(Currency::Usd),
            controlled_elsewhere: code.contains("controlled"),
        })
    }

    async fn account(&self, account_ref: &str) -> Result<ConnectedAccount, RailError> {
        Ok(ConnectedAccount {
            account_ref: account_ref.into(),
            dashboard_url: Some(format!("{}/p/fake-dashboard", self.public_url)),
            charges_enabled: true,
            requirements_due: vec![],
            requirements_url: None,
            country: Some("US".into()),
            default_currency: Some(Currency::Usd),
            controlled_elsewhere: false,
        })
    }

    async fn disconnect(&self, _account_ref: &str) -> Result<(), RailError> {
        Ok(())
    }

    async fn setup_start(
        &self,
        customer_ref: Option<&str>,
        kind: MethodKind,
        _email: Option<&str>,
        _mandate: &str,
        idem: &str,
    ) -> Result<SetupStart, RailError> {
        Ok(SetupStart {
            platform_customer_ref: customer_ref
                .map_or_else(|| format!("cus_fake_{}", short(idem)), str::to_string),
            setup_ref: format!("seti_fake_{}_{}", kind.as_str(), short(idem)),
            client_secret: None,
            publishable_key: None,
        })
    }

    async fn setup_finish(
        &self,
        setup: &SetupStart,
        payload: &serde_json::Value,
    ) -> Result<SavedMethod, RailError> {
        let bank = payload.get("bank_account");
        if setup.setup_ref.contains("us_bank_account") || bank.is_some() {
            let acct = bank
                .and_then(|b| b.get("account_number"))
                .and_then(|v| v.as_str())
                .unwrap_or("000123456789");
            let scen = if acct == "000111111113" {
                "bankfail"
            } else {
                "ok"
            };
            return Ok(SavedMethod {
                method_ref: format!(
                    "pm_fake_{scen}_{}",
                    short(&format!("{}{acct}", setup.setup_ref))
                ),
                kind: MethodKind::UsBankAccount,
                brand: Some("STRIPE TEST BANK".into()),
                last4: Some(
                    acct.chars()
                        .rev()
                        .take(4)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect(),
                ),
                exp_month: None,
                exp_year: None,
                funding: None,
                country: Some("US".into()),
            });
        }
        let card = payload.get("card");
        let number: String = card
            .and_then(|c| c.get("number"))
            .and_then(|v| v.as_str())
            .unwrap_or("4242424242424242")
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        if number.len() < 12 {
            return Err(RailError::Invalid("card number too short".into()));
        }
        let (scen, brand, funding) = match number.as_str() {
            "4000000000000002" => ("decline", "visa", "credit"),
            "4000000000009995" => ("nofunds", "visa", "debit"),
            "4000002760003184" => ("needs3ds", "visa", "credit"),
            "4000000000000341" => ("failcapture", "visa", "credit"),
            "4000000000000077" => ("prepaid", "visa", "prepaid"),
            n if n.starts_with('5') => ("ok", "mastercard", "credit"),
            _ => ("ok", "visa", "credit"),
        };
        let exp_month = card
            .and_then(|c| c.get("exp_month"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(12);
        let exp_year = card
            .and_then(|c| c.get("exp_year"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u16::try_from(v).ok())
            .unwrap_or(2030);
        Ok(SavedMethod {
            method_ref: format!(
                "pm_fake_{scen}_{}",
                short(&format!("{}{number}", setup.setup_ref))
            ),
            kind: MethodKind::Card,
            brand: Some(brand.into()),
            last4: Some(number[number.len() - 4..].to_string()),
            exp_month: Some(exp_month),
            exp_year: Some(exp_year),
            funding: Some(funding.into()),
            country: Some("US".into()),
        })
    }

    async fn ensure_customer_on_account(
        &self,
        account_ref: &str,
        platform_customer_ref: &str,
        _idem: &str,
    ) -> Result<String, RailError> {
        Ok(format!(
            "cus_fake_{}",
            short(&format!("{account_ref}{platform_customer_ref}"))
        ))
    }

    async fn clone_method(
        &self,
        account_ref: &str,
        _cus: &str,
        method_ref: &str,
        _acus: &str,
        idem: &str,
    ) -> Result<String, RailError> {
        Ok(format!(
            "pm_fake_{}_{}",
            scenario(method_ref),
            short(&format!("{account_ref}{method_ref}{idem}"))
        ))
    }

    async fn authorize(&self, req: AuthorizeRequest) -> Result<Authorization, RailError> {
        match scenario(&req.method_ref) {
            "decline" => {
                return Err(RailError::Declined {
                    code: "card_declined".into(),
                });
            }
            "nofunds" => {
                return Err(RailError::Declined {
                    code: "insufficient_funds".into(),
                });
            }
            "needs3ds" => {
                return Err(RailError::NeedsPayer {
                    code: "authentication_required".into(),
                    url: None,
                    rail_ref: None,
                });
            }
            _ => {}
        }
        let tag = if scenario(&req.method_ref) == "failcapture" {
            "failcapture"
        } else {
            "ok"
        };
        Ok(Authorization {
            rail_ref: format!("pi_fake_{tag}_{}", short(&req.idempotency_key)),
            amount_minor: req.amount.minor,
            // the fake rail has no clock of its own; the caller replaces this with its own now + horizon
            expires_at: Instant(i64::MAX),
        })
    }

    async fn capture(&self, req: CaptureRequest) -> Result<ChargeOutcome, RailError> {
        if scenario(&req.rail_ref) == "failcapture" {
            return Err(RailError::Declined {
                code: "capture_failed".into(),
            });
        }
        let cost = Self::economics_for(MethodKind::Card).fee_on(req.amount_minor);
        Ok(ChargeOutcome {
            rail_ref: req.rail_ref,
            amount_minor: req.amount_minor,
            application_fee_minor: req.application_fee_minor,
            rail_cost_minor: Some(cost),
            settled: true,
        })
    }

    async fn release(&self, _account_ref: &str, _rail_ref: &str) -> Result<(), RailError> {
        Ok(())
    }

    async fn charge(&self, req: ChargeRequest) -> Result<ChargeOutcome, RailError> {
        if scenario(&req.method_ref) == "bankfail" {
            return Err(RailError::Declined {
                code: "insufficient_funds".into(),
            });
        }
        let cost = Self::economics_for(MethodKind::UsBankAccount).fee_on(req.amount.minor);
        Ok(ChargeOutcome {
            rail_ref: format!("py_fake_ok_{}", short(&req.idempotency_key)),
            amount_minor: req.amount.minor,
            application_fee_minor: req.application_fee_minor,
            rail_cost_minor: Some(cost),
            settled: true,
        })
    }

    async fn refund(&self, req: RefundRequest) -> Result<RefundOutcome, RailError> {
        if self
            .refund_faults
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(RailError::Transient(
                "sandbox: the refund was not confirmed".into(),
            ));
        }
        if self
            .refund_refusals
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(RailError::Declined {
                code: "refund_refused".into(),
            });
        }
        Ok(RefundOutcome {
            rail_ref: format!("re_fake_{}", short(&req.idempotency_key)),
            amount_minor: req.amount_minor,
        })
    }

    async fn balance(
        &self,
        _account_ref: &str,
        currency: Currency,
    ) -> Result<ProviderBalance, RailError> {
        // The fake holder reports no balance of its own; the action layer derives the sandbox mirror
        // from what it captured.
        Ok(ProviderBalance {
            available: Money::zero(currency),
            pending: Money::zero(currency),
        })
    }

    fn verify_notification(
        &self,
        _endpoint: Endpoint,
        _headers: &[(String, String)],
        body: &[u8],
        _now: Instant,
    ) -> Result<Notification, RailError> {
        if !self.accept_inbound {
            return Err(RailError::Invalid(
                "the sandbox rail takes no inbound notifications here (EVER_PAY_FAKE_INBOUND is off); simulations go through /v1/test_helpers".into(),
            ));
        }
        serde_json::from_slice(body)
            .map_err(|e| RailError::Invalid(format!("fake notification: {e}")))
    }
}

/// The `rail-fake` plugin.
#[derive(Debug, Clone)]
pub struct FakeRailPlugin {
    rail: Arc<FakeRail>,
}

impl FakeRailPlugin {
    /// Construct with the public URL of the hosted pages.
    #[must_use]
    pub fn new(public_url: &str) -> Self {
        Self {
            rail: Arc::new(FakeRail::new(public_url)),
        }
    }

    /// As [`FakeRailPlugin::new`], optionally accepting unsigned inbound notifications.
    #[must_use]
    pub fn with_inbound(public_url: &str, accept_inbound: bool) -> Self {
        Self {
            rail: Arc::new(FakeRail::new(public_url).accepting_inbound(accept_inbound)),
        }
    }

    /// The rail's injectable refund failures ([`FakeRail::refund_faults`]).
    #[must_use]
    pub fn refund_faults(&self) -> Arc<AtomicU32> {
        self.rail.refund_faults()
    }

    /// The rail's injectable refund refusals ([`FakeRail::refund_refusals`]).
    #[must_use]
    pub fn refund_refusals(&self) -> Arc<AtomicU32> {
        self.rail.refund_refusals()
    }
}

impl Plugin for FakeRailPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "rail-fake",
            version: env!("CARGO_PKG_VERSION"),
            description: "The sandbox rail: scripted outcomes for both pipe classes",
        }
    }

    fn register(&self, r: &mut dyn Registrar) -> Result<(), String> {
        r.rail(self.rail.clone());
        // the sandbox carries the direct-pipe shape through the same `MerchantPayeeRail` contract
        if let Some(shape) = ever_pay_pipe_api::builtin_shapes()
            .into_iter()
            .find(|s| s.id == "stripe_direct")
        {
            r.shape(shape);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsigned_notifications_are_refused_unless_a_test_harness_turns_them_on() {
        let body = br#"{"event_id":"evt_1","livemode":false,"events":[]}"#;
        let off = FakeRail::new("http://localhost");
        assert!(
            off.verify_notification(Endpoint::Connect, &[], body, Instant::from_ns(0))
                .is_err(),
            "anyone could forge a plain-JSON notification"
        );
        let on = FakeRail::new("http://localhost").accepting_inbound(true);
        assert!(
            on.verify_notification(Endpoint::Connect, &[], body, Instant::from_ns(0))
                .is_ok()
        );
    }

    #[tokio::test]
    async fn scripted_decline_and_capture_failure() {
        let rail = FakeRail::new("http://localhost");
        let setup = rail
            .setup_start(None, MethodKind::Card, None, "", "k")
            .await
            .expect("setup");
        let ok = rail
            .setup_finish(
                &setup,
                &serde_json::json!({"card":{"number":"4242424242424242"}}),
            )
            .await
            .expect("ok card");
        let bad = rail
            .setup_finish(
                &setup,
                &serde_json::json!({"card":{"number":"4000000000000002"}}),
            )
            .await
            .expect("bad card");
        let req = |m: &str| AuthorizeRequest {
            account_ref: "acct".into(),
            customer_ref: "cus".into(),
            method_ref: m.into(),
            amount: Money::from_minor(12_000, Currency::Usd),
            application_fee_minor: 60,
            idempotency_key: format!("blk:{m}"),
            description: "test".into(),
            first_use: true,
        };
        assert!(rail.authorize(req(&ok.method_ref)).await.is_ok());
        assert!(matches!(
            rail.authorize(req(&bad.method_ref)).await,
            Err(RailError::Declined { .. })
        ));
        let fc = rail
            .setup_finish(
                &setup,
                &serde_json::json!({"card":{"number":"4000000000000341"}}),
            )
            .await
            .expect("fc");
        let auth = rail
            .authorize(req(&fc.method_ref))
            .await
            .expect("authorizes");
        let cap = rail
            .capture(CaptureRequest {
                account_ref: "acct".into(),
                rail_ref: auth.rail_ref,
                amount_minor: 100,
                application_fee_minor: 1,
                idempotency_key: "c".into(),
            })
            .await;
        assert!(cap.is_err());
    }
}
