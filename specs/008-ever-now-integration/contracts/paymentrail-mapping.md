# Contract: Ever Now's payment contract → Ever Pay (spec 008 FR-083)

*The table `payments-ever-pay` (in `ever-co/now`) implements and `examples/ever-now-rail/` tests. Ever
Now names are those of `ever-co/now`: `crates/contracts/payments/src/lib.rs`
(`PaymentRail`, `RailEventKind`, `RailError`), `crates/contracts/payments/src/checkout.rs`
(`CheckoutRail`, `InspectedStatus`, `NotificationKind`), `crates/core/src/ports.rs` (`MoneyCommand`),
`crates/realtime/src/public.rs` (slot events). Ever Pay routes are those of
[`../../004-api-and-developer-surface/contracts/mvp-surface.md`](../../004-api-and-developer-surface/contracts/mvp-surface.md).
Every Ever Pay `POST` carries `Idempotency-Key: now:{slot or request}:{Ever Now key}`.*

## 1. Fees, worked for the spec's slot (1 hour at $120.00)

| Leg | Source | On the flow | Exact rate | Collected |
|---|---|---|---|---|
| Slot rate (the payee's gross) | the slot's price | `rate {amount: "120.00", per: hour}` | 10/3 nanominor/ns | in the capture |
| Seller fee | 10% of the bid | `fees.application {amount: "12.00", per: hour, to: acct_<ever_now>}` — $12.00 per hour, $0.003333 per second | 1/3 | `application_fee_amount` |
| Buyer fee | 5% on top of the bid | `fees.surcharge {amount: "6.00", per: hour, to: acct_<ever_now>}` — $6.00 per hour | 1/6 | added to the capture and to `application_fee_amount` |
| Ever Pay's fee | zero for Ever products | `fees.ever` = 0 per second | 0 | — |
| Stripe's processing fee | the seller is the merchant (doc 06 §5.0, `rail_cost_payer: payee`) | `fees.rail[] {paid_by: payee}` | — | Stripe's, from the seller's balance |

For the full hour: authorization **$126.00** on the seller's account; capture **$126.00**;
`application_fee_amount` **$18.00** ($12.00 + $6.00) to Ever's platform balance, transferred each
window to Ever Now's own connected account (`MerchantPayeeRail::transfer_app_fee`, doc 06 §5.0);
the seller keeps **$108.00** less Stripe's processing fee. A slot ended at 40 min books 2,400 s:
gross $80.00, seller fee $8.00, surcharge $4.00, capture $84.00, remainder released. No surface shows
"10%" or "5%".

## 2. `PaymentRail` (money the worker asks to move)

| Ever Now method (request) | `MoneyCommand` | Ever Pay | Returns to Ever Now |
|---|---|---|---|
| `authorize(AuthorizeRequest{existing_hold: Some(r), payee: Some(p)})` | `Hold{rail_hold: Some}` | `POST /v1/payers/{pyr}/reservations/adopt {rail: "stripe", rail_ref: r.id, amount, payee}` | `RailHold{reference: RailRef("ever-pay", "rsv_…"), amount, expires_at: reservation.expires_at}` |
| `authorize(AuthorizeRequest{existing_hold: None, payee: Some(p)})` | `Hold{rail_hold: None}` | `POST /v1/flows {payer, payee, pipe, rate, starts_at, ends_at, cap, fees, reference: slot}` (scheduled); the reserve cadence authorizes the slot's block | `RailHold{reference: "rsv_…" from `next_charge.reservation`, expires_at}`; `Retryable` until the reservation is `authorized` |
| `authorize(…, payee: None)` | — | — | `RailError::Permanent{"a direct charge needs the payee"}` |
| `release(ReleaseRequest{hold})` | `ReleaseHold` | `POST /v1/reservations/{rsv}/release`; the scheduled flow is closed at zero | `Ok(())`; idempotent |
| `capture(CaptureRequest{hold: Some(rsv), amount})` | `Capture` | at slot end only: `POST /v1/flows/{id}/close` (capture = accrued ≤ `amount`); then `GET /v1/flows/{id}/charges` | `Retryable` until the capture charge is `succeeded`, then `RailCapture{reference: "chg_…", amount: charge.amount}` — may be less than requested |
| `capture(CaptureRequest{hold: None, existing: Some(r)})` (buy-now through checkout) | `Capture{rail_ref}` | adopt `r` as above, then the same close-and-capture at slot end | as above |
| `refund(RefundRequest{capture, amount})` | `Refund` | `POST /v1/charges/{chg}/refund {amount}` (on the seller's account; reverses the application fee) | `RailRefund{reference: "rf_…", status: Pending}`; settled/failed later by event |
| `transfer(TransferRequest)` | `Transfer` | **none on a direct pipe**: the capture already landed in the seller's account | `RailTransfer{reference: the capture's "chg_…", amount}` — a no-op that names the capture (R9) |
| `payout(PayoutRequest)` | `Payout` | none: the seller's own Stripe schedule; mirrored by `GET /v1/payees/{pye}/payouts` | `RailPayout{reference: the mirrored payout "po_…" covering the amount}`, or `Retryable` until Stripe reports one |
| — | `Settle` | none: Ever Pay's checkpoint already booked gross, application fee and surcharge legs | Ever Now records the checkpoint ids (R9) |
| — | `SettlePlatform` (activation, rank claim) | out of scope: Ever Now's own ledger and its `payments-stripe` path (doc 13 §2) | — |
| `RailOutcomes` | — | not implemented: events arrive by webhook (below) | — |

## 3. `CheckoutRail` (the buyer's and seller's own interactions)

| Ever Now method | Ever Pay | Notes |
|---|---|---|
| `prepare_intent(PrepareIntent{capture: Deferred, save_instrument: true})` | `POST /v1/payers/{pyr}/payment_methods/setup_session` → `GET /v1/sessions/{cs}` | `PreparedIntent{reference: "cs_…", browser_credential: stripe.client_secret, browser_key: stripe.publishable_key}`; no money is held at checkout — the hold is the flow's reservation |
| `prepare_hosted(PrepareHosted)` | the same session's hosted page `url` (`/p/save-method/{cs}`) | `HostedSession{reference: "cs_…", url, expires_at}` |
| `inspect(reference)` | `cs_…` → `GET /v1/sessions/{cs}`; `rsv_…` → `GET /v1/reservations/{id}`; `chg_…` → `GET /v1/charges/{id}` | `open`→`AwaitingPayer`; session `complete` without a reservation → `Processing`; reservation `authorized`→`Held`; capture `succeeded`→`Captured`; `released`/`expired`→`Cancelled`; anything else → `Failed{reason: "unmapped:…"}` (parked, never guessed) |
| `void(reference)` | `rsv_…` → `POST /v1/reservations/{id}/release`; `cs_…` → let it expire | `Voided`, or `Refused{status}` when captured |
| `verify_notification(entity, audience, headers, body, now)` | Ever Pay's webhook (Standard Webhooks `webhook-id/-timestamp/-signature`, 5-minute tolerance) | audience `Platform` = charge, reservation, dispute events; `Payees` = `payee.*` |
| `onboard_payee(OnboardPayee)` | `POST /v1/payees` (once) → `POST /v1/payees/{pye}/connect/sessions {return_url}` | `OnboardingLink{position: RailRef("ever-pay", "pye_…"), url: Stripe's Standard OAuth url}`; Express onboarding is not used |
| `payee_standing(position)` | `GET /v1/payees/{pye}/standing` | `can_receive` → `can_receive: true`; `needs_connect`/`needs_attention{url}` → `outstanding: [url]`; `restricted{reason}` → `blocked_reason` |

## 4. Ever Pay events → Ever Now facts

| Ever Pay event | Ever Now `NotificationKind` / `RailEventKind` |
|---|---|
| `reservation.created`, `reservation.adopted`, `charge.authorized` | `HoldPlaced` |
| `charge.captured` | `CaptureSucceeded` |
| `charge.failed`, `reservation.declined` | `PaymentFailed` (the flow pauses at once, `charge_failed`) |
| `reservation.released`, `reservation.expired` | `Cancelled` / `HoldExpired` |
| `charge.refunded` | `Refund(RefundSettled)`; a refund the rail rejects shows on the refund charge (`kind: refund`, `status: failed`, `failure.code`) → `Refund(RefundFailed{reason})` |
| `dispute.opened` / `dispute.won` / `dispute.lost` | `Dispute(DisputeOpened{amount})` / `Dispute(DisputeClosed{upheld: false})` / `Dispute(DisputeClosed{upheld: true})` |
| `payee.connected`, `payee.disconnected`, `payee.standing_changed` | `PayeeUpdated` |
| `payee.balance_updated` with a new mirrored payout | `Payout(PayoutSettled)` (the seller's own Stripe payout) |
| anything else | `Unhandled(type)` — recorded, answered, never retried |

## 5. Ever Now slot events → flow actions

| Ever Now event (`crates/realtime/src/public.rs`) | Ever Pay |
|---|---|
| `time.slot_won` | `POST /v1/flows` (scheduled; `starts_at` = slot start, `ends_at` = slot end, `cap` = rate × length, `time_source: {kind: clock}`, fees as §1) |
| `time.slot_started` | `GET /v1/flows/{id}`; resume if not active |
| `time.slot_ended` | `POST /v1/flows/{id}/close` |
| `time.slot_cancelled` | `POST /v1/reservations/{id}/release`; close at zero |

Refusals Ever Now must render (doc 08 §3.1): `409 payee_not_connected` (connect url → the reconnect
prompt), `409 payer_has_no_payment_method` (setup-session url), `409 flow_paused_charge_failed`
(next-action url).
