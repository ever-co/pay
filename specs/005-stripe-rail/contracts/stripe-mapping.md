# Contract: Ever Pay ↔ Stripe on the `stripe_direct` pipe (005)

*Where every Stripe fact enters and stops. Nothing in this file may appear outside
`crates/plugins/rail-stripe` (and `kyc-stripe` for standing); the contract crates see `RailRef`,
`RailEvent` and `RailError` only (constitution IV). Sources: doc 06 §5.0 and Stripe's documentation
as read 2026-10-31. Client: `async-stripe` 1.0.0-rc.10 pinned; every call sends
`Idempotency-Key` and, on the payee's account, `Stripe-Account: acct_…`.*

## 1. Actions → Stripe calls

| Ever action / trait method | Stripe call | Account | Idempotency key |
|---|---|---|---|
| `connect_session` (`POST /v1/payees/{id}/connect/sessions`) | redirect to `https://connect.stripe.com/oauth/authorize?response_type=code&scope=read_write&client_id=ca_…&state=…` | — | the `cs_` id |
| connect callback (`GET /v1/connect/callback`) | `POST https://connect.stripe.com/oauth/token` (`grant_type=authorization_code`) → `stripe_user_id`; then `GET /v1/accounts/{id}` for country, `charges_enabled`, `requirements` | platform | — |
| disconnect (`POST /v1/payees/{id}/connect/disconnect`) | `POST https://connect.stripe.com/oauth/deauthorize` (`client_id`, `stripe_user_id`) | platform | — |
| setup session, card (`POST /v1/payers/{id}/payment_methods/setup_session {kind: card}`) | `POST /v1/customers` (once per payer) + `POST /v1/setup_intents` `usage=off_session`, `customer`, `payment_method_types[]=card`, `payment_method_options[card][request_three_d_secure]=challenge`; EU/UK payee (later): `on_behalf_of=acct_payee` | platform | `si:{payer}:{cs}` |
| setup session, bank (`{kind: us_bank_account}`) | `POST /v1/setup_intents` `payment_method_types[]=us_bank_account`, `mandate_data` with the Ever mandate text accepted | platform | `si:{payer}:{cs}` |
| session complete (`POST /v1/sessions/{cs}/complete {setup_intent}`) | `GET /v1/setup_intents/{id}` (status `succeeded`), `GET /v1/payment_methods/{pm}` for brand, last4, expiry, `funding`, `country`, `regulated_status` | platform | — |
| `share_source` (first flow to a pair; then before each charge) | `POST /v1/customers` on the payee's account (once per pair) + `POST /v1/payment_methods` `customer=<platform cus>`, `payment_method=<platform pm>` → the clone | payee | `clone:{pipe_party}:{charge}` |
| `reserve_on` (block start) | `POST /v1/payment_intents` `amount`, `currency=usd`, `customer`, `payment_method=<clone>`, `capture_method=manual`, `off_session=true`, `confirm=true`, `application_fee_amount` | payee | `blk:{flow}:{block}:auth` |
| `capture_on` (block end) | `POST /v1/payment_intents/{id}/capture` `amount_to_capture`, `application_fee_amount` recomputed for the seconds booked | payee | `blk:{flow}:{block}` |
| `charge_on` (window end, bank) | `POST /v1/payment_intents` `payment_method_types[]=us_bank_account`, `confirm=true`, `off_session=true`, `application_fee_amount` | payee | `win:{pipe_party}:{window}` |
| `release_on` (slot cancelled, closed at zero, disconnect before capture) | `POST /v1/payment_intents/{id}/cancel` | payee | `rel:{reservation}` |
| `refund_on` (`POST /v1/charges/{id}/refund`) | `POST /v1/refunds` `payment_intent`, `amount?`, `refund_application_fee=true` | payee | `rf:{charge}:{n}` |
| `submit_evidence` (staging only) | `POST /v1/disputes/{id}` `evidence[…]`, `submit=false` | payee | `ev:{dispute}:{n}` |
| `merchant_balance` | `GET /v1/balance` | payee | — |
| `merchant_payouts` | `GET /v1/payouts?created[gte]=…` | payee | — |
| mirror check (daily) | `GET /v1/balance`, `GET /v1/charges?created[gte]=…` | payee | — |
| mirror check, fees (daily) | `GET /v1/application_fees?created[gte]=…` | platform | — |
| `account_standing` (`kyc-stripe`) | `GET /v1/accounts/{id}` → `charges_enabled`, `payouts_enabled`, `requirements.currently_due` | platform | — |

Idempotency keys are namespaced by rail inside the plugin (`stripe:` prefix) so a key never collides
with the fake rail's (standing test 5).

## 2. Stripe events → `RailEvent` → Ever effect

`POST /hooks/stripe` receives the platform account's events; `POST /hooks/stripe/connect` receives
connected accounts' events (each carries `account`). Both verify `Stripe-Signature`, check Stripe's
published source IPs, dedupe on the event id (`p_rail_stripe.processed_event`), fetch the object
for its current state, map to a `RailEvent` and enqueue a job; the job posts the ledger row and the
Ever event in one transaction.

| Stripe event | Endpoint | `RailEvent` | Ever effect and event |
|---|---|---|---|
| `setup_intent.succeeded` | platform | `SourceSaved` | payment method row `active`; `payer.payment_method_saved` |
| `setup_intent.setup_failed` | platform | `SourceFailed` | the hosted session shows the reason; no event |
| `payment_method.detached` | platform | `SourceRemoved` | method `removed`; flows on it pause; `payer.payment_method_removed` |
| `payment_method.automatically_updated` | platform | `SourceUpdated` | expiry and last4 refreshed; a brand change marks the MIT consent void → re-setup session (spec edge case) |
| `account.updated` | connect | `AccountUpdated` | standing recomputed; `payee.restricted` / `payee.connected` |
| `account.application.deauthorized` | connect | `AccountDisconnected` | `disconnected`; every flow to the payee pauses `payee_unavailable`; `payee.disconnected` |
| `payment_intent.amount_capturable_updated` | connect | `Authorized` | reservation `authorized`; `charge.authorized` |
| `payment_intent.succeeded` | connect | `Captured` / `Charged` | the *Charge captured / succeeded* ledger row (doc 05 §4.1) against the checkpoints it carries; `charge.succeeded` |
| `payment_intent.payment_failed` | connect | `ChargeFailed{code}` | `charge.failed`; the flow pauses at once, `paused_reason: charge_failed` |
| `payment_intent.requires_action` | connect | `NeedsPayer{session}` | `charge.failed` with `next_action_url`; the `attended` gate holds the flow |
| `payment_intent.canceled` | connect | `Released` | reservation `released` |
| `charge.refunded` | connect | `Refunded` | refund row; `application_fee.refunded` reverses Ever's fee leg; `charge.refunded` |
| `charge.dispute.created` | connect | `DisputeOpened` | `dsp_` row, evidence pack ready; `dispute.opened`, `dispute.evidence_due` |
| `charge.dispute.updated` | connect | `DisputeUpdated` | status mirrored |
| `charge.dispute.closed` | connect | `DisputeClosed{outcome}` | `dispute.closed`; **no ledger row debits an Ever account** |
| `balance.available` | connect | `BalanceChanged` | mirror refreshed; `payee.balance_updated` (coalesced ≤ 1/min) |
| `payout.created` / `payout.paid` / `payout.failed` / `payout.canceled` | connect | `PayoutMirrored` | `ever_pay_payout` mirror row; `payout.mirrored` |
| `mandate.updated` (`status: inactive`) | connect | `MandateInactive` | the bank method unusable on that payee; pair's flows pause |
| `radar.early_fraud_warning.created` | connect | `FraudWarning` | a `risk-basic` signal; dispute-rate counters |
| `application_fee.created` / `application_fee.refunded` | platform | `FeeCollected` / `FeeRefunded` | `fees:ever:receivable` rows; reconciled daily |

Duplicate deliveries produce one effect; out-of-order events reconcile against the stored object's
`created`/status; an event up to Stripe's 3-day retry window late is processed normally; older ones
open a reconciliation case rather than moving money.

## 3. Errors

| Stripe | `RailError` | Ever |
|---|---|---|
| `card_declined`, `insufficient_funds`, `expired_card` | `Declined{code}` | `charge.failed`; pause `charge_failed` |
| `authentication_required` | `NeedsPayer{session}` | `charge.failed` with `next_action_url` |
| `rate_limit` (429) | `Busy{retry_after}` | job retry with backoff; batches sized to 25 req/s in TEST |
| `account_invalid`, OAuth `invalid_grant` | `AccountUnavailable` | payee `disconnected` or the connect session fails |
| network / 5xx | `Transient` | job retry with the same idempotency key |

## 4. Configuration

`EVER_PAY_STRIPE_SECRET_KEY`, `EVER_PAY_STRIPE_PUBLISHABLE_KEY`, `EVER_PAY_STRIPE_CONNECT_CLIENT_ID`
(`ca_…`), `EVER_PAY_STRIPE_WEBHOOK_SECRET`, `EVER_PAY_STRIPE_CONNECT_WEBHOOK_SECRET`,
`EVER_PAY_OPERATOR_ENTITY` (required; boot refuses without it), `EVER_PAY_WATCHMAN_URL` (required in
live mode), `EVER_PAY_TURNSTILE_SITE_KEY`, `EVER_PAY_TURNSTILE_SECRET`. The nightly suite reads the
`EVER_PAY_STRIPE_TEST_*` twins and refuses a key that does not start with `sk_test_`/`rk_test_`.
