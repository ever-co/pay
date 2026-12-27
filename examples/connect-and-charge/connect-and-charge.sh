#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# connect-and-charge — the whole money path with curl, on the fake rail (doc 09 §7):
# a payee connects their own account, a payer saves a card, a flow runs, pauses, changes rate,
# resumes and closes; the payer is charged for exactly the time accrued and the payee's balance
# shows it. Needs curl and jq.
#
#   EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_… ./connect-and-charge.sh [seconds]
#
# The hosted pages (connect, save a card) are completed by the script through the fake rail's
# `POST /v1/sessions/{id}/complete`; on Stripe TEST a person completes them in a browser instead.
set -euo pipefail

: "${EVER_PAY_KEY:?set EVER_PAY_KEY to a test key (ever-pay-server dev-key prints one)}"
API="${EVER_PAY_URL:-http://localhost:8790}"
RUN_SECONDS="${1:-3}"
RUN="$(date +%s)-$$"

# post PATH JSON [IDEMPOTENCY_KEY] — every POST carries an Idempotency-Key
post() {
  curl -sS --fail-with-body -X POST "$API$1" \
    -H "Authorization: Bearer $EVER_PAY_KEY" \
    -H "Content-Type: application/json" \
    -H "Idempotency-Key: ${3:-$RUN-$RANDOM-$RANDOM}" \
    -d "$2"
}
get() {
  curl -sS --fail-with-body "$API$1" -H "Authorization: Bearer $EVER_PAY_KEY"
}

echo "1. A payee, who connects their own payment account"
PAYEE=$(post /v1/payees '{"name":"Alice","email":"alice@example.com","country":"US"}' | jq -r .id)
CONNECT=$(post "/v1/payees/$PAYEE/connect/sessions" '{}')
echo "   send Alice to: $(jq -r .url <<<"$CONNECT")"
[ "$(jq -r .rail <<<"$CONNECT")" = "fake" ] || { echo "this script completes hosted pages on the fake rail only"; exit 1; }
post "/v1/sessions/$(jq -r .id <<<"$CONNECT")/complete" '{}' >/dev/null
echo "   $PAYEE is $(get "/v1/payees/$PAYEE" | jq -r .standing)"

echo "2. A payer, who saves a card once"
PAYER=$(post /v1/payers '{"name":"Acme","email":"ap@acme.example"}' | jq -r .id)
SETUP=$(post "/v1/payers/$PAYER/payment_methods/setup_session" '{"kind":"card"}')
post "/v1/sessions/$(jq -r .id <<<"$SETUP")/complete" \
  '{"card":{"number":"4242424242424242","exp_month":12,"exp_year":2030,"cvc":"123"}}' >/dev/null
echo "   $PAYER saved $(get "/v1/payers/$PAYER/payment_methods" | jq -r '.data[0] | "\(.brand) ending \(.last4)"')"

RATE='{"amount":"120.00","currency":"USD","per":"hour"}'
echo "3. The quote: fees per second and per hour, nothing opens"
post /v1/flows/quote "{\"payer\":\"$PAYER\",\"payee\":\"$PAYEE\",\"rate\":$RATE}" |
  jq -r '"   Ever fee \(.fees.ever.per_second)/s = \(.fees.ever.per_hour)/h; first charge up to \(.first_charge.up_to.amount) \(.first_charge.up_to.currency), every \(.first_charge.every)"'

echo "4. The flow"
FLOW=$(post /v1/flows "{\"payer\":\"$PAYER\",\"payee\":\"$PAYEE\",\"rate\":$RATE,\"reference\":\"contract-42\"}" "contract-42-$RUN" | jq -r .id)
echo "   $FLOW opened; running ${RUN_SECONDS}s"
sleep "$RUN_SECONDS"
post "/v1/flows/$FLOW/pause" '{}' | jq -r '"   paused: \(.status), accrued \(.accrued.amount)"'
post "/v1/flows/$FLOW/rate" '{"rate":{"amount":"130.00","currency":"USD","per":"hour"}}' | jq -r '"   new rate: \(.rate.amount)/\(.rate.per)"'
post "/v1/flows/$FLOW/resume" '{}' | jq -r '"   resumed: \(.status)"'
sleep 1
post "/v1/flows/$FLOW/close" '{}' | jq -r '"   closed: accrued \(.accrued.amount), charged \(.charged.amount) \(.charged.currency)"'

echo "5. What the payer was charged and what the payee sees"
get "/v1/flows/$FLOW/charges" | jq -r '.data[] | "   \(.kind) \(.status) \(.amount.amount) (application fee \(.application_fee.amount))"'
get "/v1/payees/$PAYEE/balance" | jq -r '"   payee earned \(.earned.amount), charged \(.charged.amount)"'
get "/v1/events?related=$FLOW&limit=20" | jq -r '[.data[].type] | "   events: \(join(", "))"'
