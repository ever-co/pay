# Feature Specification: 007 — SDKs, CLI, MCP server, docs site

**Feature Branch**: `007-sdks-cli-mcp-docs` · **Status**: built

**Input**: `docs/09-sdks-cli-widgets.md`, `docs/08` §8–11.

## User Scenarios & Testing

### User Story 1 — `@ever-pay/sdk` in ten lines (P1)
**Acceptance**: the TypeScript SDK exposes the surface in `docs/09 §2` (pipes, connect, payment
methods, flows, charges, disputes, agents, receipts, mandates, keys, events, live); amounts are
strings; fees are typed as rates with no percentage field; typed errors from the RFC 9457 slugs;
`idempotencyKey` on every method; webhook verification helper; published with the API version it was
generated for; the quickstart passes as a CI test.

### User Story 2 — The Rust client shares the server's types (P1)
**Acceptance**: `ever-pay-client` uses `ever-pay-types` serde models; a contract test round-trips
every OpenAPI schema through both.

### User Story 3 — An agent opens a flow over MCP under a mandate (P1)
**Acceptance**: the MCP server at the configured host exposes the **≈ 16 tools** of `docs/08 §8`; an
agent key bound to a mandate opens, pauses, resumes and closes a flow; `ever_pay_fund_payer` above the
mandate returns the confirmation flow; `ever_pay_request_payout` requires confirmation by default
(and on a direct pipe answers that payouts are the payee's own at the provider); tool calls appear in
the dashboard log; the docs-search tool answers from the docs site; every tool has a REST equivalent.

### User Story 4 — The CLI tails and triggers (P1)
**Acceptance**: `pay listen --forward-to` delivers signed events locally; `trigger` fires a
real test-mode event; `fixtures` creates objects with `${name:path}` references; `clock create |
advance`; `pipes list | notes`; `docs <topic>`; `agent setup` configures MCP for installed coding
agents; operator commands (`migrate`, `verify-ledger`, `openapi`, `plugins dump`, `dev-key`,
`reconcile`). The developer commands are `pay` (also `ever-pay`); the operator commands are in
`ever-pay-server`.

### User Story 5 — The docs are for people and for machines (P1)
**Acceptance**: Docusaurus site with Scalar reference from the committed OpenAPI; five quickstarts;
Concepts (doc 02 edited); the Pipes page with every setting's note; Compliance for integrators;
plugin-author guide; every page served as `.md`; `/llms.txt` with agent instructions;
`/.well-known/skills/index.json`; changelog per version.

### User Story 6 — Python and Go, and a mock (P2, not built yet)
**Acceptance**: generated SDKs pass the same quickstart tests; `ever-pay-mock` serves the OpenAPI
with example responses for offline tests.

### Edge cases
Generator drift between monthly versions; SDK retries on `429`/`5xx` with the same idempotency key;
MCP sessions with revoked mandates (immediate `403`); a contributor without a commercial generator
licence changes an SDK (the committed code is the source; regeneration is a maintainer step).

## Functional Requirements
- FR-040 OpenAPI 3.1 from utoipa, committed, drift-checked; AsyncAPI 3.0 for webhooks and SSE
  generated from the event enums; the event-naming rule and the no-percentage-fee rule checked over
  both documents.
- FR-041 Generator evaluation on the committed document among **commercial generators and the
  open-source options (`perseid`, `openapi-generator`, `progenitor`)**; decision recorded (research R2);
  TS SDK and MCP package produced by it and hand-polished; **the generated code is committed** so
  contributing never requires the generator.
- FR-042 `ever-pay-client` (Rust) first-party, generated with `progenitor` over the shared types.
- FR-043 `mcp` plugin on **MCP spec 2026-07-28**: stateless, `server/discover`, RFC 9728
  protected-resource metadata, RFC 8414 / PKCE / RFC 9207 `iss`, Client ID Metadata Documents, RFC 8707
  `resource` enforced, `scope` hints; `agent_`-tagged keys as the only bearer alternative with a dated
  cut-over; curated tools (≈ 16, incl. `ever_pay_pay_for`, `ever_pay_get_receipts`,
  `ever_pay_get_next_charge`), human confirmation through `input_required` multi-round-trip requests
  with one approval object and one expiry; default approval rules for agent keys; deterministic
  `tools/list` with `ttlMs`/`cacheScope`; logging; listing as `co.ever.pay/mcp` in the MCP Registry,
  then the Stripe Directory.
- FR-044 The `pay` CLI (crate `ever-pay-cli`, also installed as `ever-pay`): the developer commands of
  US4; its operator commands are subcommands of the server binary, `ever-pay-server`.
- FR-045 `apps/docs`: Docusaurus 3 + Scalar; `.md` output; `llms.txt`; skills index; the Pipes page
  rendered from the notes catalogue.
- FR-046 `examples/` runnable and CI-tested (doc 09 §7).

## Plugin surface
T4 `mcp`; T5 `cli`, `sdk-rust`; `apps/docs`; `packages/sdk`, `packages/runtime/api-client`.

## Out of scope
The 402 method (011).
