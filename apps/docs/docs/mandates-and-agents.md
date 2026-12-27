---
title: Mandates and agents
description: Bounded standing permission over a payer's money, agent keys bound to a mandate, and the human-approval round trip.
---

# Mandates and agents

A **mandate** lets a platform or an agent move a payer's money without asking each time — inside
limits a person set. An **agent key** is a restricted key bound to one mandate: everything it does
passes through the mandate check, exactly as for any REST call.

## Create a mandate

```bash
curl "$EVER_PAY_URL/v1/mandates" -H "Authorization: Bearer $EVER_PAY_KEY" -H "Content-Type: application/json" \
  -H "Idempotency-Key: mnd-acme-1" -d '{
    "payer": "pyr_…",
    "allowed_payees": ["pye_…"],
    "max_rate": { "amount": "200.00", "currency": "USD", "per": "hour" },
    "max_per_interval": { "amount": "2500.00", "currency": "USD", "interval": "P7D" },
    "max_flow_total": { "amount": "500.00", "currency": "USD" },
    "requires_confirmation_above": { "amount": "50.00", "currency": "USD" },
    "expires_at": "2027-10-31T00:00:00Z"
  }'
```

| Limit | Means |
|---|---|
| `allowed_payees` | only these payees (omit for any) |
| `max_rate` | no flow above this rate |
| `max_per_interval` | at most this much charged per fixed span from the mandate's start (`P1D`, `P7D`, `PT12H`; a month is refused, it has no fixed length) |
| `max_flow_total` | every flow under the mandate needs a `cap` at or below this |
| `requires_confirmation_above` | a flow whose cap (or first block) is above this needs a person's approval |
| `expires_at` | the end; `POST /v1/mandates/{id}/revoke` ends it at once |

## An agent key

```bash
curl "$EVER_PAY_URL/v1/api_keys" … -d '{"kind":"restricted","name":"research agent","agent":true,"mandate":"mnd_…","scopes":["*"]}'
# → {"secret":"rk_test_…", "agent": true, "mandate": "mnd_…"}   shown once
```

Give agents agent keys only — **never a secret key**. A call outside the mandate is refused with
`403 forbidden` and says which limit; a call above `requires_confirmation_above` starts the approval
round trip.

## The approval round trip

1. The agent opens a flow above the threshold. The answer is `403 confirmation_required`:

   ```json
   { "slug": "confirmation_required", "status": 403,
     "detail": "this flow is above the mandate's confirmation threshold of 50.00",
     "approval": "apr_…", "confirmation_url": "https://pay-app.ever.co/approvals/apr_…" }
   ```

2. A person opens `confirmation_url`, signed in to the dashboard, and approves
   (`POST /v1/approvals/{id}/approve`). The approval returns a one-time value, once, as
   `approval_token`. One approval, one expiry (24 hours), used once.
3. The agent sends the same request again with the header `Ever-Pay-Approval: <that value>` and a
   **new** `Idempotency-Key` (the first attempt's answer is stored under the old one).

In the SDKs: `ConfirmationRequiredError` (`.approval`, `.confirmationUrl`) and
`{ approvalToken }` in the request options; in Rust `Error::is_confirmation_required()` and
`RequestOptions::with_approval`. Over [MCP](./mcp.md) the tool answers
`resultType: "input_required"` with the link, and the client retries with `approval_token`.

Every mandate decision is an audit row.
