---
title: Ever Now on Ever Pay
description: How Ever Now's sold slots become flows on stripe_direct — the seller's own Stripe account, the buyer's saved card, the seller fee and buyer fee as rates, and the contract tests.
---

# Ever Now on Ever Pay

Ever Now sells time in slots. On Ever Pay a won slot is a **flow**: payer = the buyer, payee = the
seller, on the `stripe_direct` pipe, through Ever Now's `payments-ever-pay` plugin calling the public
API (no private seam).

## The mapping

| Ever Now | Ever Pay |
|---|---|
| Seller onboarding | `POST /v1/payees` + a connect session: the seller connects **their own** Stripe account |
| Buyer card | `POST /v1/payers` + a setup session: the buyer saves a card once |
| A sold 1-hour slot at $120 | `POST /v1/flows` with `rate` $120/h, `cap` $120, `starts_at`/`ends_at` = the slot, `time_source: clock` |
| Seller fee | `fees.application`: $12.00/h on a $120/h slot — a **rate**, shown per second and per hour |
| Buyer fee | `fees.surcharge`: $6.00/h — a second rate charged to the buyer on top of the slot rate |
| `Hold` | the flow's own card authorization, or `POST /v1/payers/{id}/reservations/adopt` for an authorization Ever Now already made on the seller's account |
| `Capture` | `POST /v1/flows/{id}/close` — the final checkpoint; the block captured for exactly what accrued |
| `Settle` | the checkpoint's fee legs: application (seller fee) and surcharge (buyer fee) |
| `Transfer` | nothing: the capture lands in the seller's own account |
| `Payout` | the seller's own Stripe payout schedule, mirrored read-only |
| `Refund*` | `POST /v1/charges/{id}/refund` |

The buyer's next charge is `(rate + surcharge) × seconds`; on a 30-minute slot that ended early,
that is one capture of $63.00 ($60.00 of time and $3.00 surcharge), with the checkpoint booking the
$6.00 seller fee and the $3.00 buyer fee as their own legs.

## Edge cases

- **A slot cancelled before it starts:** close the scheduled flow; it closes at zero and nothing is
  captured.
- **A seller who disconnects Stripe:** new flows are refused with `409 payee_not_connected` and the
  route that reconnects them; Ever Now shows the reconnect prompt.
- **A dispute after the slot:** the seller is merchant of record on their own account; Ever Pay
  exports the evidence pack, Ever Now's own payment-protection terms decide the rest.
- **Payouts:** `POST /v1/payees/{id}/payouts` answers `409 payouts_are_the_payees_own` with the
  seller's dashboard link: on a direct pipe the seller's own schedule pays them.

## The contract tests

`examples/ever-now-rail` holds the calls the plugin makes (`src/rail.ts`) and the tests it must
pass, runnable against the fake rail with `EVER_PAY_URL` and `EVER_PAY_KEY`: connect the seller,
save the buyer's card, quote the fees as rates, a scheduled slot on a test clock through to its
capture with both fee legs, the refund, a cancelled slot, the payouts answer and a disconnected
seller.

## The meter

Ever Now's meter ticks from Ever Pay's `sync` with the same arithmetic as every Ever Pay ticker —
rounded down, clamped at `stops_at` ([Live stream and ticker](./live.md)); the Rust plugin uses
`ever_pay_client::ticker::earned_nano`.
