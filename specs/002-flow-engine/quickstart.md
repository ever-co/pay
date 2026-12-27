# Quickstart: 002 — Flow engine

*How to run and verify this feature. Commands and expected outcomes only. Shapes:
[data-model.md](data-model.md); interfaces: [contracts/engine-math.md](contracts/engine-math.md).*

## Prerequisites
Spec 001's quickstart passes (`just db`, `just preflight`). `EVER_PAY_DATABASE_URL` points at the
dev database (port 55441). The API is not needed: every scenario below runs through the
engine's own tests; spec 004's quickstart repeats the headline ones over HTTP.

## Scenario 1 — exact accrual (US1; standing test 1)
```sh
cargo test -p ever-pay-engine --test standing_01_accrual_exactness
cargo test -p ever-pay-engine --test props_checkpoint
```
Expected: $120/h over 872 s accrues **2,906,666,666,666** nanominor; the display is **earned $29.06**
(rounded down); a checkpoint books **$29.06** with residue **666,666,666**; over 10k random segment
histories and checkpoint instants, Σ checkpoints + final residue equals one exact evaluation and the
cents alone are within one cent.

## Scenario 2 — transitions (US2)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test engine_transitions
```
Expected: every row of doc 04 §4's transition table; pausing a paused flow is a no-op; a pause and a
rate change at one instant leave one stored boundary and no zero-length segment; a lower rate is
always accepted, a higher one needs payer authority or mandate headroom, a past `effective_at` is
refused; a closed flow refuses intervals and heartbeats.

## Scenario 3 — the guarantee (US3; standing test 2)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test standing_02_guarantee
```
Expected (balance pipe, fees zero): $60.00 and flows at $60/h + $120/h → both pause at exactly
`now + 20 min` (`underfunded`), payees **$20.00** and **$40.00**, payer available **$0.00**; with
$100.00 → `now + 2,000 s`, payees **$33.33** and **$66.66**, payer available **$0.01**; a job run
4 s late still ends the segments at `t_exhaust`; a funding after exhaustion resumes nothing until the
next `resume` (`clock`) or heartbeat (`heartbeat`); the 1,000-run race keeps `Σ unbooked ≤ available`
and ends with `0 ≤ available < k¢`. Direct pipe: a declined next-block authorization pauses at the
**block end**, the captured amount equals the block's accrual to the cent, and a later authorization
flips `funded` without resuming anything.

## Scenario 4 — heartbeat flows (US4)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test time_heartbeat
```
Expected: lease 60 s with heartbeats every 20 s keeps accruing; when heartbeats stop the segment ends
at `last + 60 s` (`lease_expired`) even with a late sweeper; the next heartbeat opens a segment from
its arrival; the gap is unpaid and visible on the flow's segments.

## Scenario 5 — reported intervals (US5)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test time_reported
```
Expected: in-window, non-overlapping intervals are priced at the rate in force; overlap, future and
out-of-window intervals are refused with reasons; the uncovered part books to `owed`; an interval
before `settled_through` is a signed late entry and `settled_through` does not move back.

## Scenario 6 — caps, sessions, schedules (US6)
```sh
cargo test -p ever-pay-engine --test props_cap
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test engine_limits
```
Expected: `t_cap` rounded up to the nanosecond; the final checkpoint is exactly the cap (gross of
fees); `ends_at` closes there; `max_session` pauses at `session_start + max` and clears only on a
resume or heartbeat; a rate change reschedules `t_cap`; a cap below current accrual is refused.

## Scenario 7 — the sync and the shared vectors (US7)
```sh
cargo run -p ever-pay-engine --example gen_vectors -- --check   # regenerates in memory and diffs contracts/vectors/accrual-sync.v1.json
cargo test -p ever-pay-engine --test vectors
```
Expected: no diff; the engine agrees with every vector to the nanominor, including `$29.06` →
`$31.06` sixty seconds later → clamped at `$245.36` at `stops_at`. Spec 006 runs the same file through
`packages/runtime/live`.

## Scenario 8 — the algebra (US8; the seven laws)
```sh
cargo test -p ever-pay-engine --test laws
```
Expected (10k cases each): conservation, linearity of net rate, split exactness (`Σ post_j = post`),
fee composition (payee `= floor(Σgross × (1 − φ))`; legs never negative; the worked example of doc
04 §3.4: $28.91 / $0.15 and $28.62 / $0.29 / $0.15), checkpoint invariant and frontier order, effective-time determinism,
never advance. The pool example: $15.00 → pool $12.75, fee $2.25, members $6.39 / $3.18 / $3.18.

## Scenario 9 — never advance and replay (standing tests 3 and 10, engine half)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test standing_03_never_advance
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test standing_10_parity_engine
```
Expected: an unnamed posting into `payee:*:available:*` is refused and every named row still posts;
the same scenario run twice under `FixedProvider` produces byte-identical entries, and the control that
lets one write call `now()` breaks the comparison.

## Scenario 10 — budgets on the corpus (FR-018)
```sh
cargo bench -p ever-pay-engine --bench accrual
just scale && just measure engine
```
Expected: numbers recorded with the corpus named (100k flows, 10k payers, power-law $5/h–$1,000/h)
against doc 15 §4's budgets — accrual read < 50 µs for 1,000 segments; sweep ≥ 300 entries/s per
worker; exhaustion booked ≤ 2 s after `t_exhaust` at 10k due/s. A miss is reported, not hidden.
