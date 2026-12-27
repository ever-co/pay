# SPDX-License-Identifier: Apache-2.0
# Common tasks. `just` with no argument lists them. `just preflight` is what CI runs.

set shell := ["bash", "-uc"]

default:
    @just --list

# Postgres 17 for tests and local runs (127.0.0.1:55490).
db:
    docker compose up -d postgres

# Everything CI checks: format, lints, licences, guards with their self-tests, tests on real Postgres.
preflight: fmt-check clippy guards test web-check docs-check

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

clippy:
    cargo clippy --workspace --all-targets -- -D warnings

deny:
    cargo deny check licenses bans

# The architecture guards, each proven able to fail first.
guards:
    node tools/check-crate-tiers.mjs --self-test && node tools/check-crate-tiers.mjs
    node tools/check-core-purity.mjs --self-test && node tools/check-core-purity.mjs
    node tools/check-spdx.mjs --self-test && node tools/check-spdx.mjs
    node tools/check-vocabulary.mjs --self-test && node tools/check-vocabulary.mjs
    just openapi-drift

# The committed OpenAPI document must equal a fresh generation.
openapi-drift:
    cargo run -q -p ever-pay-server -- openapi --out target/openapi.fresh.json
    diff -q contracts/openapi/ever-pay.v1.json target/openapi.fresh.json

openapi:
    cargo run -q -p ever-pay-server -- openapi --out contracts/openapi/ever-pay.v1.json

vectors:
    cargo run -q -p ever-pay-server -- vectors --out contracts/vectors/ticker.json

test:
    EVER_PAY_REQUIRE_DB_TESTS=1 cargo test --workspace

web-check:
    if [ -f pnpm-lock.yaml ]; then pnpm install --frozen-lockfile && pnpm -r --if-present test && pnpm -r --if-present build; fi

docs-check:
    bash tools/docs-check.sh

# Run the whole platform locally on the fake rail (dev sign-in on).
serve:
    DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55490/ever_pay EVER_PAY_SECRET_KEY=dev-only-not-a-secret-change-me-0000000000 EVER_PAY_DEV_LOGIN=1 EVER_PAY_DASHBOARD_DIR=apps/dashboard/dist EVER_PAY_ADMIN_DIR=apps/admin/dist cargo run -p ever-pay-server -- serve --migrate

# A secret test key for local work.
dev-key name="dev":
    DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55490/ever_pay EVER_PAY_SECRET_KEY=dev-only-not-a-secret-change-me-0000000000 cargo run -q -p ever-pay-server -- dev-key --name {{name}}

verify-ledger:
    DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55490/ever_pay cargo run -q -p ever-pay-server -- verify-ledger
