# Quickstart: 004 — API, events, live stream, test clocks, mandates

*How to run and verify this feature end to end on the fake rail. Routes and JSON:
[contracts/mvp-surface.md](contracts/mvp-surface.md); events and delivery:
[contracts/events-and-webhooks.md](contracts/events-and-webhooks.md); tables:
[data-model.md](data-model.md).*

## Prerequisites
- 001's prerequisites (Docker, Rust 1.98, Node 24, `just`); `curl` and `jq`.
- No provider account: everything below runs on `rail-fake`.

## Setup
```sh
docker compose up -d            # db (Postgres 17 on 55441) + server (ever-pay-server, all roles, fake rail) on :8080
docker compose exec server ever-pay-server dev-key       # prints a restricted test key for the dev account
export K=rk_test_…              # the printed key (test mode; never a live key here)
export API=http://localhost:8080
```
The compose file sets `EVER_PAY_ALLOW_DEV_DOORS=1` because the container binds a non-loopback
address; without it `dev-key` and the fake rail refuse to start (doc 12 §6).

## Scenario 1 — the ten-line integration in curl (US1; doc 08 §11 adapted to the MVP surface)
```sh
# 1. a payee, and her connect session (on the fake rail the url is /p/connect/cs_…)
PYE=$(curl -s $API/v1/payees -u $K: -H 'Idempotency-Key: alice-1' -H 'Content-Type: application/json' \
  -d '{"name":"Alice","email":"alice@example.com","country":"US"}' | jq -r .id)
CS=$(curl -s -X POST $API/v1/payees/$PYE/connect/sessions -u $K: -H 'Idempotency-Key: alice-cs-1' \
  -H 'Content-Type: application/json' -d '{}' | jq -r .id)
curl -s -X POST $API/v1/sessions/$CS/complete -H 'Content-Type: application/json' -d '{}'   # Alice's click; the cs_ id is the token

# 2. a payer who saves a card once (Stripe's published test number; the fake rail accepts it)
PYR=$(curl -s $API/v1/payers -u $K: -H 'Idempotency-Key: acme-1' -H 'Content-Type: application/json' \
  -d '{"name":"Acme","email":"ap@acme.example"}' | jq -r .id)
CS2=$(curl -s -X POST $API/v1/payers/$PYR/payment_methods/setup_session -u $K: -H 'Idempotency-Key: acme-pm-1' \
  -H 'Content-Type: application/json' -d '{"kind":"card"}' | jq -r .id)
curl -s -X POST $API/v1/sessions/$CS2/complete -H 'Content-Type: application/json' \
  -d '{"card":{"number":"4242424242424242","exp_month":12,"exp_year":2030,"cvc":"123"}}'

# 3. the flow: quote, open, pause, raise the rate, resume, read the balance, close
curl -s -X POST $API/v1/flows/quote -u $K: -H 'Content-Type: application/json' \
  -d "{\"payer\":\"$PYR\",\"payee\":\"$PYE\",\"rate\":{\"amount\":\"120.00\",\"currency\":\"USD\",\"per\":\"hour\"}}" | jq .fees
FLOW=$(curl -s $API/v1/flows -u $K: -H 'Idempotency-Key: contract-42' -H 'Content-Type: application/json' \
  -d "{\"payer\":\"$PYR\",\"payee\":\"$PYE\",\"rate\":{\"amount\":\"120.00\",\"currency\":\"USD\",\"per\":\"hour\"}}" | jq -r .id)
curl -s -X POST $API/v1/flows/$FLOW/pause  -u $K: -H 'Idempotency-Key: c42-pause'
curl -s -X POST $API/v1/flows/$FLOW/rate   -u $K: -H 'Idempotency-Key: c42-rate' -H 'Content-Type: application/json' \
  -d '{"rate":{"amount":"130.00","currency":"USD","per":"hour"}}'
curl -s -X POST $API/v1/flows/$FLOW/resume -u $K: -H 'Idempotency-Key: c42-resume'
curl -s $API/v1/payees/$PYE/balance -u $K: | jq '{earned, charged, provider_balance}'
curl -s -X POST $API/v1/flows/$FLOW/close  -u $K: -H 'Idempotency-Key: c42-close'
```
Expected:
- every object has `id`, `object`, `created`, `livemode: false`, `metadata`; ids are prefixed
  (`pye_`, `cs_`, `pyr_`, `flow_`);
- the quote and the flow carry `rate_exact {"num":"10","den":"3"}` and `fees.ever` as `per_second`
  and `per_hour` strings (0.5% of the rate by default → `"per_hour": "0.60"`, `"per_second":
  "0.000166"` rounded down) and `fees.rail[]` with `paid_by: "payee"`; no field anywhere is a
  percentage;
- the open flow is `active` with `next_charge {kind: "capture", amount: "120.00"}` (the first one-hour
  block authorized on the fake payee account);
- the close books the final checkpoint and the block is captured for exactly what accrued.

Refusals (each a `409` RFC 9457 problem with what fixes it):
```sh
curl -s $API/v1/flows -u $K: -H 'Idempotency-Key: contract-42' -H 'Content-Type: application/json' \
  -d "{\"payer\":\"$PYR\",\"payee\":\"$PYE\",\"rate\":{\"amount\":\"99.00\",\"currency\":\"USD\",\"per\":\"hour\"}}"
# → 409 idempotency_key_reused        (same key, different body; the same body replays the stored response)
# a payee who never connected        → 409 payee_not_connected (connect_url)
# a payer with no saved method       → 409 payer_has_no_payment_method (setup_url)
# a pipe whose flag is off           → 409 pipe_requires_flag (flag, note)
# no request anywhere returns 402
```

## Scenario 2 — the worked example of doc 04 §3.2 under a test clock (US4; standing tests 1 and 10)
```sh
TC=$(curl -s $API/v1/test_clocks -u $K: -H 'Idempotency-Key: tc-1' -H 'Content-Type: application/json' \
  -d '{"frozen_time":"2026-10-31T14:00:00Z"}' | jq -r .id)
# create a payer, payee and flow as in scenario 1, each with "test_clock": "$TC", the flow at $120/h
curl -s -X POST $API/v1/test_clocks/$TC/advance -u $K: -H 'Idempotency-Key: tc-1-a' -H 'Content-Type: application/json' \
  -d '{"to":"2026-10-31T14:14:32Z"}'
curl -s $API/v1/flows/$FLOW_TC -u $K: | jq '.accrued, .sync'
curl -s -X POST $API/v1/test_clocks/$TC/advance -u $K: -H 'Idempotency-Key: tc-1-b' -H 'Content-Type: application/json' \
  -d '{"to":"2026-11-30T14:14:32Z"}'
```
Expected: after 872 s `accrued.amount = "29.06"` and the sync's `residue_nano = "666666666"`; the
thirty-day advance runs every checkpoint, block capture and re-authorization and fires every webhook;
an advance backwards, beyond 90 days or on a clock with a 51st flow is refused. Then:
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test standing_10_test_clock_parity
```
Expected: the thirty-day scenario under a test clock and under a deterministic real-time clock
produce byte-identical ledger entries; the known-dirty control (one write reaches `now()`) breaks it.

## Scenario 3 — events and webhooks (US2)
```sh
curl -s $API/v1/webhook_endpoints -u $K: -H 'Idempotency-Key: we-1' -H 'Content-Type: application/json' \
  -d '{"url":"http://host.docker.internal:4242/webhooks","enabled_events":["flow.paused","charge.failed"]}' | jq '{id, secret}'
curl -s "$API/v1/events?limit=5" -u $K: | jq '.data[].type'
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test webhooks --test event_naming
```
Expected: deliveries carry `webhook-id`, `webhook-timestamp`, `webhook-signature` and
`Ever-Pay-Signature`; verification passes inside 5 minutes and fails outside; a failing endpoint
gets three attempts in test mode; `POST /v1/events/{id}/redeliver` replays; the naming test passes
with exactly the four documented exceptions.

## Scenario 4 — the live stream (US3)
```sh
curl -N "$API/v1/live?topics=flow:$FLOW" -u $K: -H 'Accept: text/event-stream'
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test live_stream --test public_projection
```
Expected: a `sync` on connect with `settled_through`, `stops_at`, `rate_exact`, `server_now`;
another on every pause/resume/rate change; reconnecting with `Last-Event-ID` replays what was
missed; the projection test's known-dirty control (an event carrying a non-public field) fails;
`POST /v1/live` is `405`.

## Scenario 5 — mandates (US6)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test mandates
```
Expected: a mandate-bound key opens flows only to allowed payees at or below `max_rate` within
`max_per_interval` (`P1M` refused); above `requires_confirmation_above` → `403
confirmation_required` with `approval` and `confirmation_url`; after `POST /v1/approvals/{id}/approve`
the retry with `approval_token` succeeds once and a second retry is refused; revocation is immediate;
every decision is a `ever_pay_audit` row.

## Scenario 6 — pipes, connect, versioning, meta (US8, US7, FR-037)
```sh
curl -s $API/v1/pipes -u $K: | jq '.data[] | {name, funding_shape, flags_required}'
curl -s $API/v1/pipes/$PIPE/compliance_notes -u $K: | jq length
curl -s $API/v1/flows/$FLOW -u $K: -H 'Ever-Pay-Version: 2025-01-01'     # → 410 with a Link to the migration guide
curl -s $API/v1/meta -u $K: | jq '{version, api_version, plugins, holding_level, flags}'
just preflight                                                            # includes check-openapi-drift and check-fee-fields
```
Expected: one compliance note per pipe setting; a flow naming a flagged pipe is `409
pipe_requires_flag`; an unknown or retired version answers `410`; `/v1/meta` lists the enabled
plugins, the rails with their economics, `holding_level: "party"` and every flag off; the committed
OpenAPI document matches the code and contains no percentage fee field.

## Scenario 7 — API p99 on the corpus (FR-031 budget)
```sh
just scale && just measure      # seeds the 100k-flow corpus, runs tools/perf/flows_get.k6.js
```
Expected: `GET /v1/flows/{id}` p99 recorded against the named corpus (budget < 20 ms, doc 15 §4).
