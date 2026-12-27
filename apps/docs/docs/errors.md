---
title: Errors
description: RFC 9457 problem documents with stable slugs, the status codes, and the fields that say what fixes each refusal.
---

# Errors

Every error is an RFC 9457 `application/problem+json` document:

```json
{ "type": "https://pay-app.ever.co/errors/payee_not_connected", "title": "payee not connected",
  "status": 409, "slug": "payee_not_connected",
  "detail": "the payee has not connected their own payment account on this pipe's rail",
  "payee": "pye_…", "connect_session_url": "/v1/payees/pye_…/connect/sessions" }
```

`slug` is stable; build on it, not on `detail`. A refusal carries the fields that fix it.

| Status | When | Slugs you will meet |
|---|---|---|
| `401` | no key, or a key the API does not know | `unauthenticated` |
| `403` | the key lacks the scope, or a mandate refuses | `forbidden` |
| `403` | a mandate's threshold: a person must approve | `confirmation_required` (+ `approval`, `confirmation_url`) |
| `404` | no such object **for this key** (never 403, which would leak that it exists) | `not_found` |
| `409` | a party's state refuses the action | `payee_not_connected` (+ `connect_session_url`), `payer_has_no_payment_method` (+ `setup_session_url`), `flow_paused_charge_failed` (+ the charge and the payer's `next_action_url`), `pipe_requires_flag` (+ `flag`, `obligation`), `pipe_not_available`, `payouts_are_the_payees_own` (+ `dashboard_url`), `idempotency_key_reused`, risk refusals such as `velocity_new_payers` |
| `422` | the request can never be valid | `invalid_request` (+ `param`), `arithmetic_refused` |
| `429` | slow down (`Retry-After`); per-key rate limits are not enforced yet | `rate_limited` |
| `502` | the rail answered with an error that can be retried | `rail_error` |
| `500` | ours; retry with the same `Idempotency-Key` | `internal_error` |

`402` is reserved for a future pay-per-request challenge and is never returned by the REST API.

## Idempotency

Every `POST` takes an `Idempotency-Key` (up to 255 characters). The first answer — success or
error — is stored for 24 hours and replayed for the same key and body (with
`Idempotent-Replayed: true`); the same key with a different body is `409 idempotency_key_reused`.
State changes are also idempotent by state: pausing a paused flow answers `200` unchanged. Retry a
`5xx` or a lost connection with the same key; send a new key when you change the request (for
example when retrying with an approval).
