# Quickstart: 005 — Stripe rail — the `stripe_direct` pipe (MVP)

*How to run and verify the pipe against **Stripe TEST**. Calls and events:
[contracts/stripe-mapping.md](contracts/stripe-mapping.md); economics:
[contracts/pricing-fixture.md](contracts/pricing-fixture.md); stored columns:
[data-model.md](data-model.md). Routes are `specs/004-…/contracts/mvp-surface.md`. Only Stripe test
keys (`sk_test_…`, `pk_test_…`) belong here; the nightly suite refuses any other.*

## Prerequisites
- 004's quickstart working on the fake rail.
- A Stripe account in **test mode** with Connect enabled (OAuth for Standard accounts, a redirect URI
  of `http://localhost:8080/v1/connect/callback`), and a second Stripe test account to connect as the
  payee.
- The Stripe CLI for forwarding webhooks to localhost (`stripe listen`).

## Setup
```sh
# names only — the values come from the Stripe test dashboard and never enter the repository
export EVER_PAY_STRIPE_SECRET_KEY=…            # sk_test_…
export EVER_PAY_STRIPE_PUBLISHABLE_KEY=…       # pk_test_…
export EVER_PAY_STRIPE_CONNECT_CLIENT_ID=…     # ca_…
export EVER_PAY_OPERATOR_ENTITY="Example Operator LLC"   # a real rail refuses to boot without it
export EVER_PAY_TURNSTILE_SITE_KEY=… EVER_PAY_TURNSTILE_SECRET=…   # Cloudflare's published test keys work
stripe listen --forward-to localhost:8080/hooks/stripe \
              --forward-connect-to localhost:8080/hooks/stripe/connect   # prints the two whsec_ secrets
export EVER_PAY_STRIPE_WEBHOOK_SECRET=… EVER_PAY_STRIPE_CONNECT_WEBHOOK_SECRET=…
docker compose --profile watchman up -d        # db + server + the Watchman sidecar
export K=$(docker compose exec server ever-pay-server dev-key) API=http://localhost:8080
```
Expected: boot prints the `stripe_direct` pipe's compliance note and *"holding level party — Ever
holds no money on stripe_direct"*; `GET /v1/meta` lists `rails: [stripe, fake]`.

## Scenario 1 — the payee connects her own Stripe account (US1)
```sh
PYE=$(curl -s $API/v1/payees -u $K: -H 'Idempotency-Key: alice-s1' -H 'Content-Type: application/json' \
  -d '{"name":"Alice","email":"alice@example.com","country":"US"}' | jq -r .id)
curl -s -X POST $API/v1/payees/$PYE/connect/sessions -u $K: -H 'Idempotency-Key: alice-s1-cs' \
  -H 'Content-Type: application/json' -d '{}' | jq -r .url      # open it; sign in as the second test account
curl -s $API/v1/payees/$PYE -u $K: | jq '{connect, standing}'
curl -s $API/v1/payees/$PYE/balance -u $K: | jq .provider_balance
```
Expected: the url is `connect.stripe.com/oauth/authorize…scope=read_write`; after the callback
`connect.status = "connected"`, `account_id = "acct_…"`, `standing = "can_receive"`; the payee row
holds the account id and dashboard link only; `provider_balance` carries `as_of`. Revoke the app in
the second account's dashboard → `payee.disconnected` arrives and every flow to Alice pauses with
`payee_unavailable`.

## Scenario 2 — the payer saves a card once (US2)
Open the `url` of `POST /v1/payers/$PYR/payment_methods/setup_session {"kind":"card"}`
(`/p/save-method/cs_…`), enter Stripe's 3DS test card, complete the challenge.
Expected: Turnstile runs before the Payment Element; `payer.payment_method_saved`; the method shows
`brand`, `last4`, `funding`, `mandate.text` (the MIT terms verbatim: rate × seconds, blocks of up to N
hours, first block authorized, only time worked captured, pause or close to stop). A prepaid test card
is refused; a fourth card the same day is refused by the velocity gate.

## Scenario 3 — a card block on the payee's account (US3)
```sh
FLOW=$(curl -s $API/v1/flows -u $K: -H 'Idempotency-Key: s3-open' -H 'Content-Type: application/json' \
  -d "{\"payer\":\"$PYR\",\"payee\":\"$PYE\",\"rate\":{\"amount\":\"120.00\",\"currency\":\"USD\",\"per\":\"hour\"}}" | jq -r .id)
curl -s $API/v1/flows/$FLOW/charges -u $K: | jq '.data[] | {kind, amount, application_fee, status, block}'
sleep 120; curl -s -X POST $API/v1/flows/$FLOW/close -u $K: -H 'Idempotency-Key: s3-close'
curl -s $API/v1/flows/$FLOW/charges -u $K: | jq '.data[] | {kind, amount, application_fee, status}'
```
Expected: one `authorize` of $120.00 on Alice's account (visible in her Stripe test dashboard as a
manual-capture PaymentIntent with an application fee of $0.60 — Ever's 0.5%-of-rate default × 3,600
s); at close one `capture` for exactly what accrued (≈ $4.00 for 120 s) with the application fee
recomputed for those seconds, the remainder released; never two open authorizations on the card.
With Stripe's `authentication_required` test card the next block yields `charge.failed` with
`next_action_url`, the flow pauses at once (`charge_failed`) and resumes only on an explicit resume.

## Scenario 4 — a bank debit per window (US4)
Save a `us_bank_account` (Stripe's test routing and account numbers) through the setup session, open
a flow on it, then advance a test clock one day (`POST /v1/test_clocks/{id}/advance`).
Expected: one ACH Direct Debit PaymentIntent per payer–payee pair for the window's accrual with the
application fee; the mandate text includes the "extends to connected accounts" clause, the
variable-amount disclosure and the 7-day timing notice; Stripe's failing test account produces
`charge.failed` and pauses the pair's flows.

## Scenario 5 — dispute and refund (US5)
Use Stripe's dispute test card for a flow, close it, wait for `charge.dispute.created`.
```sh
curl -s $API/v1/disputes -u $K: | jq '.data[0] | {id, status, evidence_due_at}'
curl -s $API/v1/disputes/$DSP/evidence -u $K: | jq 'keys'
curl -s -X POST $API/v1/charges/$CHG/refund -u $K: -H 'Idempotency-Key: s5-rf' -H 'Content-Type: application/json' -d '{}'
```
Expected: `dispute.opened` and `dispute.evidence_due`; the evidence pack has segments, heartbeats,
intervals, charges and the accepted mandate text; the evidence is staged on the Stripe dispute
unsubmitted; no ledger row debits an Ever account; the refund runs on Alice's account and Ever's
application fee is reversed.

## Scenario 6 — webhooks and the mirror check (US6; standing test 8)
```sh
stripe trigger payment_intent.succeeded --stripe-account acct_…     # then resend the same event
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-plugin-rail-stripe --test events_replay
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test standing_08_reconciliation
```
Expected: a duplicate produces one effect; out-of-order and 3-day-late fixtures reconcile; the
mirror check run against a fixture one cent off opens a reconciliation case and the exact fixture
opens none.

## Scenario 7 — conformance and neutrality (US7; standing test 6)
```sh
EVER_PAY_STRIPE_TEST_SECRET_KEY=… cargo test -p ever-pay-plugin-rail-stripe --test conformance_stripe_test -- --ignored
cargo test -p ever-pay-integration-tests --test standing_06_rail_neutrality
node tools/check-disabled-plugin.mjs rail-stripe
```
Expected: the five conformance checks of doc 06 §7 pass (idempotency, economics honesty,
neutrality, finality reporting, event replay); no Stripe type in a `pub` item outside
`rail-stripe`; deleting `rail-stripe` leaves a green build on the fake rail.
