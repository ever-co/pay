# Feature Specification: 004 — API, events, live stream, test clocks, mandates

**Feature Branch**: `004-api-and-developer-surface` · **Status**: built

**Input**: `docs/08-api.md`, `docs/03-architecture.md` §3.

## User Scenarios & Testing

### User Story 1 — The ten-line integration works from the docs alone (P1)
**Independent test**: a developer with a test key follows `docs/08 §11` with curl only.
**Acceptance**:
1. `POST /v1/payees`, `POST /v1/payees/{id}/connect/sessions`, `POST /v1/payers/{id}/payment_methods/setup_session`,
   `POST /v1/flows`, `pause`, `resume`, `rate`, `close`, `GET balance` behave as documented; every
   response has `id`, `object`, `created`, `livemode`, `metadata`, `idempotency_key`; every request
   body is JSON.
2. A repeated `POST` with the same `Idempotency-Key` returns the stored response; with different
   parameters returns `409 idempotency_key_reused`.
3. Errors are RFC 9457 problems with stable slugs; `409 payee_not_connected` carries the connect
   url; `409 payer_has_no_payment_method` carries the setup-session url; `409
   flow_paused_charge_failed` carries the failed charge and the payer's next-action url; on balance
   pipes `409 insufficient_runway` carries the shortfall and the funding instructions; **no endpoint
   returns `402`** (reserved for the MPP / x402 challenge).
4. The Flow object carries `rate` and `rate_exact`, `fees.ever.per_second` and `fees.ever.per_hour`
   (never a percentage field), `fees.rail[]` with `paid_by`, `next_charge`; `POST /v1/flows/quote`
   returns the same fee block without opening anything.

### User Story 2 — Events arrive signed, retried, deduplicable (P1)
**Acceptance**: a webhook endpoint receives thin events with Standard Webhooks headers and the
`Ever-Pay-Signature` mirror; verification succeeds within the 5-minute window and fails outside it;
a failing endpoint is retried with exponential backoff for 72 h, about ten attempts (test mode: 3
attempts), then disabled with a notice; events are listable for 30 days and replayable; the same
event id is never delivered as two different facts; every event type matches
`object.verb_in_past_tense` except the two documented exceptions (`payer.runway_low`,
`reconciliation.break`), asserted by a test over the AsyncAPI document.

### User Story 3 — The live stream ticks without ticks (P1)
**Acceptance**: `GET /v1/live?topics=flow:…` sends a sync on connect, on every transition, at most
once a minute otherwise; the sync carries `settled_through`, `stops_at` and `rate_exact`; a client
that clamps to `stops_at` never exceeds the engine's accrual on the shared vectors; `Last-Event-ID`
resumes; the stream never carries a non-public field (the allow-list test with a known-dirty
control); posting to the stream is impossible.

### User Story 4 — A month in ten seconds (P1)
**Acceptance**: a test clock created at T; payer, payee, pipe, flow bound to it; `advance` by 30 days
runs checkpoints, charge blocks and windows, funding and payout policies and fires every webhook; the
ledger entries are byte-identical to the same scenario run with a deterministic real-time clock
(clock-bound jobs carry `job.test_clock_id` and never share a queue with real-time jobs). Limits:
forward only; ≤ 90 days per advance; ≤ 50 flows per clock.

### User Story 5 — Simulations fabricate the outside world (P2)
**Acceptance**: `succeed|fail|dispute` a charge, `decline_next_capture` on a reservation, and on
balance pipes `succeed|fail|dispute` a funding and `pay|fail` a payout — each fires the rail event
path exactly as a real rail notification would.

### User Story 6 — Mandates bound platforms and agents (P1)
**Acceptance**: a key bound to a mandate can open flows only to allowed payees, at or below
`max_rate`, within `max_per_interval` (a consecutive fixed span from the mandate's anchor; `P1M`
refused); an action above `requires_confirmation_above` returns `403 confirmation_required` with a
`confirmation_url` and an `approval` id; after approval the retry with the `approval_token` succeeds
once and the approval expires; revocation takes effect immediately; every decision is an audit row.

### User Story 7 — Versioning does not break anyone (P2)
**Acceptance**: `Ever-Pay-Version` header, key pin, account default precedence; a retired version
answers `410` with a migration link; the OpenAPI document is committed and CI fails on drift.

### User Story 8 — Pipes and connect over the API (P1)
**Acceptance**: `POST/GET/PATCH /v1/pipes` and `GET /v1/pipes/{id}/compliance_notes` per spec 003
US1; a flow that names a pipe whose flags are off is refused `409 pipe_requires_flag`; `POST
/v1/payees/{id}/connect/sessions` returns the provider's OAuth url and `GET /v1/connect/callback`
stores the account id only (asserted: no token, no balance, no document is persisted beyond the id
and the dashboard link); `payee.connected` fires; a disconnect pauses the payee's flows.

### Edge cases
Clock skew between client and server (sync carries `server_now`); a webhook endpoint that returns
2xx after 11 s (counts as failure); rate limits per key; oversized `metadata`; test keys against live
objects (`404`, never `403` that leaks existence); an OAuth callback for an account already connected
to another payee (refused).

## Functional Requirements
- FR-030 `ever-pay-action`: typed actions, actor model (key / session / agent key + mandate),
  one authorization function, idempotency store, effect application.
- FR-031 `ever-pay-api`: axum + utoipa; endpoints per `docs/08 §3`: the core (pipes, payers,
  payees, flows, charges read, mandates, events, live, test clocks, meta), which also runs on the
  fake rail; connect, payment-method sessions, disputes and evidence, statements, receipts, agents,
  keys, state objects; later, the balance-pipe endpoints (funding sources and instructions,
  fundings, payouts, destinations, tax identity, FX quotes) and composition (pools, payments,
  schedules, relays); RFC 9457; one rate shape (`rate` in, `rate` + `rate_exact` out); `time_source`
  always an object with the default `{kind: clock}`; JSON bodies only; cursor pagination;
  `expand[]`; versioning; rate limiting; OpenAPI generation and drift check.
- FR-032 `ever-pay-auth`: accounts, test/live, key kinds and scopes, agent tagging, sessions via
  Rauthy, the provider OAuth connect flow for payees, OAuth 2.1 for platform connect (later).
- FR-033 Events: thin by default, snapshot opt-in; the naming rule and its two exceptions tested;
  `webhooks` plugin with signatures, retries, rotation (secrets stored encrypted), replay, auto-disable;
  `GET /v1/events`.
- FR-034 `ever-pay-realtime`: outbox → bounded hub → SSE; `PublicProjection` allow-list; the sync
  shape of `docs/08 §5` (`settled_through`, `stops_at`, `rate_exact`).
- FR-035 Test clocks and simulations (test mode only); clock-bound objects and jobs; worker runs
  clock-bound jobs against clock time on advance.
- FR-036 Mandates and approvals: model, enforcement in the action layer, the confirmation flow with
  one approval object and one expiry, audit.
- FR-037 `/v1/meta` with version, plugins, rails and their economics, holding level, flags, pipes
  available.
- FR-038 **Fee display contract**: every fee field on every public surface is an amount per unit of
  time (`per_second`, `per_hour`) or an amount per event (`fees.rail[]`); the OpenAPI document is
  checked by a test that no schema contains a percentage, basis-point or rate-of-rate field; the
  quote endpoint (`POST /v1/flows/quote`) and the Flow object share one `fees` schema.

## Plugin surface
T2 `auth`, `realtime`; T4 `webhooks`; T5 `action`, `api`, `worker`, `server`, `cli`.

## Out of scope
SDK generation, MCP server, docs site (007); dashboards (006).
