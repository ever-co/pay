# Quickstart: 007 — SDKs, CLI, MCP server, docs site

*How to run and verify this feature end to end on the fake rail. Commands and expected outcomes
only. Interfaces: [contracts/sdk-surface.md](contracts/sdk-surface.md),
[contracts/mcp-tools.md](contracts/mcp-tools.md), [contracts/cli.md](contracts/cli.md).*

## Prerequisites
- Spec 001's setup and spec 004's server (`docker compose up` on the fake rail).
- Node 24, pnpm 10; Rust 1.98.

## Setup
```sh
docker compose up -d
export EVER_PAY_API_BASE=http://localhost:8080        # the server's published port in spec 004's compose file
export EVER_PAY_KEY=…            # the restricted test key `cargo run -p ever-pay-server -- dev-key` prints (spec 004)
pnpm install
```

## Scenario 1 — `@ever-pay/sdk` in ten lines (US1)
```sh
pnpm --filter @ever-pay/sdk test -- quickstart
```
Expected: doc 08 §11's TypeScript integration runs against the fake rail — `payees.create`,
`payees.connectSession` (completed through `/p/connect/cs_…` by the test), `flows.open` with an
`idempotencyKey`, `pause`, `setRate`, `resume`, `payees.balance` (`{earned, charged,
provider_balance}`), `close`; a repeated `open` with the same key returns the same flow; the same key
with a different rate throws `IdempotencyKeyReusedError`; opening a flow to an unconnected payee
throws `PayeeNotConnectedError` with `connectUrl`. Then:
```sh
pnpm --filter @ever-pay/sdk typecheck && pnpm --filter @ever-pay/sdk test -- types webhooks retries
```
Expected: no fee type has a percentage field; `EverPay.webhooks.verify` accepts a fresh delivery and
rejects one older than 5 minutes or with a changed body; a `503` is retried with the same
`Idempotency-Key`.

## Scenario 2 — the Rust client shares the server's types (US2)
```sh
cargo test -p ever-pay-client
```
Expected: `schema_roundtrip` passes for every schema in `contracts/openapi/ever-pay.v1.json`; the
Rust quickstart reaches the same end state as Scenario 1.

## Scenario 3 — an agent opens a flow over MCP under a mandate (US3)
```sh
EVER_PAY_REQUIRE_DB_TESTS=1 cargo test -p ever-pay-integration-tests --test mcp_mandate
cargo run -p ever-pay-server -- serve --roles api,worker,mcp &          # prints the MCP listener's URL
npx @modelcontextprotocol/inspector     # connect to that URL with "Authorization: Bearer <agent_… key>"
```
Expected: `server/discover` answers without a session; `tools/list` returns 14 tools (13 + the
test-clock tool) in the same order every time with `ttlMs` and `cacheScope`; an `agent_` key bound to
a mandate opens, pauses, resumes and closes a flow; opening with a cap above
`requires_confirmation_above` returns `input_required` with a dashboard URL — after *Approve* in the
dashboard the retry with the `approval_token` succeeds once and a second retry is refused;
`ever_pay_request_payout` answers that payouts are the payee's own at Stripe; an `sk_` key is
refused; revoking the mandate makes the next call fail at once; every call appears in the developer
dashboard's MCP log.

## Scenario 4 — the CLI tails and triggers (US4)
```sh
cargo run -p ever-pay-cli -- listen --forward-to localhost:4242/webhooks &    # prints the session secret
node examples/connect-and-charge/receiver.mjs --secret <printed secret> &  # verifies with @ever-pay/sdk
cargo run -p ever-pay-cli -- trigger flow.paused
cargo run -p ever-pay-cli -- fixtures examples/connect-and-charge/fixtures.json
cargo run -p ever-pay-cli -- clock create --frozen-time 2026-11-01T00:00:00Z
cargo run -p ever-pay-cli -- clock advance tc_… --to 2026-12-01T00:00:00Z
cargo run -p ever-pay-cli -- pipes notes pipe_…
cargo run -p ever-pay-cli -- docs quickstarts/stream-to-a-contractor
```
Expected: the receiver prints `flow.paused` with a valid signature; fixtures resolve `${name:path}`;
the clock advance fires every webhook of the month; `pipes notes` prints one note per setting.

## Scenario 5 — the docs, for people and machines (US5)
```sh
pnpm --filter @ever-pay/docs build && pnpm --filter @ever-pay/docs test
pnpm --filter @ever-pay/docs serve       # http://localhost:3000/docs
curl -s localhost:3000/docs/llms.txt | head
curl -s localhost:3000/docs/quickstarts/stream-to-a-contractor.md | head
curl -s localhost:3000/.well-known/skills/index.json
```
Expected: Scalar renders the committed OpenAPI with curl / TypeScript / Rust samples; five
quickstarts, Concepts, the Pipes page (one row per setting value with its note), Compliance for
integrators, the plugin-author guide, the changelog; every page has a `.md` twin; `llms.txt` has the
*Instructions for agents* section; the skills index lists `ever-pay-integrate`; the vocabulary lint
passes over `apps/docs/**`.

## Scenario 6 — examples and drift
```sh
pnpm --filter "./examples/*" test        # contractor-timer, connect-and-charge, agent-mcp against the fake rail
docker compose -f examples/self-host/docker-compose.yml up -d && curl -s localhost:8080/v1/meta
tools/regen-sdks.sh --check              # the committed generated code matches the committed OpenAPI
```
Expected: all examples pass; `--check` exits 0, and exits 1 after an OpenAPI change until the
maintainer regenerates.
