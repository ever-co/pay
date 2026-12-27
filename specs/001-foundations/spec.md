# Feature Specification: 001 — Foundations

**Feature Branch**: `001-foundations` · **Status**: built

**Input**: `docs/03-architecture.md`, `docs/05-ledger-and-money.md`, `docs/14-data-model.md`,
`docs/15-testing-and-quality.md`. The design follows Ever Now's `core`, `db`, `ledger`,
`plugin-api` and `plugin-host` crates.

## Why first
Everything else depends on exact money types, a trustworthy ledger, a database layer with outbox and
jobs, and a plugin host with CI guards that make the tier and licence rules real. This spec builds
the repository and those four things, and nothing a product decision could still change.

## User Scenarios & Testing

### User Story 1 — A contributor clones, builds and verifies in one command (P1)
As a contributor I run `just preflight` on a fresh clone and get the same verdict CI gives.
**Independent test**: a clean machine with Rust, Node 24, Docker: `git clone`, `just db`, `just
preflight` passes; deleting `crates/plugins/hello` still builds.
**Acceptance**:
1. Given a fresh clone, when I run `just preflight`, then fmt, clippy `-D warnings`, `cargo deny`,
   tier/purity/SPDX guards, unit and Postgres tests pass.
2. Given CI, when a crate depends upward or two plugins depend on each other, then the build fails
   with the offending edge named.
3. Given a dependency under GPL, when `cargo deny` runs, then it fails.

### User Story 2 — Money cannot be wrong by type (P1)
As an engineer I cannot construct money from a float, add two currencies, or overflow silently.
**Acceptance**:
1. `Money::from_minor(i64, Currency)` exists; no float constructor compiles; `checked_add` across
   currencies is an error; `i64::MAX + 1` is an error, never a wrap.
2. `Rate::parse({amount:"120.00", currency:"USD", per:"hour"})` yields `num=10, den=3`; an amount
   with a 10th decimal place of a dollar is refused — the **input precision** is `exponent + 7`
   decimal places of the major unit (for USD 10⁻⁹ USD, which is 100 nanominor) while the **internal
   unit** is the nanominor (10⁻¹¹ USD), so every accepted amount is an exact integer of nanominor;
   `per: "month"` is refused with the reason; `per` outside `1 s … 1 week` is refused.
3. `Accrued` arithmetic is `i128` with a **checked multiply, then one integer division**
   (`num.checked_mul(Δ) / den`), never divide-first and never a float. The rate bound is
   `num / den ≤ 10⁶` nanominor/ns, exactly $10,000 per second: a rate of $10,000/s over a ten-year
   segment (`Δ_max = 3.16·10¹⁷ ns`) evaluates; $100,000/s is refused at construction with the bound
   named. Separately, a reduced `num > 10¹⁸` or `den > 10¹⁵` is refused (so `num_max × Δ_max < 2¹²⁷`
   by construction), and a product that would still overflow is an error, never a wrap (doc 04 §2.3,
   §2.4).

### User Story 3 — The ledger cannot lie (P1)
As an operator I can trust that no entry was edited, no entry is unbalanced, and `verify-ledger`
proves it.
**Acceptance**:
1. Given a posted entry, when any `UPDATE`/`DELETE` is attempted, then Postgres raises.
2. Given postings that do not sum to zero or mix currencies, when the transaction commits, then it
   fails (deferred constraint).
3. Given a tampered row, when `ever-pay-server verify-ledger` runs, then it reports the shard and seq.
4. Given the known-dirty controls (one per guarantee), when the test suite runs, then each control
   fails exactly as designed.
5. Holds: `pending → post(partial) | void | expire` behave as specified; a hold posts or voids once.

### User Story 4 — Outbox and jobs are the only way out (P2)
As an engineer, events reach the outside only after commit, and jobs are claimed exactly once.
**Acceptance**: an event row is written in the same transaction as its fact; a crash before commit
leaves no event; two workers claiming jobs with `FOR UPDATE SKIP LOCKED` never run the same job
twice; `run_at` ordering holds.

### User Story 5 — The plugin host boots with zero plugins and with the hello plugin (P2)
**Acceptance**: a zero-plugin build boots; `hello` registers a route and a migration; `/v1/meta`
lists enabled plugins; a plugin cannot obtain a ledger connection (compile-time).

### Edge cases
- Postgres unavailable at boot → the server exits with a clear error, never half-booted.
- A migration from a plugin that is later disabled → its tables stay; the schema is never dropped.
- Currency with exponent 0 or 3 → `exponent()` generic; tests for JPY and KWD.

## Functional Requirements
- FR-001 Repository skeleton per `docs/03 §2` with tier comments in `Cargo.toml`; toolchain files
  shared with Ever Now; `deny.toml` allow-list; SPDX headers enforced.
- FR-002 `ever-pay-core`: `Money`, `Currency` (USD accepted; EUR, GBP as codes), `Rate` (with the
  rate, `num`/`den` and `per` bounds of US2), `Accrued`, `Segment`, ids (ULID, prefixes),
  `EverPayError`, event envelope, the **time-and-id provider** trait (instants widened to
  nanoseconds and ULIDs for every write; a production and a deterministic test implementation —
  doc 04 §2.1, doc 15 §2 test 10), `MoneyCommand` closed enum.
- FR-003 `ever-pay-db`: pool, migrations-as-data, outbox with gapless per-topic `seq`, jobs with
  `(kind, subject)` uniqueness, throwaway test databases, `EVER_PAY_REQUIRE_DB_TESTS`.
- FR-004 `ever-pay-ledger`: accounts, entries, postings, holds, triggers, deferred constraints,
  per-shard hash chain, running balances, `verify`, `LedgerBackend` trait with the Postgres
  implementation.
- FR-005 `ever-pay-plugin-api` and `ever-pay-plugin-host`: `Plugin`, `Registrar`, contributions,
  capabilities, effects `{Money, Event, Job}` applied all-or-nothing, service registry, activation
  order.
- FR-006 `ever-pay-test-utils`: deterministic clock, ULID generator, builders, the scale corpus
  generator skeleton.
- FR-007 CI: `tools/check-crate-tiers.mjs`, `check-core-purity.mjs`, `check-spdx.mjs`,
  `check-vocabulary.mjs` (banned words over `pub` doc comments and `apps/**` strings),
  `check-disabled-plugin.mjs`, each with `--self-test`; `.github/workflows/ci.yml`.
- FR-008 `docker-compose.yml` with Postgres 17 on a non-default port; `justfile` with `db`,
  `preflight`, `verify`, `fmt`, `deny`, `scale`.

## Plugin surface
Creates T0–T3 and the `hello` plugin. Touches no rail or policy contract (002–003 define them).

## Out of scope
Flows (002), policies (003), API (004), any real rail (005), frontend (006).
