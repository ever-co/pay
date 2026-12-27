// SPDX-License-Identifier: Apache-2.0
//! Inbound notifications: `Stripe-Signature` verification and the mapping to neutral
//! [`RailEvent`]s. Pure functions over raw bytes — no I/O, no clock of their own.
//!
//! # The scheme
//!
//! ```text
//! Stripe-Signature: t=<unix seconds>,v1=<hex>[,v1=<hex>…][,v0=…]
//! expected = HMAC-SHA256(endpoint secret, "<t>.<raw body>")
//! accept iff |now − t| ≤ 300 s  AND  any v1 == expected (constant time)
//! ```
//!
//! Several `v1` values appear while a secret is being rolled; any match accepts. The compare is
//! `Mac::verify_slice`, constant-time by construction. Hand-rolled rather than a second
//! release-candidate crate for forty lines (the ever-co/now reasoning).
//!
//! # The mapping
//!
//! On `stripe_direct` every money fact happens on a **connected** account, so every mapped event
//! must carry the event's `account`; one without it (the platform's own activity) is `Ignored`.
//! The neutral charge reference is the **PaymentIntent id** wherever Stripe gives one (a charge's
//! `payment_intent`), so a capture, its `charge.*` events, its refund and its dispute all name the
//! same reference the rail returned from `authorize` / `charge`.

use hmac::{Hmac, Mac as _};
use serde_json::Value;
use sha2::Sha256;

use ever_pay_core::{Currency, Instant};
use ever_pay_rail_api::{ConnectedAccount, Notification, RailError, RailEvent};

use crate::account::{AccountFacts, connected_account};

/// How far a delivery's timestamp may sit from `now`: Stripe's own recommendation.
pub const TOLERANCE_SECONDS: i64 = 300;

type HmacSha256 = Hmac<Sha256>;

const NS_PER_S: i64 = 1_000_000_000;

/// Verify a `Stripe-Signature` header over the raw body.
///
/// # Errors
/// [`RailError::Invalid`] naming which check failed (missing header, malformed header, outside
/// the tolerance, no matching signature); never quoting the body or a signature.
pub fn verify_signature(
    secret: &str,
    header: Option<&str>,
    body: &[u8],
    now: Instant,
) -> Result<(), RailError> {
    let refuse = |why: &str| RailError::Invalid(format!("notification refused: {why}"));
    let header = header.ok_or_else(|| refuse("no Stripe-Signature header"))?;
    let mut timestamp: Option<i64> = None;
    let mut candidates: Vec<Vec<u8>> = Vec::new();
    for part in header.split(',') {
        let Some((key, value)) = part.trim().split_once('=') else {
            continue;
        };
        match key {
            "t" => {
                timestamp = Some(
                    value
                        .parse()
                        .map_err(|_| refuse("Stripe-Signature `t` is not a number"))?,
                )
            }
            "v1" => candidates
                .push(hex::decode(value).map_err(|_| refuse("Stripe-Signature `v1` is not hex"))?),
            // `v0` (test-mode legacy) and anything Stripe adds later are ignored, as documented.
            _ => {}
        }
    }
    let timestamp = timestamp.ok_or_else(|| refuse("Stripe-Signature has no `t`"))?;
    if candidates.is_empty() {
        return Err(refuse("Stripe-Signature has no `v1`"));
    }
    // Tolerance first: a replayed old delivery is refused for being old, the more useful reason.
    let skew = now
        .ns()
        .div_euclid(NS_PER_S)
        .saturating_sub(timestamp)
        .saturating_abs();
    if skew > TOLERANCE_SECONDS {
        return Err(refuse(&format!(
            "signature timestamp is {skew}s from now (tolerance {TOLERANCE_SECONDS}s)"
        )));
    }
    let accepted = candidates.iter().any(|candidate| {
        let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        mac.verify_slice(candidate).is_ok()
    });
    if accepted {
        Ok(())
    } else {
        Err(refuse("no Stripe-Signature `v1` matches this body"))
    }
}

/// Sign a body the way Stripe does — for tests that deliver real-shaped events, nothing else.
#[must_use]
pub fn sign_for_test(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .unwrap_or_else(|_| unreachable!("HMAC accepts a key of any length"));
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!(
        "t={timestamp},v1={}",
        hex::encode(mac.finalize().into_bytes())
    )
}

/// The header value for `name`, matched case-insensitively.
pub(crate) fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn i(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

fn at(seconds: Option<i64>) -> Option<Instant> {
    seconds
        .and_then(|secs| secs.checked_mul(NS_PER_S))
        .map(Instant::from_ns)
}

/// A string or an expanded object's `id`.
fn id_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    match v.get(key)? {
        Value::String(id) => Some(id.as_str()),
        Value::Object(o) => o.get("id").and_then(Value::as_str),
        _ => None,
    }
}

/// The neutral reference of a charge-like object: its PaymentIntent when it has one.
fn charge_ref(object: &Value) -> String {
    id_of(object, "payment_intent")
        .or_else(|| s(object, "id"))
        .unwrap_or_default()
        .to_owned()
}

/// The fee on an expanded balance transaction (`latest_charge.balance_transaction.fee`).
fn balance_transaction_fee(charge: &Value) -> Option<i64> {
    charge
        .get("balance_transaction")
        .and_then(|bt| bt.get("fee"))
        .and_then(Value::as_i64)
}

/// Map a verified body to a [`Notification`].
///
/// # Errors
/// [`RailError::Invalid`] when the body is not JSON or not an event (no `evt_` id).
pub fn map_event(body: &[u8]) -> Result<Notification, RailError> {
    let event: Value = serde_json::from_slice(body)
        .map_err(|e| RailError::Invalid(format!("notification body is not JSON: {e}")))?;
    let event_id = s(&event, "id")
        .filter(|id| id.starts_with("evt_"))
        .ok_or_else(|| RailError::Invalid("notification has no event id".into()))?
        .to_owned();
    let livemode = event
        .get("livemode")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let kind = s(&event, "type").unwrap_or_default();
    let account = s(&event, "account").map(str::to_owned);
    let object = event.pointer("/data/object");
    let mapped = match (account, object) {
        (Some(account_ref), Some(object)) => map_object(kind, account_ref, object),
        // No `account`: the platform's own activity, which `stripe_direct` never books. No
        // `data.object`: a thin event, which carries only a pointer; the job re-reads the object.
        _ => RailEvent::Ignored,
    };
    Ok(Notification {
        event_id,
        livemode,
        events: vec![mapped],
    })
}

fn map_object(kind: &str, account_ref: String, object: &Value) -> RailEvent {
    match kind {
        "payment_intent.succeeded" => RailEvent::ChargeSucceeded {
            rail_ref: s(object, "id").unwrap_or_default().to_owned(),
            amount_minor: i(object, "amount_received")
                .or_else(|| i(object, "amount"))
                .unwrap_or(0),
            application_fee_minor: i(object, "application_fee_amount").unwrap_or(0),
            rail_cost_minor: object
                .get("latest_charge")
                .and_then(balance_transaction_fee),
            account_ref,
        },
        // A manual-capture authorization fires `charge.succeeded` with `captured: false` when the
        // block is AUTHORIZED; no money has been taken yet, so it is not a charge that succeeded.
        "charge.succeeded" if object.get("captured").and_then(Value::as_bool) == Some(true) => {
            RailEvent::ChargeSucceeded {
                rail_ref: charge_ref(object),
                amount_minor: i(object, "amount_captured").unwrap_or(0),
                application_fee_minor: i(object, "application_fee_amount").unwrap_or(0),
                rail_cost_minor: balance_transaction_fee(object),
                account_ref,
            }
        }
        "payment_intent.payment_failed" => {
            let err = object.get("last_payment_error");
            let code = err
                .and_then(|e| s(e, "decline_code").or_else(|| s(e, "code")))
                .unwrap_or("payment_failed")
                .to_owned();
            RailEvent::ChargeFailed {
                rail_ref: s(object, "id").unwrap_or_default().to_owned(),
                code,
                account_ref,
            }
        }
        "charge.failed" => {
            let code = s(object, "failure_code")
                .or_else(|| object.pointer("/outcome/reason").and_then(Value::as_str))
                .unwrap_or("charge_failed")
                .to_owned();
            RailEvent::ChargeFailed {
                rail_ref: charge_ref(object),
                code,
                account_ref,
            }
        }
        "charge.refunded" => RailEvent::ChargeRefunded {
            rail_ref: charge_ref(object),
            amount_minor: i(object, "amount_refunded").unwrap_or(0),
            account_ref,
        },
        "charge.dispute.created" => RailEvent::DisputeOpened {
            charge_rail_ref: id_of(object, "payment_intent")
                .or_else(|| id_of(object, "charge"))
                .unwrap_or_default()
                .to_owned(),
            dispute_ref: s(object, "id").unwrap_or_default().to_owned(),
            amount_minor: i(object, "amount").unwrap_or(0),
            evidence_due: at(object
                .pointer("/evidence_details/due_by")
                .and_then(Value::as_i64)),
            account_ref,
        },
        "charge.dispute.closed" => RailEvent::DisputeClosed {
            dispute_ref: s(object, "id").unwrap_or_default().to_owned(),
            outcome: dispute_outcome(s(object, "status").unwrap_or("unknown")).to_owned(),
            account_ref,
        },
        "account.updated" => RailEvent::AccountUpdated {
            account: account_from_json(&account_ref, object),
        },
        "account.application.deauthorized" => RailEvent::AccountDeauthorized { account_ref },
        "balance.available" => RailEvent::BalanceChanged { account_ref },
        "payout.paid" => match s(object, "currency").and_then(|c| c.parse::<Currency>().ok()) {
            Some(currency) => RailEvent::PayoutPaid {
                payout_ref: s(object, "id").unwrap_or_default().to_owned(),
                amount_minor: i(object, "amount").unwrap_or(0),
                currency,
                arrival: at(i(object, "arrival_date")),
                account_ref,
            },
            // A payout in a currency this build cannot represent is mirrored by the balance read.
            None => RailEvent::BalanceChanged { account_ref },
        },
        _ => RailEvent::Ignored,
    }
}

/// Stripe's closing statuses in the contract's words.
fn dispute_outcome(status: &str) -> &str {
    match status {
        "won" => "won",
        "lost" => "lost",
        // An inquiry closed without becoming a chargeback, or a chargeback prevented: nothing lost.
        "warning_closed" | "prevented" => "withdrawn",
        other => other,
    }
}

/// The connected account from an `account.updated` payload (the same rules as a read).
fn account_from_json(account_ref: &str, object: &Value) -> ConnectedAccount {
    let controller = object.get("controller");
    connected_account(AccountFacts {
        id: s(object, "id").unwrap_or(account_ref).to_owned(),
        charges_enabled: object
            .get("charges_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        currently_due: object
            .pointer("/requirements/currently_due")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        country: s(object, "country").map(str::to_owned),
        default_currency: s(object, "default_currency").map(str::to_owned),
        controller_type: controller.and_then(|c| s(c, "type")).map(str::to_owned),
        is_controller: controller
            .and_then(|c| c.get("is_controller"))
            .and_then(Value::as_bool),
        dashboard_type: controller
            .and_then(|c| c.pointer("/stripe_dashboard/type"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "whsec_test_secret_for_unit_tests";
    const T: i64 = 1_793_455_200; // 2026-10-31T14:00:00Z

    fn now(secs: i64) -> Instant {
        Instant::from_ns(secs * NS_PER_S)
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!("{}/fixtures/events/{name}.json", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("fixture {path}: {e}"))
    }

    #[test]
    fn a_good_signature_verifies() -> Result<(), RailError> {
        let body = br#"{"id":"evt_1"}"#;
        verify_signature(
            SECRET,
            Some(&sign_for_test(SECRET, T, body)),
            body,
            now(T + 10),
        )
    }

    #[test]
    fn a_tampered_body_or_wrong_secret_is_refused() {
        let body = br#"{"id":"evt_1","amount":100}"#;
        let header = sign_for_test(SECRET, T, body);
        let tampered = br#"{"id":"evt_1","amount":999}"#;
        assert!(
            verify_signature(SECRET, Some(&header), tampered, now(T)).is_err(),
            "tampered body"
        );
        assert!(
            verify_signature("whsec_other", Some(&header), body, now(T)).is_err(),
            "wrong secret"
        );
        let flipped = header.replace("t=1793455200", "t=1793455201");
        assert!(
            verify_signature(SECRET, Some(&flipped), body, now(T)).is_err(),
            "tampered timestamp"
        );
        assert!(
            verify_signature(SECRET, None, body, now(T)).is_err(),
            "no header"
        );
        assert!(
            verify_signature(SECRET, Some("t=1793455200"), body, now(T)).is_err(),
            "no v1"
        );
        assert!(
            verify_signature(SECRET, Some("v1=abcd"), body, now(T)).is_err(),
            "no t"
        );
        assert!(
            verify_signature(SECRET, Some("t=x,v1=abcd"), body, now(T)).is_err(),
            "t not a number"
        );
        assert!(
            verify_signature(SECRET, Some("t=1793455200,v1=zz"), body, now(T)).is_err(),
            "v1 not hex"
        );
    }

    #[test]
    fn outside_the_tolerance_is_refused_in_both_directions() {
        let body = br#"{"id":"evt_1"}"#;
        let header = sign_for_test(SECRET, T, body);
        assert!(
            verify_signature(SECRET, Some(&header), body, now(T + 300)).is_ok(),
            "the edge is inside"
        );
        let late =
            verify_signature(SECRET, Some(&header), body, now(T + 301)).expect_err("301 s late");
        assert!(late.to_string().contains("tolerance"), "{late}");
        assert!(
            verify_signature(SECRET, Some(&header), body, now(T - 301)).is_err(),
            "301 s early"
        );
    }

    /// During a secret roll Stripe signs with both secrets: either one verifies, in any order.
    #[test]
    fn rotated_multiple_signatures_any_match_accepts() {
        let body = br#"{"id":"evt_1"}"#;
        let old = sign_for_test("whsec_old", T, body);
        let new = sign_for_test("whsec_new", T, body);
        let v1 = |h: &str| {
            h.split_once("v1=")
                .map(|(_, v)| v.to_owned())
                .unwrap_or_default()
        };
        let both = format!("t={T},v1={},v1={},v0=deadbeef", v1(&old), v1(&new));
        assert!(verify_signature("whsec_old", Some(&both), body, now(T)).is_ok());
        assert!(verify_signature("whsec_new", Some(&both), body, now(T)).is_ok());
        assert!(verify_signature("whsec_third", Some(&both), body, now(T)).is_err());
        let reversed = format!("t={T}, v1={}, v1={}", v1(&new), v1(&old));
        assert!(
            verify_signature("whsec_old", Some(&reversed), body, now(T)).is_ok(),
            "spaces and order"
        );
    }

    #[test]
    fn payment_intent_succeeded_maps_with_the_application_fee() -> Result<(), RailError> {
        let n = map_event(&fixture("payment_intent.succeeded"))?;
        assert_eq!(n.event_id, "evt_3QpiSucceeded0001");
        assert!(!n.livemode);
        assert_eq!(
            n.events,
            vec![RailEvent::ChargeSucceeded {
                account_ref: "acct_1PayeeStandard01".into(),
                rail_ref: "pi_3QpiBlock0001".into(),
                amount_minor: 2_906,
                application_fee_minor: 15,
                // A webhook does not expand the charge, so the processing fee is read later.
                rail_cost_minor: None,
            }]
        );
        Ok(())
    }

    #[test]
    fn an_expanded_balance_transaction_yields_the_processing_fee() -> Result<(), RailError> {
        let mut event: Value = serde_json::from_slice(&fixture("payment_intent.succeeded"))
            .map_err(|e| RailError::Invalid(e.to_string()))?;
        if let Some(pi) = event.pointer_mut("/data/object") {
            pi["latest_charge"] = serde_json::json!({
                "id": "ch_3QpiBlock0001",
                "balance_transaction": { "id": "txn_1", "fee": 114, "net": 2792 }
            });
        }
        let n = map_event(event.to_string().as_bytes())?;
        assert!(
            matches!(
                n.events.as_slice(),
                [RailEvent::ChargeSucceeded {
                    rail_cost_minor: Some(114),
                    ..
                }]
            ),
            "{:?}",
            n.events
        );
        Ok(())
    }

    #[test]
    fn charge_succeeded_maps_only_once_captured() -> Result<(), RailError> {
        let captured = map_event(&fixture("charge.succeeded"))?;
        assert_eq!(
            captured.events,
            vec![RailEvent::ChargeSucceeded {
                account_ref: "acct_1PayeeStandard01".into(),
                rail_ref: "pi_3QbankWindow0001".into(),
                amount_minor: 96_000,
                application_fee_minor: 480,
                rail_cost_minor: None,
            }]
        );
        let authorized = map_event(&fixture("charge.succeeded.authorized"))?;
        assert_eq!(
            authorized.events,
            vec![RailEvent::Ignored],
            "an authorization is not a charge"
        );
        Ok(())
    }

    #[test]
    fn failures_map_with_neutral_codes() -> Result<(), RailError> {
        let pi = map_event(&fixture("payment_intent.payment_failed"))?;
        assert_eq!(
            pi.events,
            vec![RailEvent::ChargeFailed {
                account_ref: "acct_1PayeeStandard01".into(),
                rail_ref: "pi_3QpiDeclined0001".into(),
                code: "insufficient_funds".into(),
            }]
        );
        let ach = map_event(&fixture("charge.failed"))?;
        assert_eq!(
            ach.events,
            vec![RailEvent::ChargeFailed {
                account_ref: "acct_1PayeeStandard01".into(),
                rail_ref: "pi_3QbankWindow0002".into(),
                code: "debit_not_authorized".into(),
            }]
        );
        Ok(())
    }

    #[test]
    fn refunds_and_disputes_name_the_payment_intent() -> Result<(), RailError> {
        let refund = map_event(&fixture("charge.refunded"))?;
        assert_eq!(
            refund.events,
            vec![RailEvent::ChargeRefunded {
                account_ref: "acct_1PayeeStandard01".into(),
                rail_ref: "pi_3QpiBlock0001".into(),
                amount_minor: 2_906,
            }]
        );
        let opened = map_event(&fixture("charge.dispute.created"))?;
        assert_eq!(
            opened.events,
            vec![RailEvent::DisputeOpened {
                account_ref: "acct_1PayeeStandard01".into(),
                charge_rail_ref: "pi_3QpiBlock0001".into(),
                dispute_ref: "du_1QdisputeOpen01".into(),
                amount_minor: 2_906,
                evidence_due: Some(Instant::from_ns(1_794_355_199 * NS_PER_S)),
            }]
        );
        let closed = map_event(&fixture("charge.dispute.closed"))?;
        assert_eq!(
            closed.events,
            vec![RailEvent::DisputeClosed {
                account_ref: "acct_1PayeeStandard01".into(),
                dispute_ref: "du_1QdisputeOpen01".into(),
                outcome: "won".into(),
            }]
        );
        assert_eq!(dispute_outcome("warning_closed"), "withdrawn");
        Ok(())
    }

    #[test]
    fn account_events_map_to_standing() -> Result<(), RailError> {
        let updated = map_event(&fixture("account.updated"))?;
        let [RailEvent::AccountUpdated { account }] = updated.events.as_slice() else {
            panic!("expected one AccountUpdated, got {:?}", updated.events);
        };
        assert_eq!(account.account_ref, "acct_1PayeeStandard01");
        assert!(!account.charges_enabled);
        assert_eq!(
            account.requirements_due,
            vec![
                "external_account".to_owned(),
                "tos_acceptance.date".to_owned()
            ]
        );
        assert_eq!(
            account.dashboard_url.as_deref(),
            Some("https://dashboard.stripe.com/acct_1PayeeStandard01")
        );
        assert_eq!(account.requirements_url, account.dashboard_url);
        assert_eq!(account.country.as_deref(), Some("US"));
        assert_eq!(account.default_currency, Some(Currency::Usd));
        assert!(!account.controlled_elsewhere);

        let gone = map_event(&fixture("account.application.deauthorized"))?;
        assert_eq!(
            gone.events,
            vec![RailEvent::AccountDeauthorized {
                account_ref: "acct_1PayeeStandard01".into()
            }]
        );
        Ok(())
    }

    #[test]
    fn balance_and_payout_events_map() -> Result<(), RailError> {
        let balance = map_event(&fixture("balance.available"))?;
        assert_eq!(
            balance.events,
            vec![RailEvent::BalanceChanged {
                account_ref: "acct_1PayeeStandard01".into()
            }]
        );
        let payout = map_event(&fixture("payout.paid"))?;
        assert_eq!(
            payout.events,
            vec![RailEvent::PayoutPaid {
                account_ref: "acct_1PayeeStandard01".into(),
                payout_ref: "po_1QpayoutPaid001".into(),
                amount_minor: 11_940,
                currency: Currency::Usd,
                arrival: Some(Instant::from_ns(1_794_009_600 * NS_PER_S)),
            }]
        );
        Ok(())
    }

    #[test]
    fn everything_else_is_ignored_and_bad_bodies_refused() -> Result<(), RailError> {
        let other = map_event(&fixture("customer.created"))?;
        assert_eq!(other.event_id, "evt_1QcustomerCreated1");
        assert_eq!(other.events, vec![RailEvent::Ignored]);
        let platform = map_event(br#"{"id":"evt_p","type":"payment_intent.succeeded","livemode":false,"data":{"object":{"id":"pi_x","amount_received":100}}}"#)?;
        assert_eq!(
            platform.events,
            vec![RailEvent::Ignored],
            "no `account`: the platform's own activity"
        );
        let thin = map_event(br#"{"id":"evt_t","object":"v2.core.event","type":"v1.payment_intent.succeeded","account":"acct_1"}"#)?;
        assert_eq!(
            thin.events,
            vec![RailEvent::Ignored],
            "a thin event carries no object"
        );
        assert!(map_event(b"not json").is_err());
        assert!(
            map_event(br#"{"type":"payment_intent.succeeded"}"#).is_err(),
            "no event id"
        );
        Ok(())
    }
}
