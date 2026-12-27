---
title: Webhooks
description: Thin events, signed twice (Standard Webhooks and Ever-Pay-Signature), retried for about 72 hours, verified in one call.
---

# Webhooks

## Endpoints

```bash
curl "$EVER_PAY_URL/v1/webhook_endpoints" -H "Authorization: Bearer $EVER_PAY_KEY" \
  -H "Content-Type: application/json" -H "Idempotency-Key: we-1" \
  -d '{"url":"https://example.com/ever-pay/webhooks","enabled_events":["*"]}'
# → {"id":"we_…","secret":"whsec_…", …}   the secret is shown once
```

`PATCH /v1/webhook_endpoints/{id}` changes `url`, `enabled_events`, `description` or `status`
(`enabled` | `disabled`); `DELETE` disables it and keeps the record;
`POST /v1/webhook_endpoints/{id}/rotate_secret` issues a new secret while the old one keeps signing
for 24 hours; `GET …/deliveries` lists the attempts.

## Events

Events are **thin** by default: `{id, object:"event", type, created, livemode, related_object:{id,
type, url}}`. Read the object for its current state (`related_object.url`). An endpoint created with
`"include_snapshot": true` also gets `data.object`, the object as it was. Names follow
`object.verb_in_past_tense`; the ones the server emits:

| Object | Events |
|---|---|
| flow | `flow.opened` `flow.paused` `flow.resumed` `flow.rate_changed` `flow.checkpointed` `flow.closed` |
| charge | `charge.authorized` `charge.succeeded` `charge.failed` `charge.refunded` |
| payee | `payee.created` `payee.connected` `payee.disconnected` `payee.restricted` |
| payer | `payer.created` `payer.payment_method_saved` `payer.payment_method_removed` `payer.payment_method_expiring` |
| dispute | `dispute.opened` `dispute.evidence_due` `dispute.closed` |
| mandate, approval | `mandate.created` `mandate.revoked` `approval.requested` `approval.approved` |
| other | `pipe.created` `pipe.updated` `payout.mirrored` `test_clock.advanced` `reconciliation.break` |

`GET /v1/events` lists the last 30 days (filter with `type=` and `related=`);
`POST /v1/events/{id}/redeliver` sends one again.

## Delivery

- Every delivery is signed twice: [Standard Webhooks](https://www.standardwebhooks.com/) headers
  `webhook-id`, `webhook-timestamp`, `webhook-signature` (`v1,` + base64 HMAC-SHA256 over
  `id.timestamp.body` with the base64-decoded part of `whsec_…`), and Ever Pay's own
  `Ever-Pay-Signature: t=<timestamp>,v1=<hex HMAC-SHA256 of "timestamp.body" with the whole secret>`.
- A 5-minute tolerance either side; a 10-second deadline for your 2xx.
- Retries back off over about 72 hours in live mode (ten attempts), three attempts in test mode;
  then the endpoint is disabled with a notice.
- No ordering guarantee: deduplicate by event id, and read the object rather than trusting order.
- An event exists only after its fact is committed: deliveries are drained from the same
  transaction's outbox.

## Verify

TypeScript (Node 20+, browsers, Workers — the Web Cryptography API, no dependencies):

```ts
import { EverPay, WebhookVerificationError } from "@ever-pay/sdk";

app.post("/ever-pay/webhooks", express.raw({ type: "application/json" }), async (req, res) => {
  try {
    const event = await EverPay.webhooks.verify(req.body, req.headers, process.env.EVER_PAY_WEBHOOK_SECRET!);
    // during a rotation pass both secrets: verify(body, headers, [newSecret, oldSecret])
    res.sendStatus(200);
    handle(event); // fetch event.related_object.url for the current state
  } catch (e) {
    res.sendStatus(e instanceof WebhookVerificationError ? 400 : 500);
  }
});
```

Rust:

```rust
let event = ever_pay_client::webhooks::verify(&body, &headers, &secret)?; // headers: a HeaderMap or pairs
```

Pass the **raw** body exactly as received. Every signature scheme present must verify, and at least
one must be present.

## Locally

`pay listen --forward-to http://localhost:4242/webhooks` tails the live stream and POSTs
each event to your local endpoint, signed exactly like a delivery with a secret it prints (or the
one you pass with `--secret`). See [CLI](./cli.md).
