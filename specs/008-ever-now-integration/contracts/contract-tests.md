# Contract: what `examples/ever-now-rail/` asserts (spec 008 FR-081)

*The executable half of [paymentrail-mapping.md](paymentrail-mapping.md). A standalone crate
(`examples/ever-now-rail/Cargo.toml` with its own `[workspace]`) that drives a running Ever Pay through
`ever-pay-client` exactly as `payments-ever-pay` will, and fails if Ever Pay's behaviour drifts from
what Ever Now relies on. Configuration: `EVER_PAY_API_URL`, `EVER_PAY_KEY` (a test secret key for a
platform account named "Ever Now"), `EVER_PAY_RAIL=fake|stripe` (fake in CI on every PR; Stripe TEST
nightly). Every test opens its own payer, payee and test clock; nothing depends on order.*

| Id | Test file | Given / when | Then (asserted) | Spec |
|---|---|---|---|---|
| CT-01 | `tests/slot_streams.rs` | a connected seller, a buyer with a saved card, a 1-hour $120/h slot sold with the seller fee $12.00/h and the surcharge $6.00/h; the test clock advances through the slot | one reservation of $126.00 on the seller's account; at slot end one capture of $126.00 with `application_fee` $18.00; the final checkpoint's gross is $120.00, application $12.00, surcharge $6.00, Ever $0.00; the remainder released; `fees.*` carry `per_second`/`per_hour` and no percentage field | US1 AS-1–AS-3; FR-083 |
| CT-02 | `tests/slot_streams.rs` | the same slot ended at 40 min | capture $84.00, `application_fee` $12.00; the rest of the $126.00 released; `flow.closed` fired once | US1 AS-2 |
| CT-03 | `tests/adoption.rs` | an authorization already made on the seller's connected account (fake: scripted; Stripe TEST: a manual-capture PaymentIntent created with the platform key and `Stripe-Account`) adopted by reference, then the slot's flow opens | the flow's first block is that reservation (`adopted_from` = the reference, `consumed_by_flow_id` set); no second authorization exists on the card; the adopted `expires_at` is the rail's | FR-082; US1 AS-1 |
| CT-04 | `tests/adoption.rs` | adopt with an `amount` different from what is held, or a reference on another payee's account | `409` problem (`reservation_amount_mismatch` / `reservation_not_on_payee`) and nothing recorded (known-dirty control) | FR-082 |
| CT-05 | `tests/horizon.rs` | a slot sold 6 days ahead on a Visa test card | no authorization is held past the rail's horizon (4 d 18 h, doc 11 C38): the block is authorized at slot start on the saved card; a slot sold 2 h ahead is authorized at sale | edge "authorization would expire"; R5 |
| CT-06 | `tests/cancel.rs` | a slot cancelled before start | the reservation released, the flow closed at zero, no charge with `kind: capture` exists | edge "slot cancelled" |
| CT-07 | `tests/disconnect.rs` | the seller disconnects with a sold slot pending | opening that slot's flow answers `409 payee_not_connected` with the connect url; a running flow pauses with `payee_unavailable` | edge "seller disconnects" |
| CT-08 | `tests/dispute.rs` | a test dispute on a captured slot charge | `dispute.opened` fires; `GET /v1/disputes/{id}/evidence` exports the flow's segments and the mandate text; no ledger row debits an Ever account | edge "dispute after the slot" |
| CT-09 | `tests/refund.rs` | a refund of half a captured slot | `POST /v1/charges/{id}/refund` issues it on the seller's account and reverses the application fee pro rata; `charge.refunded` fires | FR-083 `Refund*` |
| CT-10 | `tests/idempotency.rs` | every `POST` above replayed with the same `Idempotency-Key`; then with a changed body | the stored response; then `409 idempotency_key_reused` | FR-083; standing test 5 |
| CT-11 | `tests/payout_mirror.rs` | Stripe TEST only: the seller's own payout runs | `GET /v1/payees/{id}/payouts` lists it read-only; `POST /v1/payees/{id}/payouts` answers `409 payouts_are_the_payees_own` | US2 ("payout" means the seller's own) |
| CT-12 | `tests/no_minimum.rs` | a 15-minute slot at $20/h (Ever Now's $5 minimum sale) | one authorization of $5.25 and one capture; Ever Pay applies no minimum sale of its own | edge "$5 minimum and 15-minute blocks" |

A run prints the Ever Pay version (`GET /v1/meta`) and the rail it ran on, so an Ever Now pull
request can cite the pair it passed against.
