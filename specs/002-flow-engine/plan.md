# Implementation Plan: 002 — Flow engine

**Branch**: `002-flow-engine` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/002-flow-engine/spec.md`.

## Summary

Build the framework core of doc 04 and doc 18: `engine::math`, a pure, property-tested library of
the sixteen primitives (accrual, checkpoint with residue carry, runway and the exhaustion instant,
cap / `ends_at` / session instants, the fee algorithm with Ever's leg as the rounding plug, pool
split, relay laws, one-off payments, schedules with `nothing_until`, bitemporal reversals, limits,
the shared kill switch) and its seven laws as standing property tests; and `engine::pg`, the flow
and segment store whose transitions commit the domain change, the ledger entry and the outbox event
in one transaction under the lock order payer → flow → shard. The engine is pipe-agnostic: a pipe
supplies only the `funded` gate (runway on a balance pipe, a block authorization or window charge on
a direct pipe) and the ledger mapping. The chart of accounts and the typed posting templates of doc
05 §3–§4 land here because the checkpoint is their first user and standing test 3 guards
them. Time sources (`time-clock`, `time-heartbeat`, `time-reported`) and rate models (`flat`,
`scheduled`) are plugins. The live `sync` and 1,000 shared vectors make the TypeScript ticker of spec
006 agree with the engine to the nanominor.

## Technical Context

**Language/Version**: Rust 1.98, edition 2024 (root `Cargo.toml` `[workspace.package]`).

**Primary Dependencies**: `ever-pay-core` (`Rate`, `Accrued`, `Segment`, `TimeIdProvider` — spec 001),
`ever-pay-ledger` (posting, holds, templates), `ever-pay-db` (outbox, jobs), `sqlx` 0.9 runtime
queries, `tokio` 1, `serde`/`serde_json`, `thiserror` 2, `proptest` 1 (dev), `criterion` (dev,
MIT/Apache-2.0, added to `[workspace.dependencies]` for the FR-018 benchmarks). No float anywhere:
`float_arithmetic` is denied workspace-wide and `f64` is a disallowed type in `engine`.

**Storage**: PostgreSQL 17. Tables of doc 14 §4 (`ever_pay_flow`, `ever_pay_segment`,
`ever_pay_checkpoint`, `ever_pay_interval_report`, `ever_pay_schedule(_step)`,
`ever_pay_pool(_member)`, `ever_pay_payment`) plus the parties the flows reference (doc 14 §1, §3).
Rate numerators, nanominor residues and fee-rate numerators are `bigint` (doc 04 §2.4's bounds make
`i64` sufficient — data-model.md); the cap is `cap_minor bigint`; engine instants are
`bigint` nanoseconds; `interval_report.span` is `int8range` with a `btree_gist` exclusion constraint.

**Testing**: `proptest` (10k cases per law, per doc 15 §1) for `engine::math`; real-Postgres
integration and concurrency tests in `crates/integration-tests` (throwaway databases,
`EVER_PAY_REQUIRE_DB_TESTS=1`); the 1,000-vector file shared with `packages/runtime/live`; criterion
benchmarks and the scale corpus (spec 001 FR-006) for FR-018.

**Target Platform**: Linux server (the `ever-pay-server` binary); `engine::math` also builds for any target an
Ever product embeds it in (no I/O, no clock — doc 03 §2.2).

**Project Type**: Rust library crate (`ever-pay-engine`, T2) with plugins (T4).

**Performance Goals** (doc 15 §4, to be measured on the scale corpus — 100k flows, 10k payers,
power-law rates $5/h–$1,000/h — never assumed): accrual read < 50 µs for 1,000 segments; checkpoint
sweep ≥ 300 entries/s per worker, linear in shards; exhaustion booked ≤ 2 s after `t_exhaust` at 10k
due jobs/s.

**Constraints**: the guarantee (constitution III): `Σ unbooked accrual ≤ available` in every committed
state; after exhaustion `0 ≤ available < k¢`; nothing auto-resumes at a funding instant (the
`attended` gate); every effective instant is when money stopped, never when a job noticed; every write
takes its instants and ids from the injected provider; no zero-length segment is stored; rails are
never called from the engine.

**Scale/Scope**: one engine crate (≈ 14 math modules, ≈ 8 store modules), 3 time-source plugins, 1
rate-model plugin, ≈ 12 tables, ≈ 12 job kinds, 1 vector file.

## Constitution Check

*GATE: passed before research; re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | Arithmetic and the guarantee are core; time sources and rate models are plugins behind `ever-pay-time-api` and `ever-pay-policy-api::RateModel`; `time-clock` and `time-reported` added as T4 members; no plugin depends on another | PASS |
| II. Permissive licences only | Only workspace dependencies plus `criterion` (MIT/Apache-2.0) | PASS |
| III. The money path is privileged | Exact rationals and `i128` accrual; checkpoint invariant asserted by trigger and property test; one transaction per transition with the fixed lock order; only the engine posts checkpoints, through typed templates; computed instants floored (exhaustion) or rounded up (cap) as doc 04 specifies; never-advance mutation control | PASS |
| IV. Rail-neutral by construction | The engine reads no pipe for arithmetic and calls no rail; the `funded` gate is an input; the pipe-swap test asserts byte-identical segments | PASS |
| V. Real-time; the stream is never a dependency | A `sync` on every transition and at most once a minute, written to the outbox in the transition's transaction; `stops_at` lets a client clamp with the stream down | PASS |
| VI. Plain English | Public names from doc 18 §6 (net rate, not netflow; "booked", not pane); the vocabulary guard (spec 001) covers `pub` docs | PASS |
| VII. Developer experience | One rate shape (`rate` in, `rate` + `rate_exact` out); effective instants on every event; fees exposed per second and per hour only | PASS |
| VIII. Measured performance | FR-018 budgets measured on the named scale corpus; numbers recorded with the corpus | PASS |
| IX. Spec first; done means spec + docs + tests | Standing tests 1, 2, the engine half of 10, and (with spec 003) 3 live here; known-dirty controls for the never-advance and parity guards; concurrency race of 1,000 runs | PASS |
| X. Self-hostable; compliant by default | No new runtime dependency; balance-pipe behaviour exists in the engine but every balance pipe is flagged off by spec 003 | PASS |
| XI. Honesty in the artefact | Budgets are "to measure", not claims; doc 04 §6.5's "402-class" wording is not followed (spec 004's 409 rule wins) | PASS |

**Post-design re-check**: PASS. Two narrowings of doc 14 (integer widths; `cap_minor`) and one of
doc 04 (fee fractions in parts per million rather than basis points) are exact refinements, not
principle changes. No complexity entry.

## Project Structure

### Documentation (this feature)

```text
specs/002-flow-engine/
├── spec.md              # the feature specification
├── plan.md              # this file
├── research.md          # decisions R1–R9
├── data-model.md        # flow, segment, checkpoint, interval, schedule, pool, payment; gates; jobs; templates
├── quickstart.md        # how to run and verify
└── contracts/
    └── engine-math.md   # the pure functions, the sync shape, the shared vector file
```

### Source Code (repository root)

```text
contracts/vectors/accrual-sync.v1.json   # 1,000 shared vectors (engine ↔ packages/runtime/live)
crates/
├── core/src/{event,id}.rs               # T0: event types and id kinds this feature adds
├── contracts/time/src/lib.rs            # T1 ever-pay-time-api: TimeSource kinds and bounds
├── contracts/policy/src/rate_model.rs   # T1 ever-pay-policy-api: RateModel (cumulative, pure)
├── ledger/src/{chart,templates/}.rs     # T2: chart of accounts and the doc 05 §4 posting templates
├── db/migrations/<ts>_{parties,engine}.sql
├── engine/                              # T2 ever-pay-engine
│   ├── src/math/                        #    accrue checkpoint segments runway limits fees pool relay schedule payment reversal kill_switch netrate
│   ├── src/pg/                          #    ctx flow transitions checkpoint funded read_models
│   ├── src/{gates,sync}.rs
│   ├── src/jobs/                        #    exhaustion cap ends_at session lease periodic_checkpoint block_boundary rate_step mandate_revoked
│   ├── tests/                           #    standing_01_accrual_exactness.rs laws.rs props_*.rs vectors.rs
│   ├── examples/gen_vectors.rs
│   └── benches/accrual.rs
├── plugins/
│   ├── time-clock/                      # T4: default time source, max_session
│   ├── time-heartbeat/                  # T4: lease, heartbeat, sweep
│   ├── time-reported/                   # T4: intervals, reporting window, late entries
│   └── rate-models/                     # T4: features flat, scheduled
└── integration-tests/tests/             # standing_02_guarantee.rs standing_03_never_advance.rs standing_10_parity_engine.rs engine_*.rs time_*.rs
```

**Structure Decision**: as the root `Cargo.toml` (T0–T6) and doc 03 §2.2 — `engine::math` has no I/O
and is what an embedder calls without a database; `engine::pg` takes the caller's transaction. The
posting templates sit in `ever-pay-ledger` (same tier as `engine`, acyclic edge `engine → ledger`) so
that the ledger, not the engine, refuses an unnamed posting into `payee:*:available:*`. Engine tables
live in `crates/db/migrations/` (core tables, spec 001 convention); the party tables the flows
reference are created here and extended by spec 004.

## Complexity Tracking

No constitution violation to justify.
