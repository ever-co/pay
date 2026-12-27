# Quickstart: 008 — Ever Now integration on `stripe_direct`

*How to run and verify the integration end to end. Shapes: [data-model.md](data-model.md); the
mapping: [contracts/paymentrail-mapping.md](contracts/paymentrail-mapping.md); the tests:
[contracts/contract-tests.md](contracts/contract-tests.md). Routes:
[`../004-api-and-developer-surface/contracts/mvp-surface.md`](../004-api-and-developer-surface/contracts/mvp-surface.md).*

## Prerequisites
- Specs 001–005 built far enough that `docker compose up` serves the API on the fake rail (spec 004
  quickstart) — this feature adds no service of its own.
- A checkout of `ever-co/now` beside this one (`../now`), Node 24 + pnpm 10, Docker.
- Nightly / Stripe TEST runs only: a Stripe TEST platform key in `EVER_PAY_STRIPE_SECRET_KEY` and a
  TEST Standard account connected by OAuth (spec 005 quickstart).

## Scenario 1 — the contract tests on the fake rail (FR-081, US1)
```sh
docker compose up -d                                  # Ever Pay server + Postgres, fake rail
export EVER_PAY_API_URL=http://localhost:8080 EVER_PAY_RAIL=fake
export EVER_PAY_KEY=$(cargo run -q -p ever-pay-server -- dev-key --account "Ever Now" --platform)
cargo test --manifest-path examples/ever-now-rail/Cargo.toml
```
Expected: CT-01 … CT-10 and CT-12 pass (CT-11 is Stripe-only and skips with a note on the fake rail).
CT-01 shows the slot's numbers: reservation $126.00, capture $126.00, application fee $18.00, final
checkpoint gross $120.00 / application $12.00 / surcharge $6.00 / Ever $0.00.

## Scenario 2 — adoption by reference by hand (FR-082)
```sh
curl -s $EVER_PAY_API_URL/v1/payers/pyr_…/reservations/adopt -u $EVER_PAY_KEY: \
  -H 'Idempotency-Key: now:demo:1' -H 'Content-Type: application/json' \
  -d '{"rail":"fake","rail_ref":"auth_demo_1","amount":{"amount":"126.00","currency":"USD"},"payee":"pye_…"}'
```
Expected: a `reservation` with `adopted_from: "auth_demo_1"`, `status: "adopted"` and the rail's
`expires_at`; the same call with `"amount":"125.00"` → `409 reservation_amount_mismatch`.

## Scenario 3 — Ever Now on Ever Pay (US2, in `ever-co/now`)
```sh
cd ../now
export EVER_NOW_PAYMENTS_PROVIDER=ever-pay EVER_PAY_API_URL=http://localhost:8080 EVER_PAY_KEY=…
cargo test -p ever-now-integration-tests --test rank_claim_money_moves --test checkout_money_completion
pnpm -C apps/web e2e -- money-path.spec.ts money-truth.spec.ts outbid-rebid.spec.ts payout-tiers.spec.ts
export EVER_NOW_PAYMENTS_PROVIDER=stripe && pnpm -C apps/web e2e -- money-path.spec.ts   # the old rail still selectable
```
Expected: the suites pass with `ever-pay` selected (their ledger assertions read Ever Pay's charges
and checkpoints through the provider-parameterised twin, R9) and still pass with `stripe`; "payout"
in the suites is the seller's own Stripe payout, mirrored.

## Scenario 4 — the live meter (US3)
Open a running slot in Ever Now's web app with the stream connected, then with Ever Pay's `/v1/live`
blocked in the browser's network panel. Expected: the seller's meter ticks *earned* to the second,
rounded down, and stops at `stops_at` (the slot end or the cap); the buyer's side shows a summary;
with the stream blocked the number freezes with "as of hh:mm:ss" and never runs past `stops_at`; the
island's values match the shared vectors (spec 002 US7).

## Scenario 5 — Stripe TEST nightly
```sh
EVER_PAY_RAIL=stripe cargo test --manifest-path examples/ever-now-rail/Cargo.toml -- --include-ignored
```
Expected: all twelve tests pass against Stripe TEST, including CT-05 (no authorization held past
4 d 18 h on a Visa test card) and CT-11 (the seller's own payout mirrored, `POST …/payouts` refused).
