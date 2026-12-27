# Data Model: 013 — The `polar_usage` pipe

*Design for [plan.md](plan.md). Source: `docs/14-data-model.md` §2–§5 (core tables, which already
carry `connect_provider` and `polar_organization_id`) and Polar's API objects. Plugin
tables live in schema `p_rail_polar`; nothing in the core joins to them (doc 14 header). Integer rule as
in spec 001's data model.*

## 1. The pipe (registered by `rail-polar`; spec 003 FR-029)

```json
{ "funding_shape": "polar_usage", "holding_level": "party", "funding_rail": "polar", "payout_rail": "polar",
  "funding_modes": ["charge"], "rail_cost_payer": "payee", "payout_control": "rail_schedule",
  "fx_point": "transfer", "release_policy": "finality_wait", "currency": "USD", "flags_required": [] }
```
`funding_modes: [charge]` — Polar's cycle is the window (spec FR-131). `rail_cost_payer: payee` —
Polar's fee is taken from the seller's proceeds by Polar as merchant of record.
`release_policy` is informational (`finality_wait`: nothing is released early; Ever releases nothing).
`cooling_hours` and `free_payout_schedule` are null (`ever_triggered` only). The notes are in
[contracts/polar-mapping.md](contracts/polar-mapping.md) §4.

## 2. Core changes

### `ever_pay_payee.kind` (migration `crates/db/migrations/<ts>_payee_kind.sql`)
| Column | Type | Rule |
|---|---|---|
| `kind` | `text not null default 'human' check (kind in ('human','software'))` | `software` = software, an API, an agent or a hosted service; `human` = a person's time. Exposed on the Payee object (`kind`) and settable on create/patch; a change to `human` pauses the payee's `polar_usage` flows with `payee_unavailable` |

### Existing columns used
- `ever_pay_payee`: `connect_provider = 'polar'`, `polar_organization_id`, `connect_status`,
  `dashboard_url`, `standing` (from Polar's organisation status).
- `ever_pay_pipe_party`: `provider_customer_ref` = the Polar customer id (the payer at Polar);
  `cloned_payment_method_refs = {}` — Ever never stores a payment method on this pipe (FR-133).
- `ever_pay_flow`: `ever_fee_rate_num = 0` (no fee on this pipe); `charged_minor` /
  `charged_through_ns` step only from mirrored orders.
- `ever_pay_checkpoint`: `ever_fee_minor = 0`, `app_fee_minor = 0`, `charge_id = null`; the usage
  event is linked from `p_rail_polar.usage_event`.

### Ledger (doc 05 §3)
Checkpoint: `due:{payer}:{payee}` ↔ `earned:{payee}` (memo — what Polar will bill, not money at Ever).
Mirrored order: `mirror:polar:{payee}` for the paid amount Polar reported, against `due`. No account
of Ever's is ever debited or credited on this pipe (standing test "neutrality").

## 3. Plugin schema `p_rail_polar` (`crates/plugins/rail-polar/migrations/`)

### `connection`
`payee_id uuid PK` · `organization_id text` · `grant_enc bytea` (the OAuth grant, encrypted — never
logged, never returned) · `scopes text[]` · `webhook_endpoint_ref text` (null when polling) ·
`status text` (`connected · needs_attention · revoked`) · `connected_at`, `revoked_at`.

### `price_map`
`id uuid PK` · `payee_id` · `product_ref text` (a Polar subscription product) · `price_ref text` (its
metered price) · `meter_ref text` · `unit_rate_num bigint`, `unit_rate_den bigint` (Polar's price
per second read back and reduced to an Ever `Rate` — $120 per 3,600 units is 10/3 nanominor/ns — so
the rate check against the flow is exact) · `currency` · `checked_at`; one row per rate the payee
sells.

### `subscription`
`pipe_party_id uuid PK` · `customer_ref text` · `subscription_ref text` · `price_map_id` ·
`status text` · `current_period_start`, `current_period_end timestamptz` (Polar's cycle; drives the
pre-cycle-end checkpoint).

### `usage_event`
`checkpoint_id uuid PK` · `external_id text unique` (`{flow}:{checkpoint}`) · `seconds bigint` ·
`sent_at timestamptz` · `result text` (`inserted · duplicate · failed`) · `late boolean` (sent after
the cycle it accrued in) · `attempts int`.

### `order_mirror`
`order_ref text PK` · `pipe_party_id` · `amount_minor bigint` · `currency` · `billed_period_start`,
`billed_period_end` · `paid_at` · `raw jsonb` (the verified webhook body, for audit).

## 4. State transitions

**Payee connection**
```text
needs_connect ──OAuth callback stored──▶ connected (standing from Polar's organisation status)
connected ──Polar reports the organisation restricted / review──▶ needs_attention{url}
connected|needs_attention ──grant revoked (callback error, 401 from Polar, or disconnect)──▶ disconnected
                                     (every polar_usage flow of the payee pauses: payee_unavailable)
```

**Usage event** (per checkpoint)
```text
pending ──job after commit: POST /v1/events/ingest──▶ inserted | duplicate (both terminal, success)
pending ──5xx / 429──▶ pending (retry, same external_id)          ──4xx validation──▶ failed (reconciliation case)
```

**Pair on the pipe**
```text
no subscription ──payer completes Polar checkout (webhook)──▶ subscribed (customer_ref, subscription_ref stored)
subscribed ──flow opens──▶ reporting ──order.paid──▶ (charged so far steps; stays reporting)
subscribed ──subscription canceled / revoked at Polar──▶ ended (flows pause: charge_failed with Polar's reason)
```
