# Quickstart: 001 — Foundations

*How to run and verify this feature end to end: commands and expected outcomes. Data shapes:
[data-model.md](data-model.md); interfaces:
[contracts/crate-interfaces.md](contracts/crate-interfaces.md).*

## Prerequisites
- Rust 1.98 (installed by `rust-toolchain.toml` on first `cargo` call), Node 24 + pnpm 10, Docker.
- `just` (`cargo install just`), `cargo-deny`.

## Setup
```sh
git clone git@github.com:ever-co/pay.git && cd pay
docker compose up -d db          # Postgres 17 on localhost:55441
just db                          # waits for Postgres, creates the dev database, runs `ever-pay-server migrate`
export EVER_PAY_DATABASE_URL=postgres://ever_pay:ever_pay@localhost:55441/ever_pay
```

## Scenario 1 — preflight gives CI's verdict (US1)
```sh
just preflight
```
Expected: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo deny check licenses bans sources advisories`, the five guards and `cargo test --workspace`
(with Postgres) all pass. Then:
```sh
node tools/check-crate-tiers.mjs --self-test     # each known-bad fixture fails with the edge named
node tools/check-vocabulary.mjs --self-test      # a banned word in a pub doc comment fails
node tools/check-disabled-plugin.mjs hello       # deletes crates/plugins/hello in a temp copy; build stays green
```

## Scenario 2 — money cannot be wrong by type (US2)
```sh
cargo test -p ever-pay-core
```
Expected: `Rate::parse({amount:"120.00",currency:"USD",per:"hour"})` → `num=10, den=3`; a tenth
decimal place of a dollar, `per: "month"`, `per` > 1 week and $100,000/s are refused with the reason;
$10,000/s over a ten-year segment evaluates; `i64::MAX + 1` minor is an error; JPY and KWD tests pass;
the property tests run 10k cases.

## Scenario 3 — the ledger cannot lie (US3; standing test 4)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test standing_04_ledger_guarantees
```
Expected: an `UPDATE` on an entry raises; an unbalanced entry and a two-currency entry fail at
commit; each known-dirty control fails exactly as designed; hold post/void are one-shot. Then tamper
and verify:
```sh
psql "$EVER_PAY_DATABASE_URL" -c "set session_replication_role = replica; update ever_pay_ledger_posting set amount_minor = amount_minor + 1 where entry_id = (select id from ever_pay_ledger_entry order by recorded_at limit 1);"
cargo run -p ever-pay-server -- verify-ledger
```
Expected: exit code 1 and a report naming the shard and the `seq` whose hash no longer matches.
(The `session_replication_role` switch bypasses the append-only trigger on purpose; it needs the
superuser of the dev database and is the tamper the test simulates.)

## Scenario 4 — outbox and jobs (US4)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test outbox_jobs
```
Expected: the event row exists only when its fact committed; a rolled-back transaction leaves none;
two concurrent claimers never run the same job; jobs run in `run_at` order; clock-bound jobs are not
claimed by the real-time claimer.

## Scenario 5 — the plugin host (US5)
```sh
cargo run -p ever-pay-server -- plugins dump                       # hello listed with its route and migration
cargo build -p ever-pay-server --no-default-features               # zero-plugin build boots
cargo test -p ever-pay-plugin-host
```
Expected: `hello` registers one route and one migration; the zero-plugin build boots; a test that
tries to construct a ledger handle from plugin code does not compile (a `trybuild` compile-fail test).
`/v1/meta` returns the same list once spec 004 serves it.

## Scenario 6 — Postgres down at boot (edge case)
```sh
docker compose stop db && cargo run -p ever-pay-server -- migrate; echo "exit=$?"
```
Expected: a one-line error naming the database URL host and port, exit code ≠ 0, no partial state.
