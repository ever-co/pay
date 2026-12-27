# Implementation Plan: 008 — Ever Now integration on `stripe_direct`

**Branch**: `008-ever-now-integration` (the Ever Now half lives in `ever-co/now`) | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/008-ever-now-integration/spec.md`.

## Summary

Make Ever Now the first consumer of Ever Pay without a second meter. In this repository: the
contract tests Ever Now's plugin must pass (`examples/ever-now-rail/`, fake rail and Stripe TEST),
reservation adoption by rail reference (`POST /v1/payers/{id}/reservations/adopt` and the rail
contract's adopt method), and the payer-surcharge fee leg that carries Ever Now's buyer fee. In
`ever-co/now`: a `payments-ever-pay` plugin that provides Ever Now's existing `payments` service —
`PaymentRail` and `CheckoutRail` from `ever-now-payments-api` — by calling Ever Pay's public API, plus
a subscriber to Ever Now's slot lifecycle events that drives the slot's flow (open at sale, follow
start/end/cancel, close at slot end); `payments-stripe` stays compiled and selectable
(`EVER_NOW_PAYMENTS_PROVIDER`). Ever Now's meter island ticks from Ever Pay's `sync`.
Fees: the seller's 10% is the application fee **as a rate** ($12.00/h on a $120/h slot), the buyer's
5% is a payer-surcharge leg ($6.00/h), Ever Pay's own fee is zero for Ever products. The approach is
"API, not embed" (R1) and "a sold slot is a flow" (doc 13 §2).

## Technical Context

**Language/Version**: Rust 1.98, edition 2024 in both repositories (shared toolchain files,
spec 001 FR-001); TypeScript with SolidJS 1.9 for the meter island in Ever Now's `apps/web`
(SolidStart 2 there — Ever Now's own stack, `apps/web/package.json`).

**Primary Dependencies**: this repo — `ever-pay-rail-api` (`crates/contracts/rail`), `ever-pay-action`,
`ever-pay-api` (axum 0.8 + utoipa 5), `ever-pay-engine` (fee split), `ever-pay-client`
(`crates/sdk-rust`, spec 007 FR-042), `rail-fake`, `rail-stripe` (async-stripe pinned behind the rail
trait). Ever Now — `ever-now-payments-api` (`crates/contracts/payments/src/{lib,checkout}.rs`),
`ever-now-core::MoneyCommand` (`crates/core/src/ports.rs`), its plugin host (`payments` service id,
`crates/contracts/payments/src/lib.rs` `SERVICE_NAME`), `ever-pay-client` as a git dependency pinned
by revision and `@ever-pay/live` (`packages/runtime/live`) the same way (R7).

**Storage**: Ever Pay's Postgres 17 holds flows, reservations, charges, checkpoints and the ledger
(specs 001–005); money columns `bigint` minor, rate numerators and residues `bigint` (doc 04 §2.4
bounds). Ever Now's Postgres holds only the plugin's mapping rows in schema `p_payments_ever_pay`
(slot ↔ flow ↔ reservation, account ↔ payer/payee) — never an amount Ever Pay owns.

**Testing**: `examples/ever-now-rail/` contract tests (standalone crate, own `[workspace]`) against a
running Ever Pay on the fake rail in CI and on Stripe TEST nightly; Ever Now's existing money
suites (`apps/web/e2e/{money-path,money-truth,outbid-rebid,payout-tiers}.spec.ts`,
`crates/integration-tests/tests/{rank_claim_money_moves,checkout_money_completion}.rs`) with the new
provider selected; the shared ticker vectors (spec 002 US7) for the meter island.

**Target Platform**: Ever Pay server (Linux containers, `docker compose up`, or Ever's hosted service);
Ever Now's own server and web.

**Project Type**: integration — a plugin in another product's workspace plus a contract-test example
and two small additions to this API.

**Performance Goals**: a slot's flow opens within the sale's own request budget (one `POST /v1/flows`
per sale); the capture at slot end within 60 s of the boundary p99 (doc 12 §7 SLO); the meter
island makes no request between syncs (spec 002 US7).

**Constraints**: Ever Pay public API only — no private seam (spec Plugin surface); rails never called
inside a transaction on either side; idempotency keys namespaced by rail (`IdempotencyKey::scoped`,
Ever Now) and by Ever Pay's `Idempotency-Key` header; no fee shown as a percentage on any surface —
the 10% and 5% are quoted only as the sources of the rates; one authorization per block, never
stacked (doc 11 C38); USD only.

**Scale/Scope**: one new Ever Now plugin (≈ 8 source files), one mapping schema, one island; in this
repo one endpoint, one contract method, one fee leg, one example crate (≈ 10 contract tests).

## Constitution Check

*GATE: checked before research and re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | Ever Now side is a T4 plugin providing the existing `payments` service; `payments-stripe` stays and is gated; this repo adds no special-case path for Ever Now | PASS |
| II. Permissive licences only | Both repos are Apache-2.0; the git dependencies are our own code; no new third-party crate | PASS |
| III. The money path is privileged | Ever Pay's engine books every checkpoint and fee leg; the surcharge is a separate leg to `fees:app:{account}`, never part of the payee's gross (doc 04 §3.4); adoption verifies the authorization's amount and keeps its expiry; nothing is advanced; Ever Now's ledger books only what Ever Pay's charge records report | PASS |
| IV. Rail-neutral by construction | Ever Now's contract keeps naming no provider; `payments-ever-pay` speaks Ever Pay's API, not Stripe's; the adopt method takes an opaque `RailRef` | PASS |
| V. Real-time; stream never a dependency | The meter island ticks from `sync`, clamps at `stops_at`, shows "as of" with the stream down; no money action over the stream | PASS |
| VI. Plain English | No crypto vocabulary; Ever Now enables only Ever Pay's Stripe rail | PASS |
| VII. Developer experience | The integration uses only documented routes of `specs/004-…/contracts/mvp-surface.md`; every Ever Now need is a public capability (the adopt route is in the pinned surface) | PASS |
| VIII. Measured performance | Latency goals above are SLOs measured on stage, not claims | PASS |
| IX. Spec first; done = spec + docs + tests | Contract tests in this repo; Ever Now's suites kept green; API-not-embed recorded (FR-084, R1) | PASS |
| X. Self-hostable; compliant by default | A self-hosted Ever Now can point `EVER_PAY_API_URL` at a self-hosted Ever Pay on the fake rail; the pipe is `stripe_direct`, the lightest shape, with its notes | PASS |
| XI. Honesty in the artefact | The suites' "payout" is the seller's own Stripe payout, mirrored (US2); the 4 d 18 h Visa horizon replaces the spec's "about 5–7 days" in code (R5) | PASS |

**Post-design re-check**: PASS. Two contract additions are recorded rather than hidden: an optional
`payee` on Ever Now's `AuthorizeRequest`/`CaptureRequest` (additive, `serde(default)` like the existing
`existing_hold`) and the adopt method on `MerchantPayeeRail` beside FR-082's `FundingRail`
method (R4). Neither changes a principle.

## Project Structure

### Documentation (this feature)

```text
specs/008-ever-now-integration/
├── spec.md
├── plan.md              # this file
├── research.md          # R1–R9
├── data-model.md        # the slot ↔ flow mapping and the fields this feature adds
├── quickstart.md        # run the contract tests and Ever Now on Ever Pay
└── contracts/
    ├── paymentrail-mapping.md   # FR-083: Ever Now PaymentRail / CheckoutRail / MoneyCommand → Ever Pay
    └── contract-tests.md        # what examples/ever-now-rail/ asserts
```

### Source Code

```text
# this repository (ever-co/pay)
crates/contracts/rail/src/lib.rs          # AdoptReservationRequest; MerchantPayeeRail::adopt_reservation_on
crates/plugins/rail-fake/src/lib.rs       # adopt on the fake merchant account
crates/plugins/rail-stripe/src/direct.rs  # adopt: retrieve the PaymentIntent on the payee's account, verify amount, keep capture_before
crates/action/src/reservations.rs         # adopt action (authorization, idempotency, effects)
crates/api/src/routes/reservations.rs     # POST /v1/payers/{id}/reservations/adopt
crates/engine/src/math/fees.rs            # payer-surcharge leg (shared with spec 002 FR-015)
crates/db/migrations/<ts>_flow_surcharge.sql
examples/ever-now-rail/                   # standalone crate: Cargo.toml, src/lib.rs, tests/*.rs, README.md

# ever-co/now (the other repository)
crates/plugins/payments-ever-pay/
├── Cargo.toml                            # ever-now-payments-api, ever-now-core, ever-pay-client (git, pinned rev)
├── src/lib.rs                            # Plugin: provides `payments`
├── src/rail.rs                           # impl PaymentRail
├── src/checkout.rs                       # impl CheckoutRail
├── src/slots.rs                          # slot lifecycle subscriber → flow actions
├── src/mapping.rs                        # p_payments_ever_pay store
├── src/config.rs                         # EVER_PAY_API_URL, EVER_PAY_KEY, pipe and fee rates
└── migrations/                           # p_payments_ever_pay schema
crates/contracts/payments/src/lib.rs      # optional `payee` on AuthorizeRequest / CaptureRequest
apps/web/src/live/meter.tsx               # the meter island
```

**Structure Decision**: the Ever Now half is a new T4 plugin in `ever-co/now` providing the existing
`payments` service, selected in Ever Now's composition root by `EVER_NOW_PAYMENTS_PROVIDER=ever-pay`
(one plugin provides `payments` per deployment). This repo carries no Ever Now code: the example crate is the executable contract.

## Complexity Tracking

No constitution violation to justify.
