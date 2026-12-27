# Quickstart: 003 — Pipes and policies

*How to run and verify this feature on the fake rail. Commands and expected outcomes only. Shapes:
[data-model.md](data-model.md); settings and refusals:
[contracts/pipe-settings.md](contracts/pipe-settings.md); traits:
[contracts/rail-and-policy-traits.md](contracts/rail-and-policy-traits.md).*

## Prerequisites
Specs 001 and 002 pass their quickstarts. Every scenario runs on `rail-fake`; Stripe is spec 005.
Balance-pipe scenarios set the flag in the test's own configuration (`EVER_PAY_BALANCE_PIPES=1`); the
default deployment has every flag off.

```sh
export EVER_PAY_REQUIRE_DB_TESTS=1
```

## Scenario 1 — a pipe and its notes (US1)
```sh
cargo test -p ever-pay-integration-tests --test pipes_notes
cargo run -p ever-pay-server -- pipes list          # the default pipe of the dev account (subcommand: spec 004)
cargo run -p ever-pay-server -- pipes notes <pipe>  # one note per setting
```
Expected: a new account's default pipe has the `stripe_direct` settings of spec 003 US1 AS-1 (or
`fake_direct` on a deployment without `rail-stripe`) with one note per setting, including
the payee note (*"…Ever Pay never holds your money…"*); a `stripe_cash_balance` pipe
lists `BALANCE_PIPES` in `flags_required` and a flow naming it is refused `409 pipe_requires_flag`
while the flag is off (the known-dirty control flips the flag and the open succeeds); `ever_triggered`
carries *"Ever directs release from your account"* and `EVER_TRIGGERED_PAYOUTS`; after a `PATCH`,
running flows keep their copied settings and new flows get the new ones.

## Scenario 2 — a card payer charged block by block (US2)
```sh
cargo test -p ever-pay-integration-tests --test direct_reserve
```
Expected (fake direct rail, $120/h, block `PT1H`): a $120.00 authorization on the payee's account at
open; at the block end exactly the accrued amount is captured with the fee legs as the application fee
and the next block is authorized only after the capture; the capture's key is `blk:{flow}:{block}`; a
`P7D` block is refused against a 4 d 18 h horizon; a scripted decline fires `charge.failed` with the
next-action url and pauses the flow at the block end with `charge_failed`, and nothing resumes
until an explicit `resume` (`clock`) or the next heartbeat (`heartbeat`); a $30/h payer gets a 4 h
block ($120.00); `rail_cost_payer: payer` grosses the charge up and shows the surcharge-rules note.

## Scenario 3 — a bank-debit payer charged per window (US3)
```sh
cargo test -p ever-pay-integration-tests --test direct_charge_window
```
Expected: the payer sees *next charge: $X at hh:mm*; at the window's close one debit per payer–payee
pair on the payee's account with the application fee (key `win:{pipe_party}:{window}`); a scripted
failure pauses every flow of the pair with the owed window visible to both; a window below the rail's
minimum rolls forward as the next charge; the 60-day return note is on the pipe.

## Scenario 4 — arrears and prefund on a balance pipe (US4, US5)
```sh
cargo test -p ever-pay-integration-tests --test balance_arrears
cargo test -p ever-pay-integration-tests --test balance_prefund
```
Expected: with `arrears, every: PT10M`, accrual shows as `owed` until the charge succeeds, and
`available` never includes it; with `prefund` (`runway_min: PT8H`, `runway_target: P2D`)
`payer.runway_low` fires once with the amount that restores two days; a 4-business-day replenishment
with `runway_min: PT2H` is refused at validation with the arithmetic; a deposit raises `available` at
the rail's finality, fires `payer.funded`, and exhausted flows wait for their `resume` or heartbeat.

## Scenario 5 — payouts (US6)
```sh
cargo test -p ever-pay-integration-tests --test payouts
```
Expected: on the direct pipe no payout is created, the payee's own payouts are mirrored read-only, and
a payout request answers `409 payouts_are_the_payees_own` with the dashboard link; on a `rail_schedule`
balance pipe `every: PT12H`, `at`, `min_amount`, holds and cliffs are refused "needs `ever_triggered`";
with `EVER_TRIGGERED_PAYOUTS` on, `every: P1D at 18:00` creates one payout when `available ≥
min_amount`, `manual` creates none, a request above `available` is refused with available, unsettled,
pending and owed, and an instant payout is quoted as an amount and the net first.

## Scenario 6 — trust tiers and the loss reserve (US7)
```sh
cargo test -p ever-pay-integration-tests --test trust_tiers
```
Expected: tier-0 card money reaches payees as `pending` and is released after 7 days (tier 1: 2 days;
tier 2: on capture) — before finality it is marked `released_at_risk` and fires
`payee.released_at_risk`; a dispute inside the window recovers from `payer:provisional`, then
`payee:pending`, then `losses:disputes` by funding reference and never from `available`; the monthly
reserve set-aside is 1% of the volume released at risk; US ACH credit is `pending` for 5 banking
days; release happens at the later of the payer-tier and payee-tier instants.

## Scenario 7 — risk gates (US8)
```sh
cargo test -p ever-pay-integration-tests --test risk_gates
cargo test -p ever-pay-plugin-risk-basic                      # includes the compile-fail test
```
Expected: the daily cap, the fourth card of a payer in a day, the sixth new payer from one IP in a day,
a new pair's card funding above $2,000/day in its first 7 days, a prepaid card and a first flow that is
not attended are each refused with a reason; a gate that tries to obtain a ledger handle does not
compile.

## Scenario 8 — conformance, neutrality, reconciliation (standing tests 6 and 8)
```sh
cargo test -p ever-pay-plugin-rail-fake --test conformance
cargo test -p ever-pay-integration-tests --test standing_06_rail_neutrality
cargo test -p ever-pay-integration-tests --test standing_08_reconciliation
```
Expected: the fake rail passes idempotency, economics honesty, neutrality, finality reporting and event
replay; no provider name appears in a `pub` item of the contract crates; a deliberately wrong fixture
opens a reconciliation case and the right one opens none.
