# Data Model: 005 — Stripe rail — the `stripe_direct` pipe (MVP)

*Data model for [plan.md](plan.md). Source: `docs/14-data-model.md` §2–§5 and §8. The tables are created by
specs 003 and 004 (this feature writes their Stripe-sourced columns); the only tables this feature
creates are the plugin's own, in schema `p_rail_stripe`. Wire shapes: `specs/004-…/contracts/mvp-surface.md`;
the Stripe side of every field: [contracts/stripe-mapping.md](contracts/stripe-mapping.md). Money
`bigint` minor units; Stripe ids are opaque `text` (`RailRef`) and never leave the rail's columns.*

## 1. What Ever stores about the payee's Stripe account (`ever_pay_payee`, spec 004)

| Column | Source | Rule |
|---|---|---|
| `connect_provider` | `'stripe'` | |
| `stripe_account_id` | OAuth token exchange `stripe_user_id` | **the only thing Ever stores about the account** besides the dashboard link (spec 004 US8 assertion); no access token is persisted (Ever acts on the account with its platform key and the `Stripe-Account` header) |
| `dashboard_url` | `https://dashboard.stripe.com/` (Standard accounts use their own dashboard) | |
| `connect_status` | `account.updated`, `account.application.deauthorized` | `needs_connect → connected → needs_attention ↔ connected → disconnected` |
| `standing` | `kyc-stripe` from `charges_enabled`, `payouts_enabled`, `requirements.currently_due` | `can_receive` when `charges_enabled`; `needs_attention{url}` when `currently_due` is non-empty; `restricted{reason}` when charges are disabled |
| `provider_balance_available_minor`, `provider_balance_pending_minor`, `provider_balance_as_of` | Balance API with `Stripe-Account` | refreshed on `balance.available` and at most once a minute on read; labelled as Stripe's figures |
| `country` | the account's country | non-US accounts refused |

**Payee connect state machine**
```text
needs_connect ──OAuth callback (account not controlled by another platform)──▶ connected
connected ──requirements.currently_due ≠ ∅──▶ needs_attention ──requirements met──▶ connected
connected | needs_attention ──account.application.deauthorized | POST …/connect/disconnect──▶ disconnected
                                   (every flow to the payee pauses: payee_unavailable; payee.disconnected)
disconnected ──a new OAuth──▶ connected
```

## 2. Payment methods (`ever_pay_payment_method`, spec 004/003)

| Column | Source | Rule |
|---|---|---|
| `rail` | `'stripe'` | |
| `kind` | `card` \| `us_bank_account` | only the clonable kinds |
| `rail_ref` | the PaymentMethod id **on Ever's platform account** | never charged on the platform account |
| `brand`, `last4`, `expires_at` | the PaymentMethod | |
| `funding`, `regulated_status`, `issuer_country` | `card.funding`, `card.regulated_status`, `card.country` | `prepaid` refused (spec 003 FR-028) |
| `mandate_accepted_at`, `mandate_text` | the hosted page's acceptance | the MIT terms or the ACH mandate **verbatim**, from `templates/{mit-terms,ach-mandate}.v1.md` with the version recorded |
| `status` | | `active → removed`; `expiring` is an event (`payer.payment_method_expiring` 30 days ahead), not a state |

`ever_pay_payer.platform_customer_id` holds the payer's Customer on Ever's platform account.

## 3. The payer–payee pair (`ever_pay_pipe_party`, spec 003)

`provider_customer_ref` = the payer's Customer **on the connected account**;
`cloned_payment_method_refs` = `{pm_id: last clone id}` (informational — a clone is consumed by one
charge, so the job re-clones per block or window); `status` `active · suspended (method removed or
payee disconnected)`. Created by the first flow to the pair.

## 4. Charges and reservations (`ever_pay_charge`, `ever_pay_reservation`, spec 003)

| `ever_pay_charge.kind` | Stripe call (payee's account) | `idempotency_key` |
|---|---|---|
| `authorize` | PaymentIntent `capture_method=manual`, `off_session`, `confirm`, `application_fee_amount` for the block | `blk:{flow}:{block}:auth` |
| `capture` | `POST /v1/payment_intents/{id}/capture` `amount_to_capture`, recomputed `application_fee_amount` | `blk:{flow}:{block}` |
| `charge` | PaymentIntent `us_bank_account`, `confirm`, `off_session`, `application_fee_amount` for the window | `win:{pipe_party}:{window}` |
| `refund` | `POST /v1/refunds` with `refund_application_fee=true` | `rf:{charge}:{n}` |

Every key is namespaced by rail when sent (`stripe:` prefix inside the rail; spec 001 R5). The ledger
row of a charge is posted from Stripe's reported outcome, never the request.

**Charge state machine**
```text
pending ──payment_intent.amount_capturable_updated (authorize) | payment_intent.succeeded──▶ succeeded
pending ──payment_intent.payment_failed | requires_action──▶ failed {code, next_action_url}
                     (charge.failed; the flow pauses: paused_reason charge_failed)
succeeded (authorize) ──capture──▶ the capture row succeeds; the authorize row's reservation is captured
succeeded ──charge.refunded──▶ a refund row; the charge stays succeeded
pending (authorize) ──release_on (slot cancelled, flow closed at zero, disconnect)──▶ canceled
```

**Reservation** (`rsv_`): `rail_ref` = the PaymentIntent; `amount_minor` = the block; `expires_at` =
`capture_before`; `captured_minor`; `status` `authorized → captured | released | expired | declined`;
`adopted_from` (spec 008).

## 5. Disputes (`ever_pay_dispute`, spec 003/004)

`charge_id` · `payee_id` · `amount_minor` · `status` (`needs_response → under_review → won | lost`,
from `charge.dispute.*`) · `opened_at` · `evidence_due_at` (`evidence_details.due_by`) ·
`evidence_exported_at` · `evidence_staged_at` · `closed_at` · `outcome` · `recovery = []`
(direct pipes: the payee is merchant of record; no Ever ledger debit).

## 6. Payouts mirror (`ever_pay_payout`, `mirrored = true`)

From the connected account's `payout.*` events and `GET /v1/payouts` with `Stripe-Account`;
read-only; `payout.mirrored` fires; Instant Payouts the payee triggers appear here too.

## 7. Plugin tables (`p_rail_stripe`, the plugin's `MigrationSet`)

| Table | Columns | Rule |
|---|---|---|
| `processed_event` | `event_id text PK`, `account text`, `type`, `received_at`, `handled_at` | dedupe; a duplicate delivery produces no second effect; kept 35 days (beyond Stripe's 3-day retry window and 30-day event list) |
| `oauth_state` | `state_hash`, `session_id` (`cs_`), `expires_at` | binds the OAuth `state` to the hosted session |

## 8. Reconciliation and screening (spec 003/004 tables)

`ever_pay_reconciliation_case` rows opened by the daily mirror check: `rail = 'stripe'`, `position =
'mirror:stripe:{payee}' | 'charges:{payee}' | 'fees:ever:receivable'`, `ledger_minor`, `rail_minor`,
`status open → resolved`. `ever_pay_sanctions_screening` rows: `source = 'watchman' | 'stripe'`,
`result clear | hit | review`, `frozen`.

## 9. Economics (no table — the dated fixture)

`RailEconomics` per method is read from `crates/plugins/rail-stripe/fixtures/stripe-pricing-2026-10-31.json`
([contracts/pricing-fixture.md](contracts/pricing-fixture.md)); the date in the file name is the
monthly manual check.
