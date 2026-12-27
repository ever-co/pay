# Feature Specification: 008 — Ever Now integration on `stripe_direct`

**Feature Branch**: `008-ever-now-integration` (in this repo: the example and the contract tests; in
`ever-co/now`: the `payments-ever-pay` plugin) · **Status**: built

**Input**: `docs/13-ever-family-integration.md` §2; Ever Now's `ever-now-payments-api`
(`PaymentRail`, `CheckoutRail`) and `MoneyCommand`.

## Why
Ever Now's north star is a pipe through which money flows while time ticks. Building the meter inside
Ever Now and again in Ever Pay would be the same engine twice. This
spec makes Ever Now the first consumer: the seller connects their own Stripe account through Ever
Pay, the buyer saves a card once, a sold slot becomes a flow on the `stripe_direct` pipe, and Ever
Now's fee is the application fee.

## User Scenarios & Testing

### User Story 1 — A won slot streams to the seller (P1)
**Acceptance**:
1. Given a seller connected to their own Stripe Standard account through `<ever-pay-connect>` and a
   buyer with a saved card, when a 1-hour slot at $120 starts, then an Ever Pay flow opens (payer =
   buyer, payee = seller, rate $120/h, `cap` $120, `ends_at` = slot end, `time_source: clock`, pipe
   `stripe_direct`) and the flow's `reserve` cadence authorizes the slot's block on the seller's
   account; where Ever Now already authorized at checkout **on the seller's connected account**, the
   reservation **adopts** that authorization by reference (Ever Now's `Hold { rail_hold }` pattern).
2. When the slot is paused/resumed/ended by Ever Now, the flow follows; at slot end the final
   checkpoint equals the accrued amount, the block is captured for it with the application fee, the
   remainder released.
3. Ever Now's **seller fee (10%)** is the flow's application fee stated **as a rate** ($12.00/h on a
   $120/h slot, shown per second and per hour, never as a percentage) and collected on the capture;
   Ever Now's **buyer fee (5%)** is a **payer-surcharge leg**: a second rate on the same flow, charged
   to the buyer on top of the slot rate and booked to Ever Now's fee account, so the buyer's next
   charge is `rate + surcharge` × seconds (doc 04 §3.4, doc 07 §1). Ever Pay's own fee is zero for
   Ever products.

### User Story 2 — Ever Now's existing `PaymentRail` keeps working (P1)
**Acceptance**: `payments-ever-pay` implements `ever-now-payments-api::PaymentRail` and
`CheckoutRail` by calling Ever Pay; Ever Now's existing E2E money suites (claim → rank; bid → outbid →
refund; buy-now → win → payout) pass with the new plugin selected in the composition root and with
`payments-stripe` still selectable (gated, never removed). "Payout" in the
suites means the seller's own Stripe payout, mirrored.

### User Story 3 — Live meter from Ever Pay's sync (P2)
**Acceptance**: Ever Now's meter island ticks from Ever Pay's `sync` (same arithmetic; clamps to
`stops_at`; rounds down), buyer-side summarised, seller-side prominent.

### Edge cases
A slot cancelled before start (reservation released, flow closed at zero); a checkout authorization
that would expire before the slot starts (authorizations last about 5–7 days: the reserve cadence
re-authorizes on the saved card at slot start); a dispute on the buyer's card after the slot (the
seller is merchant of record on their own account; Ever Pay exports the evidence pack; Ever Now's
own payment-protection terms decide the rest); a seller who disconnects Stripe with sold slots
pending (flows refuse to open; Ever Now shows the reconnect prompt); Ever Now's `$5` minimum sale
and 15-minute blocks unaffected (they are Ever Now rules; Ever Pay has no minimum sale — a window
below the rail's minimum rolls to the next charge).

## Functional Requirements
- FR-080 In `ever-co/now`: `crates/plugins/payments-ever-pay` behind the existing contracts; config
  `EVER_NOW_PAYMENTS_PROVIDER=ever-pay`; the Stripe plugin remains, gated.
- FR-081 In this repo: `examples/ever-now-rail/` — the contract tests Ever Now's plugin must pass,
  runnable against the fake rail and against Stripe TEST.
- FR-082 Reservation adoption by rail reference (`POST /v1/payers/{id}/reservations/adopt`) for an
  authorization already made on the seller's connected account, test-mode and Stripe TEST; the
  `adopt_reservation` method on the `FundingRail` contract.
- FR-083 Mapping of Ever Now `MoneyCommand`s to Ever Pay actions documented and tested:
  `Hold`→adopt reservation (or the reserve cadence's own authorization), `Capture`→capture at close,
  `Settle`→checkpoint fee legs (the seller fee as the application-fee rate; **the buyer fee as the
  payer-surcharge leg**), `Transfer`→(none on a direct pipe: the capture lands in the seller's
  account), `Payout`→the seller's own Stripe payout, mirrored, `Refund*`→refund of the charge.
- FR-084 Ever Now calls the API and does not embed the engine (research.md R1).

## Plugin surface
Ever Now T4 plugin; Ever Pay public API only (no private seam).

## Out of scope
Ever Ops and Ever One (later; Ever Ops agents and Ever One compute may also use the `polar_usage`
pipe, spec 013); migrating Ever Now's rank-revenue ledger.
