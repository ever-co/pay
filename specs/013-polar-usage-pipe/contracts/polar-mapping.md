# Contract: Polar ↔ Ever Pay on the `polar_usage` pipe (013)

*Polar facts follow Polar's API documentation, Terms (2026-03-25) and Acceptable Use Policy
(2026-10-01); API base `https://api.polar.sh/v1`, sandbox
`https://sandbox-api.polar.sh/v1`, version `2026-10`. Items marked **[unverified]** were not confirmed
against Polar's API reference. Ever Pay routes and objects are those of
[`../../004-api-and-developer-surface/contracts/mvp-surface.md`](../../004-api-and-developer-surface/contracts/mvp-surface.md).*

## 1. Objects

| Polar | Ever Pay | Stored where |
|---|---|---|
| Organisation | the payee's connection (`payee.connect.provider = "polar"`, `account_id` = organisation id) | core: `polar_organization_id`; grant: `p_rail_polar.connection` (encrypted) |
| Product (recurring, subscription) + metered price | a rate the payee sells on this pipe | `p_rail_polar.price_map` |
| Meter (filter `name = "ever_pay.seconds"`, aggregation **sum** of `metadata.seconds`) | the flow's accrued seconds | `price_map.meter_ref` |
| Customer (`external_id` = `pyr_…`) | the payer at Polar | core: `pipe_party.provider_customer_ref` |
| Subscription | the payer–payee pair on the pipe; its period is Polar's billing cycle | `p_rail_polar.subscription` |
| Event (`POST /v1/events/ingest`) | one checkpoint's seconds | `p_rail_polar.usage_event` |
| Order (an invoice; paid) | *charged so far* | `p_rail_polar.order_mirror`; `flow.charged` |
| Balance / Payout | *in your Polar balance*; the payee's own withdrawals | mirror only |

## 2. Calls Ever makes (all from jobs, never inside a transaction)

| When | Call | Body / effect |
|---|---|---|
| connect | Polar's OAuth2 authorization (organisation scope) → the same callback `GET /v1/connect/callback?code=&state=` (the `state` names the `cs_` session, and so the provider) | store the organisation id and the grant; `payee.connected` |
| price mapping (payee action) | read the product and its metered price | store `price_map`; refuse a non-subscription product or a non-metered price |
| payer hand-off | create a Polar checkout session for the mapped product with `external_customer_id = pyr_…` and Ever's `return_url` **[unverified: session endpoint name]** | the payer is redirected to Polar; Ever stores nothing about the payment method |
| every checkpoint | `POST /v1/events/ingest` `{name: "ever_pay.seconds", external_customer_id: "pyr_…", external_id: "{flow}:{checkpoint}", timestamp: <through>, metadata: {seconds, flow, checkpoint}}` (batched per organisation) | response `{inserted, duplicates}` stored; a duplicate is success |
| period end − 10 min | (Ever side) checkpoint every running flow of the subscription | so the cycle's seconds arrive inside the cycle |
| balance refresh | Polar's organisation balance **[unverified under an OAuth grant]** | `provider_balance{available, pending, as_of}` or null |
| disconnect | revoke the grant | `payee.disconnected`; flows pause `payee_unavailable` |

## 3. Webhooks Polar sends (Standard Webhooks: `webhook-id`, `webhook-timestamp`, `webhook-signature`) → `POST /hooks/polar`

| Polar event | Ever Pay effect | Ever Pay event |
|---|---|---|
| `order.paid` | mirror the order; `flow.charged` steps for the pair; ledger `mirror:polar:{payee}` | `payee.balance_updated` (no `charge.*` event: Ever instructed no charge) |
| subscription created / active **[unverified names]** | store `subscription_ref`, `customer_ref`, the period | `payer.state_changed` |
| subscription canceled / revoked **[unverified names]** | pause the pair's flows (`charge_failed`, reason Polar's) | `flow.paused` |
| refund on an order **[unverified name]** | mirror it; never an Ever refund | `payee.balance_updated` |
| `customer.state_changed` | refresh the pair's standing | `payer.state_changed` |
| anything else | stored, answered 2xx, not acted on | — |

Deliveries are deduplicated by `webhook-id`; Polar retries up to 10 times with exponential backoff
and a 10-second timeout and disables an endpoint after 10 consecutive failures,
so Ever answers within 10 s and processes by job. Where Polar's API does not allow registering the
endpoint under the payee's grant, orders are polled every 15 minutes through `RailEvents::poll`.

## 4. The pipe, its settings and its notes (FR-131, FR-136)

| Setting | Value | Note shown beside it |
|---|---|---|
| `funding_shape` | `polar_usage` | "Your client buys from Polar, which resells your software or digital service and handles taxes, refunds and chargebacks. Ever Pay only measures usage and reports it to Polar; it never holds money. Polar bills your client on its billing cycle and pays you when you withdraw, after Polar's settlement delay and any reserve. This pipe is for software and digital services; Polar does not allow human services." *(spec 013 story 4, verbatim)* |
| `holding_level` | `party` | "Nothing is held by Ever: the money is Polar's to collect and yours to withdraw." |
| `funding_rail` / `payout_rail` | `polar` / `polar` | "Polar charges your client and pays you; Ever instructs no charge and no payout." |
| `funding_modes` | `[charge]` | "Billed by Polar at the end of each cycle; seconds that reach Polar after a cycle closes are billed in the next one." |
| `rail_cost_payer` | `payee` | "Polar's fee comes out of your proceeds, as Polar's terms say; Ever takes no fee on this pipe." |
| `payout_control` | `rail_schedule` | "Payouts are yours at Polar: you withdraw manually (minimum $10), after a 7-day settlement delay for organisations created on or after 2026-05-12; Polar may hold reserves of up to 120 days in high-risk cases (Polar's terms)." |
| `flags_required` | `[]` | "No deployment flag is needed. The pipe is refused for a payee whose kind is `human`." |
| `currency` | `USD` | "USD is the only currency available." |

## 5. Refusals

| Situation | Answer |
|---|---|
| a `human` payee on this pipe | `409 pipe_not_allowed_for_payee_kind` (with the note) |
| a flow whose rate differs from the mapped Polar price | `409 rate_differs_from_provider_price` (with both rates per second and per hour) |
| a payer without a Polar subscription for the pair | `409 payer_has_no_subscription` (with the Polar checkout url) |
| the payee's organisation not connected | `409 payee_not_connected` (with the connect url) |
| `POST /v1/payees/{id}/payouts` | `409 payouts_are_the_payees_own` (with the Polar dashboard link) |
