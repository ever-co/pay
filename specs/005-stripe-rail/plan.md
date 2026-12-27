# Implementation Plan: 005 — Stripe rail — the `stripe_direct` pipe (MVP)

**Branch**: `005-stripe-rail` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/005-stripe-rail/spec.md`.

## Summary

`rail-stripe` implements `MerchantPayeeRail` for the `stripe_direct` pipe: the payee connects their
own Stripe **Standard** account through Connect OAuth (`read_write`; `losses: stripe`, `fees:
account`, no platform controls); the payer saves a card (SetupIntent, off-session, 3DS challenge) or
a US bank account (ACH Direct Debit mandate) once, as a customer on Ever's platform account, which
holds no money; for each payer–payee pair the method is cloned to the payee's account per charge;
cards run as `reserve` — one manual-capture PaymentIntent per block on the payee's account
(`Stripe-Account` header), captured once for exactly what accrued with `application_fee_amount` =
Ever's per-second fee × the seconds booked, the remainder released, the next block authorized after
the capture, never two authorizations stacked — and bank debits as one `charge` per pair per window.
Disputes arrive on the Connect endpoint and produce an evidence pack; refunds run on the payee's
account with `refund_application_fee`. Webhooks are verified, deduplicated and replay-safe; a daily
mirror check compares the ledger with each payee's Balance API figures and charge list and opens a
reconciliation case above one minor unit. `kyc-stripe` derives standing from the account; the MVP
fraud and PCI controls (3DS on first authorization, prepaid block, Radar, Turnstile, velocity caps,
hosted fields, CSP, weekly page integrity, Stripe's IP allow-list) and the sanctions screen (Moov
Watchman, `frozen` flows) complete the pipe. The rail passes the conformance suite nightly against
Stripe TEST. Money never rests anywhere Ever controls.

## Technical Context

**Language/Version**: Rust 1.98, edition 2024.

**Primary Dependencies**: `async-stripe` **1.0.0-rc.10** (2026-10-26; modular crates
`stripe-core`, `stripe-payment`, `stripe-connect`, `stripe-webhook`, `stripe-fraud` with per-resource
features) pinned to that exact release candidate and used only inside `crates/plugins/rail-stripe`
behind the rail trait (as in Ever Now; doc 06 §4.1) — its licence is checked by
`cargo deny` when added; `hmac`/`sha2` (webhook signatures, through
`stripe-webhook`); `reqwest` (Watchman, Turnstile); `serde_json`; `sqlx` 0.9 runtime queries.

**Storage**: PostgreSQL 17 — tables owned by spec 003/004 (`ever_pay_payee` connect columns,
`ever_pay_payment_method`, `ever_pay_pipe_party`, `ever_pay_charge`, `ever_pay_reservation`,
`ever_pay_dispute`, `ever_pay_payout` mirror, `ever_pay_reconciliation_case`,
`ever_pay_sanctions_screening`); the plugin's own `p_rail_stripe` schema holds only the processed
Stripe event ids (dedupe) and the cloned-method map cache. Money `bigint` minor.

**Testing**: unit tests on the transformers (Ever request → Stripe parameters) with recorded fixtures;
`crates/plugins/rail-stripe/tests/conformance_stripe_test.rs` runs the rail contract conformance suite
of `crates/contracts/rail` against Stripe TEST nightly (`EVER_PAY_STRIPE_TEST_SECRET_KEY` and friends,
test keys only); Stripe-signed webhook fixtures for replay, duplicate, out-of-order and 3-day-late
events; standing test 6 (neutrality grep: no Stripe type in any `pub` item outside `rail-stripe`)
and standing test 8 (the mirror check's known-dirty control) gain their Stripe cases; the Stripe
TEST end-to-end suite `tests/stripe-test/` nightly.

**Target Platform**: the server, `ever-pay-server` (roles `api`, `worker`, `webhooks`); inbound
`POST /hooks/stripe` and `POST /hooks/stripe/connect` (`mvp-surface.md`).

**Project Type**: a T4 rail plugin plus a T4 KYC plugin and a T1 identity contract.

**Performance Goals**: charges within 60 s of their block or window boundary p99 (doc 12 §7 SLO); the settlement batch sized to Stripe TEST's **25 requests/s** (100 live), read from
`economics(method).request_budget_per_second` (doc 06 §3.1).

**Constraints**: USD only, non-USD connected accounts refused; no Stripe type outside
`rail-stripe`; rails never called inside a database transaction (jobs only); one authorization per
block, never stacked (Visa MIT authorizations are valid 4 days 18 hours); a block never exceeds the
card's `capture_before`; `on_missing_tin: pause` is the only tax mode; surcharging off by default;
hosted fields only (SAQ A); a real rail without
`EVER_PAY_OPERATOR_ENTITY` refuses to boot (doc 03 §6).

**Scale/Scope**: 1 rail plugin with 2 payment methods (card, `us_bank_account`), 2 inbound webhook
endpoints, ≈ 20 Stripe event types mapped ([contracts/stripe-mapping.md](contracts/stripe-mapping.md)),
1 pricing fixture, 1 daily reconciliation job, 1 weekly page-integrity job.

## Constitution Check

*GATE: passed before research; re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | `rail-stripe` and `kyc-stripe` are T4 plugins with no sibling edge; deleting `rail-stripe` leaves a green build on the fake rail (standing test 7) | PASS |
| II. Permissive licences only | `async-stripe` pinned and gated by `cargo deny`; no Stripe SDK in another language | PASS |
| III. The money path is privileged | Charges only for booked seconds; the ledger books from Stripe's reported outcome (`payment_intent.succeeded`, `charge.refunded`), never from the request; rails called only from jobs; idempotency keys `blk:{flow}:{block}`, `win:{pipe_party}:{window}` namespaced by rail | PASS |
| IV. Rail-neutral by construction | The contract (`MerchantPayeeRail`, `RailEvent`) names no provider; the transformer boundary keeps Stripe ids opaque (`RailRef`); the neutrality grep includes this crate's `pub` items | PASS |
| V. Real-time; stream never a dependency | Rail outcomes become outbox events (`charge.*`, `payee.*`) and syncs after commit | PASS |
| VI. Plain English | Hosted-page and pipe-note strings pass the vocabulary lint; the payer and payee notes are the compliance assessment's texts | PASS |
| VII. Developer experience | Disputes, refunds and evidence through the same action layer; simulations hit the same ingestion path as Stripe's webhooks | PASS |
| VIII. Measured performance | The 60-second charge SLO and the request budget are measured in the nightly Stripe TEST run, with the run named | PASS |
| IX. Spec first; done = spec + docs + tests | Conformance nightly; Stripe-signed fixtures; known-dirty mirror control; tests on real Postgres plus Stripe TEST | PASS |
| X. Self-hostable; compliant by default | `stripe_direct` is the lightest funds flow (no held money) and prints its note; Stripe keys and the operator entity are required only when `rail-stripe` is enabled; self-hosters without Stripe run the fake rail | PASS |
| XI. Honesty in the artefact | The ACH 1099-K coverage stays **[unverified]** and drives the per-payee statement; the pricing fixture is dated; the Watchman requirement is stated | PASS |

**Post-design re-check**: PASS. The trait additions keep provider-neutral names; the
dispute-evidence default (stage, never auto-submit) keeps Ever from acting as the merchant.

## Project Structure

### Documentation (this feature)

```text
specs/005-stripe-rail/
├── spec.md                  # the feature specification
├── plan.md                  # this file
├── research.md              # decisions R1–R10
├── data-model.md            # what Ever stores per Stripe object; state machines
├── quickstart.md            # run against Stripe TEST
└── contracts/
    ├── stripe-mapping.md    # Ever ↔ Stripe objects, calls, headers, events, idempotency keys
    └── pricing-fixture.md   # the dated economics fixture: path and shape
```

### Source Code (repository root)

```text
crates/contracts/rail/src/merchant.rs        # MerchantPayeeRail (+ refund_on, release_on, submit_evidence, account_standing)
crates/contracts/identity/src/lib.rs         # T1 ever-pay-identity-api: Standing, KycHandOff
crates/plugins/rail-stripe/
├── src/lib.rs                               # Plugin impl; registers the stripe_direct shape and its notes
├── src/client.rs                            # the pinned async-stripe client; Stripe-Account; idempotency headers
├── src/economics.rs                         # RailEconomics per method from the dated fixture
├── src/connect.rs                           # Standard OAuth: authorize url, token exchange, deauthorize
├── src/sources.rs                           # SetupIntent / ACH mandate on the platform customer; clone per charge
├── src/charges.rs                           # reserve_on / capture_on / charge_on / refund_on / release_on
├── src/balance.rs                           # Balance API mirror; payouts mirror
├── src/events.rs                            # verify (platform + Connect), dedupe, map → RailEvent
├── src/disputes.rs                          # evidence staging
├── src/transformers.rs                      # Ever request ↔ Stripe parameters (the transformer boundary)
├── templates/{mit-terms,ach-mandate}.v1.md  # payer terms recorded verbatim
├── fixtures/stripe-pricing-2026-10-31.json  # dated economics (FR-050)
└── tests/                                   # transformers.rs, events_replay.rs, conformance_stripe_test.rs
crates/plugins/kyc-stripe/src/lib.rs         # T4: standing from the connected account
crates/plugins/risk-basic/src/{velocity,prepaid,sanctions}.rs   # MVP fraud gates + Watchman screening
crates/worker/src/jobs/{direct_charge,mirror_check,stripe_events,page_integrity,expiring_methods}.rs
crates/api/src/routes/hooks.rs               # POST /hooks/stripe, POST /hooks/stripe/connect (IP allow-list)
crates/integration-tests/tests/              # standing_06_rail_neutrality.rs, standing_08_reconciliation.rs (Stripe cases), stripe_*.rs
tests/stripe-test/                           # nightly Stripe TEST end to end
.github/workflows/nightly.yml
docs/runbooks/money-incident.md              # the five-verb money runbook
```

**Structure Decision**: everything Stripe-specific stays in `crates/plugins/rail-stripe` (and the
thin `kyc-stripe`); the direct-pipe charge job (spec 003 builds it on the fake rail) calls the
trait, so this feature adds no Stripe code to `worker`, only job wiring and the Stripe-specific
periodic jobs that call trait methods. The hosted pages' UI is spec 006; this feature supplies their
server side (session creation, Stripe.js parameters, CSP directives, Turnstile verification).

## Complexity Tracking

No constitution violation to justify.
