---
title: SDKs
description: "@ever-pay/sdk for TypeScript and ever-pay-client for Rust: the same nouns, idempotency keys, typed errors, pagination, the live stream, the ticker and webhook verification."
---

# SDKs

Both SDKs are written against API version `2026-10-31`, send it as `Ever-Pay-Version`, put an
`Idempotency-Key` on every `POST` (generated unless you pass one) and **retry `429`, `5xx` and
connection failures with the same key**. Amounts are strings; neither SDK has a float or a
percentage anywhere.

## TypeScript — `@ever-pay/sdk`

ESM, zero runtime dependencies (`fetch` and the Web Cryptography API), Node 20+, browsers, Workers.

```ts
import EverPay, { ConfirmationRequiredError, PayeeNotConnectedError } from "@ever-pay/sdk";

const pay = new EverPay(process.env.EVER_PAY_KEY!, {
  baseUrl: "https://pay-api.ever.co", // or EVER_PAY_URL
  maxRetries: 2,
});
```

| Resource | Methods |
|---|---|
| `pay.pipes` | `create` `retrieve` `list` `update` `complianceNotes` `preview` |
| `pay.payees` | `create` `retrieve` `list` `update` `standing` `balance` `charges` `payouts` `state` `connectSession` `disconnect` `portalSession` `offboard` |
| `pay.payers` | `create` `retrieve` `list` `update` `setupPaymentMethod` `paymentMethods` `removePaymentMethod` `charges` `state` `portalSession` `offboard` `adoptReservation` `reservations` |
| `pay.sessions` | `retrieve` `complete` (the hosted pages; the session id is the bearer) |
| `pay.flows` | `quote` `open` `retrieve` `list` `pause` `resume` `setRate` `close` `heartbeat` `segments` `checkpoints` `charges` |
| `pay.charges` | `retrieve` `list` `refund` |
| `pay.disputes` | `retrieve` `list` `evidence` |
| `pay.reservations` | `retrieve` `release` `list` `adopt` |
| `pay.mandates`, `pay.approvals` | `create` `retrieve` `list` `revoke`; `retrieve` `approve` |
| `pay.apiKeys` | `create` `list` `roll` `revoke` |
| `pay.events`, `pay.webhookEndpoints` | `list` `retrieve` `redeliver`; `create` `retrieve` `list` `update` `delete` `rotateSecret` `deliveries` |
| `pay.testClocks`, `pay.simulations` | `create` `retrieve` `advance` `delete`; `charge` `declineNextCapture` |
| `pay.meta`, `pay.live` | `retrieve`; `subscribe` |
| `EverPay.webhooks` | `verify(body, headers, secret)` `sign(body, secret, {id})` |

Every method takes request options last: `{ idempotencyKey, approvalToken, signal, headers }`.

**Errors** are `EverPayError` with `status`, `slug`, `detail`, `param` and the whole `problem`;
subclasses say what fixes it: `PayeeNotConnectedError.connectSessionUrl`,
`PayerHasNoPaymentMethodError.setupSessionUrl`, `FlowPausedChargeFailedError.nextActionUrl`,
`ConfirmationRequiredError.approval` / `.confirmationUrl`, `PipeRequiresFlagError.flag`,
`RateLimitError.retryAfter`, plus `InvalidRequestError`, `AuthenticationError`, `PermissionError`,
`NotFoundError`, `ConflictError`, `IdempotencyKeyReusedError`, `ApiError`, `ConnectionError`.

**Lists** are awaitable for the first page and async-iterable over every item:

```ts
const page = await pay.flows.list({ status: "active", limit: 50 });   // { data, has_more, next_cursor }
for await (const flow of pay.flows.list({ payer: "pyr_…" })) { … }    // every page, by cursor
```

**Fees** are typed `{ per_second, per_hour, currency, rate_exact }`. **The ticker**:
`earnedNano(sync, now)`, `earnedMinor`, `earnedAmount`, `formatEarned` — exact BigInt, rounded
down, clamped at `stops_at` ([Live stream and ticker](./live.md)).

## Rust — `ever-pay-client`

Async `reqwest` with rustls; serde types matching the API, each object keeping members it does not
name in `extra` so a newer server never breaks an older client.

```rust
use ever_pay_client::{Client, OpenFlow, RateInput, RequestOptions};

let pay = Client::new(std::env::var("EVER_PAY_KEY")?, "https://pay-api.ever.co")?;
let flow = pay.flows()
    .open(&OpenFlow::new("pyr_…", "pye_…", RateInput::per_hour("120.00", "USD")), &RequestOptions::key("contract-42"))
    .await?;
match pay.flows().pause(&flow.id, &RequestOptions::default()).await {
    Ok(f) => println!("{} {}", f.id, f.status),
    Err(e) if e.slug() == "flow_paused_charge_failed" => { /* e.problem() says what fixes it */ }
    Err(e) => return Err(e.into()),
}
```

Resources: `pipes()`, `payees()`, `payers()`, `sessions()`, `flows()`, `charges()`, `disputes()`,
`reservations()`, `mandates()`, `api_keys()`, `events()`, `webhook_endpoints()`, `test_clocks()`;
`client.live(&["account"], None)` opens the stream; `request_value` reaches any route.
`ever_pay_client::webhooks::{verify, verify_at, sign}` and `ever_pay_client::ticker::earned_nano`
are the same algorithms as the TypeScript SDK, tested against the same vectors.

## Other languages

Python and Go SDKs and an offline mock server are not available yet. Any HTTP client works against the
conventions on the [Overview](./index.md) and the committed OpenAPI document
([API reference](pathname:///docs/api/)).
