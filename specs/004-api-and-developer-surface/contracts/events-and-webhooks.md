# Contract: events, webhooks and the live stream (004)

*Companion to [mvp-surface.md](mvp-surface.md) (the pinned routes and JSON, not repeated
here). The machine forms are `contracts/asyncapi/ever-pay.v1.yaml` (generated from `EventType`) and
`contracts/openapi/ever-pay.v1.json`; they win where this file disagrees.*

## 1. The event object (thin by default)

```jsonc
{ "id": "evt_01J…", "object": "event", "type": "flow.paused", "created": "2026-10-31T14:14:32Z",
  "livemode": false, "api_version": "2026-10-31",
  "reason": { "type": "request", "request": { "id": "req_…", "idempotency_key": "contract-42-pause" } },
  "related_object": { "id": "flow_01J…", "type": "flow", "url": "/v1/flows/flow_01J…" },
  "data": { /* present only on endpoints with snapshot: true, pinned to the endpoint's version */ } }
```

An event names a fact that has already happened and exists only after its fact committed (written
from the outbox in the fact's transaction). The same `id` is never delivered as two different facts.

## 2. Event types in the MVP

The build's list is `EventType::ALL` in `crates/core/src/event.rs`:

| Object | Types |
|---|---|
| pipe | `pipe.created` `pipe.updated` |
| payer | `payer.created` `payer.payment_method_saved` `payer.payment_method_removed` `payer.payment_method_expiring`¹ |
| payee | `payee.created` `payee.connected` `payee.restricted` `payee.disconnected` |
| flow | `flow.opened` `flow.paused` `flow.resumed` `flow.rate_changed` `flow.checkpointed` `flow.closed` |
| charge | `charge.authorized` `charge.succeeded` `charge.failed` `charge.refunded` |
| dispute | `dispute.opened` `dispute.evidence_due`¹ `dispute.closed` |
| payout | `payout.mirrored` (the payee's own provider payout, read-only) |
| mandate / approval | `mandate.created` `mandate.revoked` `approval.requested` `approval.approved` |
| test clock | `test_clock.advanced` |
| balance pipes / reconciliation | `payer.runway_low`¹ `reconciliation.break`¹ |

¹ **Naming-rule exceptions.** The rule is `object.verb_in_past_tense`; doc 08 §4 documents two
exceptions (`payer.runway_low`, `reconciliation.break`) and spec 005 names two more
(`payer.payment_method_expiring`, `dispute.evidence_due`); all four are kept, and the naming test (`crates/core/src/event.rs`, mirrored over the AsyncAPI document by
`crates/integration-tests/tests/event_naming.rs`) lists exactly these four.

**Named by the specs for the MVP, not yet in `EventType`**: `reservation.created` `reservation.adopted` `reservation.captured` `reservation.released`
`reservation.declined` `reservation.expired` (spec 008 adoption, doc 08 §4), `approval.expired`,
`api_key.created` `api_key.rolled` `api_key.revoked`, `payee.balance_updated` (coalesced ≤ 1 per
minute, includes the provider mirror — spec 005 US1 AS-3), `payee.offboarded`, `flow.frozen`
`flow.unfrozen` (sanctions, spec 005). Each follows the rule; none is a new exception.

**Names that differ from doc 08 §4.** Doc 08 §4 names `charge.captured` (build:
`charge.succeeded`), `payee.connect_needs_attention` (build: `payee.restricted`), `dispute.won` /
`dispute.lost` (build: `dispute.closed` with `outcome`), `approval.granted` (build:
`approval.approved`). The build's names are used everywhere in this feature.

## 3. Webhook delivery (the `webhooks` plugin)

| Item | Rule | Source |
|---|---|---|
| Headers | `webhook-id` (the event id), `webhook-timestamp` (Unix seconds), `webhook-signature: v1,<base64 HMAC-SHA256 over "{id}.{timestamp}.{body}">`; mirror `Ever-Pay-Signature: t=<timestamp>,v1=<hex HMAC-SHA256 over "{timestamp}.{body}">` | doc 08 §4; Standard Webhooks |
| Secret | `whsec_` + 32 random bytes base64; returned once at creation and at rotation; stored AEAD-encrypted | doc 12 §4 |
| Rotation | `POST /v1/webhook_endpoints/{id}/rotate_secret`: both secrets sign (two `v1,` values) for 24 h | doc 08 §4 |
| Tolerance | verification rejects a timestamp more than 5 minutes from now | doc 08 §4 |
| Deadline | a 2xx within 10 s is success; later or non-2xx is a failure | doc 08 §4; spec edge case |
| Ladder (live) | attempts at +0, +5 s, +5 min, +30 min, +2 h, +5 h, +10 h, +12 h, +18 h, +24 h — ten attempts, ≈ 71.6 h | doc 08 §4 "about ten over 72 h" |
| Ladder (test) | +0, +5 s, +5 min — three attempts | doc 08 §4 |
| Auto-disable | after 72 h of failures the endpoint is disabled and the account owner notified; no event is dropped from `GET /v1/events` | doc 08 §4, §12 |
| Ordering | none guaranteed; consumers dedupe by `webhook-id` | doc 08 §4 |
| Replay | `POST /v1/events/{id}/redeliver` and the dashboard, for 30 days | doc 08 §4 |
| Deliveries | `GET /v1/webhook_endpoints/{id}/deliveries` (attempt, status, at, next_at, response excerpt ≤ 1 KB) | doc 14 §7 |

## 4. The live stream

`GET /v1/live?topics=flow:flow_…,payee:pye_…,payer:pyr_…,account` with `Accept: text/event-stream`.

- **Auth**: `Authorization: Bearer rk_…|sk_…`, the dashboard cookie, or `Authorization: Bearer pk_…`
  plus `Ever-Pay-Client-Secret: <portal client_secret>` for widgets (the client uses `fetch`
  streaming so no secret travels in the URL). A client secret is scoped to its party's topics.
- **Messages**: `event: sync` (the Sync object of `mvp-surface.md`) on connect, on every transition
  and at most once a minute otherwise; `event: event` (the thin event after `PublicProjection`).
  `id:` = the topic's outbox `seq`; `retry: 3000`.
- **Resume**: `Last-Event-ID` replays every message after that `seq` from the outbox, then streams.
- **Coalescing**: at most one message per second per subscriber per topic; a slow subscriber is
  dropped with `event: reset` and re-syncs on reconnect (the hub never buffers without bound).
- **Never**: a money action, a request body, a non-public field (deny-by-default allow-list with a
  known-dirty control test).
