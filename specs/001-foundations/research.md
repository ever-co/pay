# Research: 001 — Foundations

*The decisions behind [plan.md](plan.md): what was chosen, why, and what was rejected.*

## R1. Build on Ever Now's crates and tools

- **Decision**: build on Ever Now's `core` money types, `db` (outbox, jobs, test databases), `ledger`,
  `plugin-api`, `plugin-host`, `realtime`, `test-utils` and the guard scripts (`check-crate-tiers`,
  `check-core-purity`, `check-spdx`), as `ever-pay-*`, then extend them.
- **Rationale**: both are Ever products, and the outbox and money-path designs already run in
  production in Ever Now. SPDX headers stay as hygiene.
- **Alternatives considered**: writing the crates fresh (rejected: the same design twice);
  depending on Ever Now's crates as a git dependency (rejected: couples two release trains and
  breaks the tier guard's crate list).

## R2. Exact money: `i64` minor, rational rates, `i128` accrual

- **Decision**: `Money { minor: i64, currency }`; `Rate { num: i128, den: u64 }` nanominor per
  nanosecond, reduced, with the input-precision, rate and overflow bounds of doc 04 §2.4; `Accrued`
  `i128` nanominor with a checked multiply then one integer division. No float constructor; `per:
  month` refused.
- **Rationale**: doc 04 §2.2–§2.4 proves `num_max × Δ_max < 2¹²⁷`; the algebra's laws (conservation,
  linearity — doc 18) need exact arithmetic; a balance is rate × elapsed, computed on read; `bigint`
  minor units in Postgres, `rust_decimal` only at the edges.
- **Alternatives considered**: `rust_decimal` everywhere (rejected: $120/h is 3⅓ nanominor/ns and
  no decimal holds it; doc 04 §2.4); minor-per-hour integers (rejected: loses sub-cent accrual and the
  residue carry).

## R3. Own Postgres double-entry ledger, hash-chained per shard

- **Decision**: entries, postings and holds in Postgres; `BEFORE UPDATE OR DELETE` triggers raise;
  a deferred constraint trigger asserts zero sum and one currency per entry at commit; a SHA-256
  chain per shard computed by the single committer holding
  `pg_advisory_xact_lock(hashtext('ledger:' || shard))`; running totals per account updated in the
  same transaction; `verify-ledger` recomputes chains and totals. A `LedgerBackend` trait and
  128-bit ids leave room for a dedicated ledger database later.
- **Rationale**: doc 05 §1–§5; doc 14 §6. Checkpoint volume is tens to low thousands of postings per
  second, inside one Postgres primary; a dedicated ledger database has no SQL and stores no strings,
  so statements and disputes would need a second, reconciled source of truth. One Postgres also keeps constitution
  III's rule that a domain change, its ledger entry and its outbox event commit together.
- **Alternatives considered**: a dedicated ledger database from the start (rejected for the reasons
  above; kept as the exit through `LedgerBackend` and 128-bit ids); an external ledger service
  (rejected: a separate service, so a two-phase commit across services); a single global chain
  (rejected: one hot lock for every payer — doc 04 §6.3 shards by payer id).

## R4. `sqlx` 0.9 with runtime queries

- **Decision**: `sqlx::query`/`query_as` at runtime with typed row structs; migrations embedded as
  data (`MigrationSet`) and applied by `ever-pay-server migrate` and by test databases.
- **Rationale**: builds without a live database (contributors, CI caching, the disabled-plugin build
  of standing test 7); plugins contribute migrations as data (doc 03 §6 "Embedded" mode). `sqlx` is
  Apache-2.0/MIT.
- **Alternatives considered**: `query!` compile-time checking (rejected: needs `DATABASE_URL` or a
  committed `.sqlx` cache per crate, and plugin migrations break the offline cache); `diesel`
  (rejected: synchronous core, heavier DSL; no gain for a schema this small).

## R5. Outbox with a gapless per-topic sequence; jobs with `(kind, subject)` uniqueness

- **Decision**: `ever_pay_outbox(topic, seq)` unique, `seq` assigned under a per-topic advisory lock
  inside the fact's transaction; jobs claimed with `FOR UPDATE SKIP LOCKED`, one row per
  `(kind, subject)` (an upsert re-derives `run_at`), a nullable `test_clock_id` so clock time and real
  time never share a queue.
- **Rationale**: constitution V; doc 14 §7; doc 15 standing test 10; the same outbox design as Ever Now.
  A gapless `seq` is what lets SSE resume with `Last-Event-ID` (spec 004 US3).
- **Alternatives considered**: `LISTEN/NOTIFY` only (rejected: not durable); a message broker
  (rejected: constitution X — `docker compose up` is the server plus Postgres, nothing else).

## R6. Guards as Node scripts with self-tests

- **Decision**: `tools/check-*.mjs`, each with `--self-test` against `tools/fixtures/<guard>/`;
  `check-vocabulary.mjs` carries the full banned list of doc 01 §5 with word boundaries and an inline
  `vocab-ok` marker.
- **Rationale**: identical tooling to Ever Now (R1); Node 24 is already required for the frontend;
  a guard without a known-bad fixture proves nothing (constitution IX: every absence assertion has a
  known-dirty control).
- **Alternatives considered**: `cargo-deny` alone for tiers (rejected: it checks licences and bans,
  not tier direction); Rust `xtask` (rejected: the vocabulary lint must also read `apps/**` strings).

## R7. One time-and-id provider for every write

- **Decision**: `TimeIdProvider` in `core` (exists: `crates/core/src/provider.rs`) supplies `now`
  and ULIDs; production uses the transaction clock widened to nanoseconds plus a random ULID source;
  tests use `FixedProvider` (deterministic). Every crate that writes takes the provider; nothing calls
  `now()` or `Ulid::new()` directly — a lint-by-grep in `check-core-purity.mjs` and the parity
  control of standing test 10 enforce it.
- **Rationale**: doc 04 §2.1; doc 15 §2 test 10 (byte-identical replay under a test clock).
- **Alternatives considered**: `chrono::Utc::now()` with mocking (rejected: cannot make ids
  deterministic; leaks into plugins).

## R8. Postgres port, env prefix and the `ever-pay-server` binary

- **Decision**: compose maps Postgres to host port 55441 (`EVER_PAY_PG_PORT`), the database URL is
  `EVER_PAY_DATABASE_URL`; operator commands are subcommands of the one `ever-pay-server` binary in
  `crates/server`.
- **Rationale**: constitution X (one env prefix); Ever Now uses 55440 (`ever-co/now`
  `docker-compose.yml`), so 55441 lets both run on one machine; one binary serves and operates
  (`serve | migrate | verify-ledger | openapi | dev-key | pipes`).
- **Alternatives considered**: a separate crate for the operator commands (rejected; the `ever-pay-cli`
  crate is for the developer commands of spec 007).
