# Contract: the SDK surface — `@ever-pay/sdk` and `ever-pay-client` (007)

*The MVP subset of doc 09 §2, each method mapped to its route in
[`mvp-surface.md`](../../004-api-and-developer-surface/contracts/mvp-surface.md). Doc 09 §2's methods
that have no MVP route are listed in §5 as later. Rust uses the same nouns in
snake_case (`pay.flows().set_rate(…)`). A breaking change here is a spec change.*

## 1. Construction and options

```ts
import EverPay from "@ever-pay/sdk";            // or "@ever-pay/sdk/<yyyy-mm>" pinned to an API version
const pay = new EverPay(process.env.EVER_PAY_KEY!, {
  version?: string,      // sent as Ever-Pay-Version; defaults to the version the SDK was generated for
  testClock?: string,    // "tc_…" — objects created through this client are bound to it
  apiBase?: string,      // default https://pay-api.ever.co
  maxRetries?: number,   // default 3 — on 429, 5xx, network errors; same Idempotency-Key each time
});
// every method: (params?, { idempotencyKey?, expand?, signal? }?)
```
```rust
let pay = ever_pay_client::Client::new(key)?.with_version(v).with_api_base(url);
```

## 2. Resources (MVP)

| Resource.method | Route |
|---|---|
| `pipes.create · list · retrieve · update · complianceNotes` | `POST/GET /v1/pipes` · `GET/PATCH /v1/pipes/{id}` · `GET /v1/pipes/{id}/compliance_notes` |
| `payees.create · list · retrieve · update` | `POST/GET /v1/payees` · `GET/PATCH /v1/payees/{id}` |
| `payees.standing · balance · charges · payouts · state` | `GET /v1/payees/{id}/{standing\|balance\|charges\|payouts\|state}` |
| `payees.connectSession · disconnect · portalSession · offboard` | `POST /v1/payees/{id}/connect/sessions` · `…/connect/disconnect` · `…/portal_sessions` · `…/offboard` |
| `payees.requestPayout` | `POST /v1/payees/{id}/payouts` — on `stripe_direct` always `PayoutsAreThePayeesOwnError` with the dashboard link |
| `payers.create · list · retrieve · update` | `POST/GET /v1/payers` · `GET/PATCH /v1/payers/{id}` |
| `payers.setupPaymentMethod · paymentMethods · removePaymentMethod` | `POST /v1/payers/{id}/payment_methods/setup_session` · `GET …/payment_methods` · `DELETE …/payment_methods/{pm}` |
| `payers.charges · state · portalSession · reservations · adoptReservation` | `GET …/charges` · `GET …/state` · `POST …/portal_sessions` · `GET …/reservations` · `POST …/reservations/adopt` |
| `flows.quote · open · list · retrieve` | `POST /v1/flows/quote` · `POST/GET /v1/flows` · `GET /v1/flows/{id}` |
| `flows.pause · resume · setRate · close · heartbeat` | `POST /v1/flows/{id}/{pause\|resume\|rate\|close\|heartbeat}` — idempotent by state as well as by key |
| `flows.segments · checkpoints · charges` | `GET /v1/flows/{id}/{segments\|checkpoints\|charges}` |
| `charges.list · retrieve · refund` | `GET /v1/charges` · `GET /v1/charges/{id}` · `POST /v1/charges/{id}/refund` |
| `disputes.list · retrieve · evidence` | `GET /v1/disputes` · `GET /v1/disputes/{id}` · `GET /v1/disputes/{id}/evidence` |
| `reservations.retrieve · release` | `GET /v1/reservations/{id}` · `POST /v1/reservations/{id}/release` |
| `mandates.create · list · retrieve · revoke` | `POST/GET /v1/mandates` · `GET /v1/mandates/{id}` · `POST /v1/mandates/{id}/revoke` |
| `approvals.retrieve · approve` | `GET /v1/approvals/{id}` · `POST /v1/approvals/{id}/approve` |
| `apiKeys.create · list · roll · revoke` | `POST/GET /v1/api_keys` · `POST /v1/api_keys/{id}/roll` · `DELETE /v1/api_keys/{id}` |
| `events.list · retrieve · redeliver` | `GET /v1/events` · `GET /v1/events/{id}` · `POST /v1/events/{id}/redeliver` |
| `webhookEndpoints.create · list · retrieve · update · delete · rotateSecret · deliveries` | `POST/GET /v1/webhook_endpoints` · `GET/PATCH/DELETE …/{id}` · `POST …/{id}/rotate_secret` · `GET …/{id}/deliveries` |
| `testClocks.create · retrieve · advance · delete` | `POST /v1/test_clocks` · `GET …/{id}` · `POST …/{id}/advance {to}` · `DELETE …/{id}` |
| `simulations.charge(id, "succeed"\|"fail"\|"dispute") · reservationDeclineNextCapture(id)` | `POST /v1/simulations/charges/{id}/{…}` · `POST /v1/simulations/reservations/{id}/decline_next_capture` |
| `meta.retrieve` | `GET /v1/meta` |
| `live.subscribe(topics, handler) → { close() }` | `GET /v1/live?topics=…` (SSE) via `@ever-pay/live`; the handler receives `sync` (with a local ticking accessor) and `event` messages |
| `EverPay.webhooks.verify(headers, rawBody, secret \| secret[])` | — (offline): Standard Webhooks `webhook-id/-timestamp/-signature` or `Ever-Pay-Signature: t=…,v1=…`; 5-minute tolerance; two secrets during a rotation overlap |

Lists return `{ data, hasMore, nextCursor }` and an async iterator (`for await (const f of
pay.flows.list())`). Amounts are strings; **no method or type exposes a float or a percentage**.

## 3. Typed errors (RFC 9457 `slug` → class)

| Slug (status) | Class | Extra fields |
|---|---|---|
| `idempotency_key_reused` (409) | `IdempotencyKeyReusedError` | — |
| `payee_not_connected` (409) | `PayeeNotConnectedError` | `connectUrl` |
| `payer_has_no_payment_method` (409) | `PayerHasNoPaymentMethodError` | `setupSessionUrl` |
| `flow_paused_charge_failed` (409) | `FlowPausedChargeFailedError` | `charge`, `nextActionUrl` |
| `pipe_requires_flag` (409) | `PipeRequiresFlagError` | `flag`, `note` |
| `payouts_are_the_payees_own` (409) | `PayoutsAreThePayeesOwnError` | `dashboardUrl` |
| `confirmation_required` (403) | `ConfirmationRequiredError` | `confirmationUrl`, `approval` |
| any other | `EverPayError` | `slug`, `status`, `title`, `detail`, `param`, `extra` |
| `insufficient_runway` (409, balance pipes) | `InsufficientRunwayError` | `shortfall`, `fundingInstructions` — later |

The list grows with spec 004's slugs; an unknown slug is a `EverPayError`, never a crash.

## 4. Rust client (`crates/sdk-rust`, `ever-pay-client`)

Same resources and errors (`Error::PayeeNotConnected { connect_url }` …), `async` over `reqwest`
with `rustls`, types from `ever-pay-types` (no duplicate model), the same retry policy, and
`ever_pay_client::webhooks::verify`. Consumed by Ever Now's `payments-ever-pay` plugin (spec 008).

## 5. Later (not in the MVP surface)

`payees.statements`, `payees.receipts`, `flows.receipts`, `receipts.*`, `agents.*` (statements
in the MVP are a period view); `flows.reportIntervals` (no route in the pinned
surface yet — spec 002 US5's reported intervals); `refunds.retrieve` (refunds are `charge` rows of
kind `refund`); `payers.offboard`; `simulations.funding`, `simulations.payout` and every balance-pipe
method of doc 09 §2; Python, Go and `ever-pay-mock`.
