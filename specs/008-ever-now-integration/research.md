# Research: 008 — Ever Now integration on `stripe_direct`

*The decisions behind [plan.md](plan.md): what was chosen, why, and what was rejected. Evidence:
`docs/13-ever-family-integration.md` §2, `docs/06-rails-and-connectors.md` §1, §3.1, §5.0, doc 11 C38,
and the code of `ever-co/now` (paths below).*

## R1. Ever Now calls the API; it does not embed the engine (FR-084)

- **Decision**: `payments-ever-pay` is an HTTP client of Ever Pay's public API through
  `ever-pay-client`; Ever Now links no Ever Pay crate beyond the client and its wire types.
- **Rationale**: the API serves Ever Now and Ever Ops, and the engine is embedded only for Ever One if
  latency demands (doc 13 §2); spec Plugin surface ("Ever Pay public API only — no private seam");
  constitution VII (a capability Ever Now needs is a capability every integrator gets).
- **Alternatives considered**: embedding `ever-pay-engine` and `ever-pay-ledger` in Ever Now (rejected:
  two ledgers for one money, two deploy trains, and the engine's jobs would run in Ever Now's worker);
  a private gRPC seam (rejected: constitution VII).

## R2. Implement Ever Now's existing contract, and drive time from its slot events

- **Decision**: the plugin provides Ever Now's `payments` service — `PaymentRail` (`authorize`,
  `capture`, `release`, `refund`, `transfer`, `payout`) and `CheckoutRail` (`prepare_intent`,
  `prepare_hosted`, `inspect`, `void`, `verify_notification`, `onboard_payee`, `payee_standing`) from
  `ever-co/now` `crates/contracts/payments/src/{lib,checkout}.rs` — and subscribes to the slot
  lifecycle events Ever Now already emits (`time.slot_won`, `time.slot_started`, `time.slot_ended`,
  `time.slot_cancelled`, `ever-co/now` `crates/realtime/src/public.rs`) to open, follow and close the
  slot's flow.
- **Rationale**: doc 13 §2 (a `payments-ever-pay` plugin implements the existing `PaymentRail`; slots
  become flows); spec FR-080 ("behind the existing contracts"); `PaymentRail` has no pause, resume or
  close, so the time seam must come from somewhere, and Ever Now's slot events are the facts it
  already publishes after commit.
- **Alternatives considered**: a new Ever Now `MeteringRail` contract (rejected: doc 13 §2 says
  the metering engine is "not built in Ever Now"; a contract with one implementation is a seam
  without a second side); calling Ever Pay from the auction plugin directly (rejected: constitution I —
  the auction plugin would depend on a rail).

## R3. Ever Now's fees as rates; Ever Pay's own fee zero

- **Decision**: seller fee (10%) → `fees.application = {amount: rate × 0.10, per: hour, to:
  <Ever Now's account>}` on the flow — $12.00/h on a $120/h slot (`rate_exact` 1/3 nanominor/ns);
  buyer fee (5%) → `fees.surcharge = {amount: rate × 0.05, per: hour, to: <Ever Now's account>}` —
  $6.00/h (`rate_exact` 1/6); Ever's fee rate is 0 on Ever products. The capture on the seller's
  account is `(rate + surcharge) × seconds` with `application_fee_amount` = the application leg + the
  surcharge leg. Shown per second and per hour; the 10% and 5% appear only as the cited source.
- **Rationale**: doc 13 §2 (the fees row); doc 04 §3.4 ("Payer-side surcharge leg … a separate leg to
  `fees:app:{account}`, never part of the payee's gross … runway, `t_exhaust` and the direct pipe's
  block size are computed on that total outflow"); doc 07 §1 (runway on total outflow); fees are rates
  per second, never a percentage; the mvp-surface Flow carries `fees.surcharge{…, to}`.
- **Alternatives considered**: one combined 15% application fee (rejected: the buyer would pay
  nothing extra and the seller would carry both fees); grossing up the rate by 5% on
  Ever Now's side (rejected: the payee's gross would include Ever Now's revenue, breaking "never part of
  the payee's gross").
- **Rounding**: with Ever's fee at zero, the plug of doc 04 §3.4 is only sub-cent dust; on an Ever
  product the plug is booked to the application-fee leg, so the seller nets
  `floor(gross × 0.90)` and the seller fee rounds up, as Ever Now's `apps/web/e2e/money-path.spec.ts`
  asserts ("a fractional-cent bid rounds both fees UP"). The surcharge leg is a payer-side amount and
  is floored with its residue carried, so the buyer is never charged a cent that has not accrued; the
  provider-parameterised twin of that test asserts this one difference (R9).

## R4. Adopt an existing authorization by reference

- **Decision**: `POST /v1/payers/{id}/reservations/adopt {rail, rail_ref, amount, payee}` retrieves the
  authorization on the payee's account, verifies it is held for `amount` in the flow's currency, keeps
  **its** expiry, and records `adopted_from`; the next flow opened for that payer–payee pair on
  `stripe_direct` consumes it as its first block. The rail method is
  `MerchantPayeeRail::adopt_reservation_on(payee, req)` beside FR-082's `FundingRail::adopt_reservation`
  (balance pipes).
- **Rationale**: Ever Now already adopts by reference — `MoneyCommand::Hold { rail_hold }` and
  `AuthorizeRequest.existing_hold` ("the rail retrieves it, verifies that it is held for this amount,
  and answers with it", `crates/contracts/payments/src/lib.rs`); doc 06 §1 defines
  `adopt_reservation` with "the adopted hold keeps ITS expiry"; the direct pipe's charge job holds a
  `MerchantPayeeRail`, not a `FundingRail` (doc 06 §1.1).
- **Alternatives considered**: always cancel the checkout hold and re-authorize (rejected: two
  authorizations stacked on one card for one purchase — doc 11 C38); adopt on `FundingRail` only
  (rejected: the direct-pipe job would need a second trait object for one call).

## R5. The authorization horizon is a returned fact: 4 d 18 h on Visa MIT

- **Decision**: the reserve cadence re-authorizes before the adopted or block authorization's
  `expires_at` with the grace of doc 06 §3.1 (`max(10 min, 5% of the horizon)`); a slot that starts
  after the horizon gets a fresh authorization on the saved card at slot start. Code reads the horizon
  from `economics(method).authorization_horizon` and the reservation's `expires_at`, never from the
  spec's "about 5–7 days".
- **Rationale**: doc 11 C38 and doc 06 §3.1 ("Visa MIT 4 d 18 h; others 7 days");
  `RailHold.expires_at` in Ever Now is likewise "a returned fact, never an assumption".
- **Alternatives considered**: a fixed 7-day horizon (rejected: wrong for Visa MIT by 2 d 6 h).

## R6. The block is the slot

- **Decision**: for a flow with `cap` and `ends_at` (a sold slot), the reserve block is the whole slot
  (`ends_at − starts_at`), bounded by the authorization horizon and by the rail's floor: one
  authorization of `(rate + surcharge) × slot length`, one capture at slot end, the remainder released.
- **Rationale**: spec US1 AS-1 ("authorizes the slot's block") and AS-2 ("at slot end … the block is
  captured … the remainder released"); Ever Now's 15-minute blocks and $5 minimum give at least $5.25 per authorization with the surcharge — above Stripe's 50-minor
  `min_amount` (doc 06 §1).
- **Alternatives considered**: the pipe's default 1-hour block (rejected: a 4-hour slot would make four
  authorizations where Ever Now's buyer expects one hold for the slot).

## R7. How Ever Now gets Ever Pay's code without a publish

- **Decision**: `ever-pay-client` as a Cargo git dependency on `ever-co/pay` pinned by `rev`, and
  `@ever-pay/live` as a pnpm git dependency pinned to the same revision.
- **Rationale**: no package has to be published first (publishing is a maintainer step); a pinned
  revision makes the contract tests and the plugin move together.
- **Alternatives considered**: waiting for a crates.io / npm release (rejected: ties the two
  repositories' work to a publish); vendoring the source (rejected: drift).

## R8. Cut-over: one provider per deployment

- **Decision**: Ever Now's composition root selects one `payments` provider per deployment
  (`EVER_NOW_PAYMENTS_PROVIDER=stripe|ever-pay|fake`); with `ever-pay`, sellers connect their own Standard
  account through Ever Pay (a seller without one gets `409 payee_not_connected` with the connect url,
  shown as the reconnect prompt); money already on Ever Now's Express accounts is drained by the
  existing payout ladder of `payments-stripe`, which stays compiled; Stripe's processing fee is the
  seller's on `stripe_direct` (`rail_cost_payer: payee`) and shown as a separate line.
- **Rationale**: spec US2 (`payments-stripe` "gated, never removed"); doc 06
  §5.0 (Standard accounts: the payee is the merchant and bears the processing fee by default).
- **Alternatives considered**: per-seller provider choice (rejected: two money paths per
  sale in one deployment); migrating Express accounts to Standard (not possible — an Express account
  belongs to Ever Now's platform).

## R9. Ever Now's ledger stops booking slot money

- **Decision**: with `ever-pay` selected, slot money is booked only in Ever Pay's ledger; Ever Now's
  `Settle`, `Transfer` and `Payout` for slots become no-ops that record Ever Pay's charge and
  checkpoint references; Ever Now's own ledger keeps rank revenue and account activation
  (`SettlePlatform`) until migration (doc 13 §2). The money suites gain a provider-parameterised
  twin that asserts the same money facts from Ever Pay's records.
- **Rationale**: one money, one ledger (constitution III); doc 13 §2 row `ever-now-ledger`.
- **Alternatives considered**: dual booking in both ledgers (rejected: two sources of truth to
  reconcile, for no gain).
