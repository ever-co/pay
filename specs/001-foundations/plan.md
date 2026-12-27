# Implementation Plan: 001 — Foundations

**Branch**: `001-foundations` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/001-foundations/spec.md`.

## Summary

Build the repository and the four things every later spec stands on: exact money types
(`ever-pay-core`), a database layer with migrations as data, a transactional outbox and a job queue
(`ever-pay-db`), an append-only, zero-sum, hash-chained ledger with two-phase holds and
`verify-ledger` (`ever-pay-ledger`), and a plugin host that boots with zero plugins and with `hello`
(`ever-pay-plugin-api`, `ever-pay-plugin-host`). The CI guards (tiers, core purity, SPDX, vocabulary,
disabled plugin) make constitution I, II and VI checkable. The approach builds on the matching Ever
Now crates and tools, then extends the ledger with the per-shard hash chain, holds and the account
kinds doc 05 needs (R3).

## Technical Context

**Language/Version**: Rust 1.98, edition 2024, resolver 3 (`rust-toolchain.toml`; root `Cargo.toml`
`[workspace.package]`); Node 24 for the CI guard scripts (`package.json` `engines`), pnpm 10.

**Primary Dependencies**: `sqlx` 0.9 (runtime queries, `postgres`, `migrate`, `time`, `uuid`; no
compile-time `query!` macros against a live database — R4), `tokio` 1, `serde`/`serde_json`,
`thiserror` 2, `time` 0.3, `ulid` 1 + `uuid` 1, `sha2` 0.10 (hash chain), `tracing`, `clap` 4 (the
`ever-pay-server` binary's subcommands), `proptest` 1 (dev). All MIT or Apache-2.0 (`deny.toml`).

**Storage**: PostgreSQL 17 (`docker-compose.yml`, `postgres:17-alpine`, host port 55441).
Money columns `bigint` minor units; rate numerators and nanominor residues `bigint` (the bounds of
doc 04 §2.4 — `num ≤ 10¹⁸ < 2⁶³` and `0 ≤ residue < 10⁹` — make `i64` sufficient, so doc 14's
`numeric(39,0)` is not needed); engine instants `bigint` nanoseconds; ids ULIDs stored as `uuid`.

**Testing**: `cargo test --workspace` with real Postgres — one throwaway database per test
(`ever_pay_test_<ulid>`), `EVER_PAY_REQUIRE_DB_TESTS=1` in CI so a skipped database test fails
(doc 15 §1); `proptest` for the money types (10k cases where the spec says so); every guard script
has `--self-test` with a known-bad fixture; every ledger guarantee has a known-dirty control.

**Target Platform**: Linux containers (amd64/arm64) for the server; contributors on Linux, macOS and
Windows (Git Bash) with Docker.

**Project Type**: Rust workspace — framework crates (T0–T3) consumed by the platform binaries
(T5) and by embedders (doc 03 §2.2).

**Performance Goals**: none owned here beyond keeping the ledger's balance read one row (running
totals, doc 14 §9); the scale corpus generator skeleton (FR-006) is what spec 002 and 004 measure on
(doc 15 §3–§4).

**Constraints**: `clippy::unwrap_used`, `float_arithmetic`, `print_stdout`, `dbg_macro` denied and
`unsafe_code` forbidden workspace-wide (root `Cargo.toml` `[workspace.lints]`); `f64` a
`disallowed-type` in `core`, `ledger`, `engine` (`clippy.toml`); no unbounded channels; MIT/Apache-2.0
only (`deny.toml`); SPDX header on every source file; no upward crate edge, no plugin-to-plugin edge.

**Scale/Scope**: 7 crates touched (`core`, `test-utils`, `plugin-api`, `db`, `ledger`,
`plugin-host`, `plugins/hello`), 5 guard scripts, 1 CI workflow, ≈ 14 tables (ledger, outbox, jobs,
idempotency, audit, account) — the remaining tables of doc 14 arrive with specs 002–005.

## Constitution Check

*GATE: checked before research and re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | Builds only the un-overridable core (T0–T3) and the `hello` reference plugin; the tier guard, the plugin-to-plugin guard and the disabled-plugin build (standing test 7) land in this feature | PASS |
| II. Permissive licences only | `deny.toml` allow-list exists; `cargo deny check licenses bans sources advisories` in `just preflight` and CI; a GPL fixture must fail (US1 AS-3) | PASS |
| III. The money path is privileged | `Money` `i64` minor with checked arithmetic and no float constructor; `Rate` exact rational with the doc 04 §2.4 bounds; `Accrued` `i128` checked multiply then one division; ledger append-only, zero-sum, one currency per entry, hash-chained per shard, corrections as compensating entries; only the engine and rail handlers will hold a ledger connection (plugins cannot obtain one, compile-time) | PASS |
| IV. Rail-neutral by construction | Touches no rail contract (spec 003/005 own them); `core` names no provider — the core-purity guard enforces it | PASS |
| V. Real-time; the stream is never a dependency | The outbox writes the event in the fact's transaction with a gapless per-topic `seq`; nothing is published before commit (US4) | PASS |
| VI. Plain English | `check-vocabulary.mjs` with the full banned list of doc 01 §5 (standing test 9) over `pub` doc comments and `apps/**` strings | PASS |
| VII. Developer experience | Prefixed ULID ids and the event envelope live in `core`; the idempotency table is created here for spec 004 | PASS |
| VIII. Measured performance | Scale corpus generator skeleton (FR-006); no performance claim is made by this feature | PASS |
| IX. Spec first; done = spec + docs + tests | Standing tests 4, 7, 9 and the provider half of 10 exist from this feature; known-dirty controls for every ledger guarantee; tests on real Postgres | PASS |
| X. Self-hostable; compliant by default | `docker-compose.yml` = Postgres and the server (spec 004), so `docker compose up` boots the whole thing; `EVER_PAY_*` env prefix with safe defaults | PASS |
| XI. Honesty in the artefact | `crates/README.md` says which crates are filled | PASS |

**Post-design re-check (after data-model and quickstart)**: PASS — no violation, no complexity
entry. The one deviation from doc 14 (integer widths) is narrower storage proven by doc 04's bounds,
not a principle change.

## Project Structure

### Documentation (this feature)

```text
specs/001-foundations/
├── spec.md              # the feature specification
├── plan.md              # this file
├── research.md          # decisions R1–R8
├── data-model.md        # core types and the foundation tables
├── quickstart.md        # how to run and verify
└── contracts/
    └── crate-interfaces.md   # the public Rust surface other specs build on
```

### Source Code (repository root)

```text
Cargo.toml  rust-toolchain.toml  rustfmt.toml  clippy.toml  deny.toml  biome.json  package.json
justfile                          # db · preflight · verify · fmt · deny · scale (FR-008)
docker-compose.yml                # Postgres 17 on 55441 (FR-008)
.github/workflows/ci.yml          # the preflight gates (FR-007)
tools/
├── check-crate-tiers.mjs         # shared with Ever Now, crate list changed (FR-007)
├── check-core-purity.mjs         # no sqlx/axum/provider names in T0/T1
├── check-spdx.mjs
├── check-vocabulary.mjs          # doc 01 §5 banned list, word boundaries, `vocab-ok` marker
├── check-disabled-plugin.mjs     # deletes a plugin, expects a green build (standing test 7)
└── fixtures/<guard>/             # known-bad inputs for each --self-test
crates/
├── core/src/                     # T0 ever-pay-core: money.rs currency.rs rate.rs instant.rs id.rs
│                                 #    event.rs error.rs provider.rs
├── test-utils/src/               # T0 ever-pay-test-utils: provider, builders, corpus.rs
├── plugin-api/src/               # T1 ever-pay-plugin-api: Plugin, Registrar, capabilities, effects
├── db/                           # T2 ever-pay-db
│   ├── src/                      #    pool.rs migrate.rs outbox.rs jobs.rs testdb.rs
│   └── migrations/               #    core + ledger + outbox + jobs + idempotency + audit SQL
├── ledger/src/                   # T2 ever-pay-ledger: account.rs entry.rs hold.rs chain.rs verify.rs backend.rs pg.rs
├── plugin-host/src/              # T3 ever-pay-plugin-host: registry.rs lifecycle.rs services.rs apply.rs
├── plugins/hello/                # T4 the reference plugin: one route, one migration
├── server/src/                   # T5 the `ever-pay-server` binary: main.rs, cli/{migrate,verify_ledger,plugins}.rs
└── integration-tests/tests/      # T6 standing_04_ledger_guarantees.rs, outbox_jobs.rs, plugin_host.rs
```

**Structure Decision**: the layout is the root `Cargo.toml` as committed (tier comments T0–T6) and
doc 03 §2. This feature fills `core`, `test-utils`, `plugin-api`, `db`, `ledger`, `plugin-host` and
`plugins/hello`, and gives `server` its first three subcommands (`migrate`, `verify-ledger`,
`plugins dump`). Core and ledger tables live in `crates/db/migrations/` (doc 14 header); a plugin's
tables live in its own `MigrationSet` and schema `p_<plugin>`. Standing tests are named
`standing_NN_<name>.rs` so the ten of doc 15 §2 can be counted by a glob.

## Complexity Tracking

No constitution violation to justify.
