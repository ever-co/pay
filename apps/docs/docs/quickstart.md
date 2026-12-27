---
title: Quickstart
description: A payee connects, a payer saves a card, a flow runs, pauses, changes rate and closes — on the fake rail, with curl or TypeScript.
---

# Quickstart

Ten calls take you through the whole money path on the **fake rail**: no provider account, no real
money. The same calls work on Stripe TEST, where a person completes the two hosted pages in a
browser instead of the `…/complete` calls below.

## 0. A server and a key

Use the hosted test environment, or run your own ([Self-hosting](./self-hosting.md)) and create a test
key:

```bash
cargo run -p ever-pay-server -- dev-key --name quickstart   # prints sk_test_… once
export EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_…
```

## 1. The ten-line integration (curl)

```bash
H=(-H "Authorization: Bearer $EVER_PAY_KEY" -H "Content-Type: application/json")
# a payee, who connects their own account (send them to .url; the fake rail completes it here)
PAYEE=$(curl -s "$EVER_PAY_URL/v1/payees" "${H[@]}" -H "Idempotency-Key: qs-payee" \
  -d '{"name":"Alice","email":"alice@example.com","country":"US"}' | jq -r .id)
CS=$(curl -s -X POST "$EVER_PAY_URL/v1/payees/$PAYEE/connect/sessions" "${H[@]}" -d '{}' | jq -r .id)
curl -s -X POST "$EVER_PAY_URL/v1/sessions/$CS/complete" -H "Content-Type: application/json" -d '{}'
# a payer, who saves a card once
PAYER=$(curl -s "$EVER_PAY_URL/v1/payers" "${H[@]}" -d '{"name":"Acme"}' | jq -r .id)
SS=$(curl -s -X POST "$EVER_PAY_URL/v1/payers/$PAYER/payment_methods/setup_session" "${H[@]}" -d '{"kind":"card"}' | jq -r .id)
curl -s -X POST "$EVER_PAY_URL/v1/sessions/$SS/complete" -H "Content-Type: application/json" \
  -d '{"card":{"number":"4242424242424242","exp_month":12,"exp_year":2030,"cvc":"123"}}'
# the flow: $120 an hour, from Acme's card to Alice's own account
FLOW=$(curl -s "$EVER_PAY_URL/v1/flows" "${H[@]}" -H "Idempotency-Key: contract-42" \
  -d "{\"payer\":\"$PAYER\",\"payee\":\"$PAYEE\",\"rate\":{\"amount\":\"120.00\",\"currency\":\"USD\",\"per\":\"hour\"}}" | jq -r .id)
curl -s -X POST "$EVER_PAY_URL/v1/flows/$FLOW/pause" "${H[@]}" -d '{}'
curl -s -X POST "$EVER_PAY_URL/v1/flows/$FLOW/rate" "${H[@]}" -d '{"rate":{"amount":"130.00","currency":"USD","per":"hour"}}'
curl -s -X POST "$EVER_PAY_URL/v1/flows/$FLOW/resume" "${H[@]}" -d '{}'
curl -s "$EVER_PAY_URL/v1/payees/$PAYEE/balance" "${H[@]}"      # earned, charged, the live syncs
curl -s -X POST "$EVER_PAY_URL/v1/flows/$FLOW/close" "${H[@]}" -d '{}'   # the final checkpoint and capture
```

`examples/connect-and-charge/connect-and-charge.sh` in the repository is this script with output.

## 2. The same in TypeScript

```ts
import EverPay from "@ever-pay/sdk";

const pay = new EverPay(process.env.EVER_PAY_KEY!, { baseUrl: process.env.EVER_PAY_URL });
const rate = { amount: "120.00", currency: "USD", per: "hour" } as const;

const payee = await pay.payees.create({ name: "Alice", email: "alice@example.com", country: "US" });
const connect = await pay.payees.connectSession(payee.id);          // send Alice to connect.url
await pay.sessions.complete(connect.id, {});                         // fake rail only
const payer = await pay.payers.create({ name: "Acme" });
const setup = await pay.payers.setupPaymentMethod(payer.id, { kind: "card" });
await pay.sessions.complete(setup.id, { card: { number: "4242424242424242", exp_month: 12, exp_year: 2030, cvc: "123" } });

const quote = await pay.flows.quote({ payer: payer.id, payee: payee.id, rate });
console.log(`Ever's fee: ${quote.fees.ever.per_second} per second (${quote.fees.ever.per_hour} per hour)`);

const flow = await pay.flows.open({ payer: payer.id, payee: payee.id, rate }, { idempotencyKey: "contract-42" });
await pay.flows.pause(flow.id);
await pay.flows.setRate(flow.id, { amount: "130.00", currency: "USD", per: "hour" });
await pay.flows.resume(flow.id);
const balance = await pay.payees.balance(payee.id);                  // { earned, charged, provider_balance, live }
await pay.flows.close(flow.id);
```

This exact sequence is the SDK's quickstart test (`packages/sdk/test/quickstart.test.ts`); it runs
against a live server whenever `EVER_PAY_URL` and `EVER_PAY_KEY` are set.

## 3. What just happened

- **Opening** the flow authorized the first block of time on Acme's card, **on Alice's own
  account**. A flow never runs on time nobody has authorized.
- **Pausing** stopped accrual at that instant; **changing the rate** started a new segment;
  **resuming** continued, authorizing a new block when needed.
- **Closing** took the final checkpoint and captured exactly what accrued; the rest of the
  authorization is released. Ever's fee rode on the capture as an application fee.
- If you try to open a flow before the payee connects, the answer is `409 payee_not_connected`
  with the route that fixes it; before the payer saves a method, `409 payer_has_no_payment_method`.

## Next

- Read the fees before you open: `POST /v1/flows/quote`.
- Listen instead of polling: [Webhooks](./webhooks.md), [Live stream](./live.md).
- Run a month in seconds: [Test clocks](./test-clocks.md).

The fake rail's scripted cards: `4242424242424242` succeeds; `4000000000000002` is always declined;
`4000000000009995` declines for insufficient funds; `4000002760003184` needs the payer to
authenticate; `4000000000000341` authorizes but every capture fails; `4000000000000077` is a prepaid
card, which the risk gate refuses.
