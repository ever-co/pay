# Quickstart: 006 — Dashboard (MVP), hosted pages, widgets, admin

*How to run and verify this feature end to end on the fake rail. Commands and expected outcomes
only. Shapes: [data-model.md](data-model.md); interfaces:
[contracts/widgets.md](contracts/widgets.md), [contracts/hosted-pages.md](contracts/hosted-pages.md),
[`mvp-surface.md`](../004-api-and-developer-surface/contracts/mvp-surface.md).*

## Prerequisites
- Spec 001's quickstart setup (Postgres on 55441, `EVER_PAY_DATABASE_URL`) and spec 004's server.
- Node 24, pnpm 10; Playwright browsers (`pnpm exec playwright install --with-deps chromium`).

## Setup
```sh
docker compose up -d                          # the server (fake rail) + Postgres (spec 004)
export EVER_PAY_DEV_LOGIN=1                   # local sign-in without OIDC (mvp-surface: POST /auth/dev-login)
export EVER_PAY_API=http://localhost:8080     # the server's published port in spec 004's compose file
cargo run -p ever-pay-server -- dev-key              # prints an sk_test_… for the seed scripts
pnpm install
pnpm --filter @ever-pay/dashboard dev         # http://localhost:5173, proxies /v1, /auth, /p to the server
pnpm --filter @ever-pay/admin dev             # http://localhost:5174 → the admin listener
pnpm --filter @ever-pay/dashboard seed        # fake-rail payee "Alice", payer "Acme", one $120/h flow
```

## Scenario 1 — the payee sees earned, charged and Stripe's balance as three numbers (US1)
Open the dashboard, *Dev login* as `alice@example.com`.
Expected: the home leads with **earned** ticking to the second and rounded down; the sentence
*"Charged hourly to Acme's card; lands in your Stripe account"*; *today · this week* totals; **charged
so far** and **in your Stripe balance** (*as of hh:mm*, "Stripe's figures") as separate numbers; the
*"Payouts, instant payouts, disputes and tax forms are in your Stripe dashboard →"* link; the charges
list; a statement for this month. Nowhere: "available" as the ticking number, "what you see, you
have", a percentage.
```sh
pnpm --filter @ever-pay/dashboard e2e -- payee-home.spec.ts
```

## Scenario 2 — the payer sees the next charge first and edits a pipe (US2)
*Dev login* as `acme@example.com`.
Expected: *"next charge: $120.00 at hh:mm · charged today · this week"*; the card with brand, last 4,
*change*, and the mandate text verbatim; the cadence and failure behaviour in words; flows with
pause / resume / rate / close and reasons. In the pipe editor, choosing `stripe_cash_balance` shows
its note and *"needs BALANCE_PIPES — cannot be used until the deployment turns it on"*; saving
returns `409 pipe_requires_flag`; choosing `payout_control: ever_triggered` shows *"Ever directs
release from the payee's account"*; every fee reads per second and per hour.
```sh
pnpm --filter @ever-pay/dashboard e2e -- payer-home.spec.ts pipe-editor.spec.ts
```

## Scenario 3 — the developer view (US3)
Create a restricted key with scopes and an agent-tagged key; add a webhook endpoint; pause the seed
flow; see `flow.paused` in the event inspector, the delivery in the endpoint's log, *replay* it; the
request log shows the pause; create a test clock and advance it 30 days; run *simulate charge fail*;
switch test/live.
```sh
pnpm --filter @ever-pay/dashboard e2e -- developer.spec.ts
```

## Scenario 4 — hosted pages (US4)
```sh
curl -s -X POST "$EVER_PAY_API/v1/payees/$PAYEE/connect/sessions" -H "Authorization: Bearer $SK" -H 'Idempotency-Key: c1' -d '{"return_url":"http://localhost:9999/back"}'
```
Open the returned `url` (`/p/connect/cs_…` on the fake rail), press *Connect (test)*. Expected: the
browser lands on `http://localhost:9999/back?session=cs_…&status=complete`; `payee.connected` is in
the event list. Repeat with `…/payment_methods/setup_session` → `/p/save-method/cs_…`: Turnstile (test
site key), the fake card form, the mandate text verbatim, back to `return_url`.

## Scenario 5 — widgets in a plain page and a React page (US5)
```sh
pnpm --filter @ever-pay/widgets build && pnpm --filter @ever-pay/widgets size     # ticker ≤ 12 KB gz
pnpm --filter @ever-pay/widgets e2e                                               # examples/widgets-html + widgets-react
```
Expected: all five elements render inside Shadow DOM with the kit's theme variables; the ticker
agrees with the engine on the shared vectors and never exceeds `stops_at`.

## Scenario 6 — live everywhere, and the stream down (US7)
```sh
pnpm --filter @ever-pay/dashboard e2e -- live.spec.ts stream-down.spec.ts disconnect.spec.ts
```
Expected: values patch in place; a list does not reorder under the pointer; with `/v1/live` blocked
the pages show *"as of hh:mm"* and pause / resume / rate / close still work over HTTPS; disconnecting
the payee's provider account while the page is open updates the state line and brings back the
connect button.

## Scenario 7 — admin and pilot metrics (US6)
Open the admin app (staff dev login). Expected: the pipes catalogue with notes; the mirror check
and its cases (run `cargo run -p ever-pay-server -- reconcile --rail fake --date today` with the
known-wrong fixture to open one); disputes with evidence links; plugins and `/v1/meta`; ledger
verification results; the pilot table H1–H10 with each row's status, including *not measurable on
this pipe* and *needs the survey round*; the audit log listing every action just taken.

## Scenario 8 — the gates
```sh
pnpm --filter @ever-pay/dashboard lighthouse     # ≥ 0.98 on /, /payer, /developer against the scale corpus (just scale)
pnpm --filter @ever-pay/dashboard e2e -- a11y.spec.ts   # axe WCAG 2.2 AA + the pause-control check
node tools/check-vocabulary.mjs                  # no banned word in apps/** or packages/**
```
Expected: all pass; removing the ticker's pause control makes `a11y.spec.ts` fail (known-dirty
control).
