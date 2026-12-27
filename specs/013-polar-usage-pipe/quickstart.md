# Quickstart: 013 — The `polar_usage` pipe

*How to run and verify the pipe end to end. Shapes: [data-model.md](data-model.md); the mapping and
the note: [contracts/polar-mapping.md](contracts/polar-mapping.md).*

## Prerequisites
- The MVP running (specs 001–007): `docker compose up` serves the API and dashboard.
- A Polar **sandbox** organisation (`https://sandbox-api.polar.sh`) with a recurring product and a
  metered price on a meter that sums `metadata.seconds` for events named `ever_pay.seconds`; a Polar
  OAuth client registered for Ever Pay's sandbox deployment.
- `EVER_PAY_POLAR_ENV=sandbox`, `EVER_PAY_POLAR_CLIENT_ID`, `EVER_PAY_POLAR_CLIENT_SECRET`,
  `EVER_PAY_POLAR_WEBHOOK_SECRET` in the server's environment; a test secret key in `EVER_PAY_KEY`.

## Scenario 1 — a software payee connects Polar (US1)
```sh
curl -s localhost:8080/v1/payees -u $EVER_PAY_KEY: -H 'Idempotency-Key: q1' -H 'Content-Type: application/json' \
  -d '{"name":"Acme Compute","email":"ops@acme.example","country":"US","kind":"software"}'
curl -s localhost:8080/v1/payees/pye_…/connect/sessions -u $EVER_PAY_KEY: -H 'Idempotency-Key: q2' \
  -H 'Content-Type: application/json' -d '{"provider":"polar","return_url":"http://localhost:8080/"}'
```
Expected: a `connect_session` whose `url` is Polar's sandbox authorization page; after approving,
`GET /v1/payees/pye_…/standing` → `can_receive`; `payee.connected` fired; the payee row holds only
`polar_organization_id` in the core.

**Known-dirty control (standing test):** the same with `"kind":"human"`, then a flow naming the
`polar_usage` pipe → `409 pipe_not_allowed_for_payee_kind` with the note.

## Scenario 2 — a payer subscribes and seconds are reported (US2)
```sh
curl -s localhost:8080/v1/payers/pyr_…/payment_methods/setup_session -u $EVER_PAY_KEY: \
  -H 'Idempotency-Key: q3' -H 'Content-Type: application/json' \
  -d '{"kind":"polar_subscription","payee":"pye_…","return_url":"http://localhost:8080/"}'
# complete Polar's sandbox checkout in the browser, then:
curl -s localhost:8080/v1/flows -u $EVER_PAY_KEY: -H 'Idempotency-Key: q4' -H 'Content-Type: application/json' \
  -d '{"payer":"pyr_…","payee":"pye_…","pipe":"pipe_<polar_usage>","rate":{"amount":"120.00","currency":"USD","per":"hour"}}'
curl -s -X POST localhost:8080/v1/test_clocks/tc_…/advance -u $EVER_PAY_KEY: -d '{"to":"…+2h"}'
```
Expected: the flow is `active` with `fees.ever.per_hour` = `0.00`; after each checkpoint one Polar
event with `external_id` `flow_…:chk_…` appears in the sandbox (`inserted: 1`); re-running the
checkpoint job reports `duplicates: 1` and nothing new is billed (standing test "idempotent usage").
A rate that differs from the mapped Polar price → `409 rate_differs_from_provider_price`.

## Scenario 3 — Polar bills, Ever mirrors (US3)
Trigger the sandbox subscription's cycle end (or wait for it), then:
```sh
curl -s localhost:8080/v1/payees/pye_…/balance -u $EVER_PAY_KEY:
```
Expected: `charged` equals the paid order Polar reported, no more (standing test "the mirror never
credits anything Polar did not report"; its control replays a forged `order.paid` with a bad
signature and asserts nothing changes); `provider_balance` is Polar's figure with `as_of`, or `null`
with the dashboard link where Polar's API does not expose it; the payee view says *"billed by
Polar at the end of each cycle"*.

## Scenario 4 — the note everywhere (US4)
`GET /v1/pipes/{id}/compliance_notes` on the `polar_usage` pipe returns one note per setting with the
spec's text for `funding_shape` verbatim; the dashboard's pipe editor shows it as the shape is chosen;
`<ever-pay-connect provider="polar">` renders Polar's connect button; the docs' Pipes page lists it.

## Scenario 5 — conformance and neutrality (FR-137)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test polar_usage_neutrality --test polar_usage_human_refused --test polar_usage_idempotent_usage --test polar_usage_mirror
EVER_PAY_POLAR_ENV=sandbox cargo test -p ever-pay-plugin-rail-polar --test conformance -- --include-ignored
node tools/check-core-purity.mjs        # no "polar" in any pub item outside crates/plugins/rail-polar
```
Expected: all pass; the neutrality test shows no Ever ledger account touched and `fees.ever` zero on
every checkpoint of the pipe.
