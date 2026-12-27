# Research: 007 — SDKs, CLI, MCP server, docs site

*Research for [plan.md](plan.md). The evidence lives in docs 08–09; each decision points to it
rather than repeating it. No `NEEDS CLARIFICATION` remained.*

## R1. One contract, every surface: OpenAPI 3.1 from utoipa, AsyncAPI 3.0 from the event enums

- **Decision**: the committed `contracts/openapi/ever-pay.v1.json` (spec 004) is the source of every
  SDK and of the MCP tool schemas; `contracts/asyncapi/ever-pay.v1.yaml` is written by
  `ever-pay-server openapi --asyncapi` from `crates/core/src/event.rs`, documenting webhooks and the SSE
  `sync`/`event` messages with the HTTP binding plus one message schema per `event:` type; the event
  naming rule and the no-percentage rule run over both documents.
- **Rationale**: doc 09 §1; utoipa + utoipa-axum with a CI drift check; AsyncAPI has no official SSE
  binding, so HTTP binding + message schemas; spec 007 FR-040.
- **Alternatives considered**: `aide` (schemars-based; rejected: spec 004 already uses utoipa 5);
  hand-written AsyncAPI (rejected: drifts from the enums).

## R2. The generator: the open-source path, generated code committed

- **Decision**: the evaluation runs on the open-source options; **`perseid`** generates the
  TypeScript client into `packages/runtime/api-client` (committed); `@ever-pay/sdk` is the hand-polished
  layer over it; Python and Go use the same generator later. Commercial generators are not trialled
  (they need commercial accounts).
- **Rationale**: commit the generated code so contributors never need a generator; perseid comes from
  a Rust/utoipa API like ours (doc 09 §1) and is Apache-2.0; commercial generators would bar
  contributors.
- **Alternatives considered**: commercial generators (hosted or CLI; commercial licences);
  `openapi-generator` (free, quality varies — kept for community languages).

## R3. The Rust client is hand-written over shared wire types

- **Decision**: `ever-pay-types` (new T0 crate) holds the serde wire types of `mvp-surface.md`; the
  API serialises through them and `ever-pay-client` (T5) is a thin hand-written `reqwest` layer over
  the same types; a test round-trips every OpenAPI schema through both.
- **Rationale**: doc 09 §1 (a first-party crate that shares the server's domain types); spec 007 US2.
  `progenitor` is MPL-2.0 and its client crate would fail `deny.toml`'s allow-list
  (constitution II).
- **Alternatives considered**: progenitor with a `deny.toml` exception (rejected: the constitution
  allows narrow named exceptions, but a runtime dependency of a published client is not narrow);
  generating Rust with perseid (it does not target Rust — doc 09 §1 lists Node/Python/Go/Java/C#).

## R4. The MCP server is a Rust plugin over the action layer

- **Decision**: `crates/plugins/mcp` implements MCP spec 2026-07-28 inside the `ever-pay-server` binary
  (role `mcp`, host `pay-mcp.ever.co`); each tool calls the same `ever-pay-action` action as its REST
  twin; tool descriptions are hand-curated and the input schemas come from the OpenAPI document.
- **Rationale**: constitution I (the MCP server is a plugin; backend plugins are 100% Rust) and VII
  (one action layer); doc 03 §2 (`mcp/` — the MCP server as a plugin over the action layer);
  "generated from OpenAPI" applies to the tool schemas, so the MCP server is not a package produced
  by the generator of spec 007 FR-041.
- **Alternatives considered**: a generated TypeScript MCP package (would be a second
  implementation of authorization outside the action layer); one tool per endpoint (rejected:
  doc 08 §8 — curated tools).

## R5. MCP 2026-07-28: stateless, OAuth resource-server rules, agent keys, MRTR approvals

- **Decision**: `server/discover` with version and capabilities in `_meta`, no `Mcp-Session-Id`;
  RFC 9728 metadata at `/.well-known/oauth-protected-resource` pointing at Rauthy (`auth.ever.co`)
  as the authorization server; RFC 8707 `resource` enforced, RFC 9207 `iss` validated, `scope` hints
  with `insufficient_scope` step-up; scopes `read`, `flows:write`, `money:write`, `payouts:write`,
  `admin`; `agent_`-tagged restricted keys as the only bearer alternative, refused for `sk_` and for
  untagged keys from the first release; a call above the mandate returns `resultType:
  "input_required"` with the dashboard approval URL, and the retry carries the `approval_token`;
  `tools/list` deterministic with `ttlMs`/`cacheScope`.
- **Rationale**: doc 08 §8; spec 007 FR-043. Whether Rauthy serves Client ID Metadata Documents is
  not verified yet.
- **Alternatives considered**: MCP 2025-11-25 with sessions (rejected: the 2026-07-28 revision
  removed them); a window for untagged keys before a dated cut-over (rejected: a new server has no
  installed base of untagged keys to migrate, so the cut-over date is the first release).

## R6. The ≈ 16 tools, of which 14 are registered in the MVP

- **Decision**: register the tools whose REST twin exists in the MVP surface (12 core tools,
  `ever_pay_request_payout` answering that payouts are the payee's own on `stripe_direct`, and the
  test-mode clock tool); `ever_pay_get_runway`, `ever_pay_fund_payer` (balance pipes),
  `ever_pay_get_receipts` and `ever_pay_pay_for` (later) register when their routes land.
- **Rationale**: constitution VII (every tool has a REST equivalent); ≈ 14 core tools plus `pay_for`
  and `get_receipts` = the spec's ≈ 16.
- **Alternatives considered**: registering all tools with "not available" answers (rejected: a tool
  without a twin is the bug constitution VII names; honesty, XI).

## R7. The CLI is a program of its own; `listen` rides the live stream

- **Decision**: every developer command is a subcommand of `pay` (`crates/cli`, crate `ever-pay-cli`);
  `listen --forward-to` subscribes to `/v1/live?topics=account` and forwards each thin event to the
  local URL signed with a per-session secret it prints at start (Standard Webhooks headers);
  `trigger` performs the REST sequence that produces a real test-mode event; `fixtures` uses
  `${name:path}` references; `login` stores a key (no browser pairing in the MVP); `sandbox
  create` waits for a route.
- **Rationale**: doc 09 §5 (the server is `ever-pay-server`, so `ever-pay` is free for the CLI); doc 08 §6. The live stream carries only public fields, and a thin event is public by design (doc
  08 §4), so forwarding needs no new route.
- **Alternatives considered**: a temporary webhook endpoint per `listen` (rejected: the server cannot
  reach a developer's `localhost`); developer subcommands inside the server binary (replaced by the separate `ever-pay-cli`
  crate).

## R8. Docs for people and machines

- **Decision**: Docusaurus 3 with Scalar for the reference over the committed OpenAPI; five
  quickstarts (doc 08 §10); Concepts (doc 02 edited); a Pipes page generated from the notes catalogue;
  Compliance for integrators (doc 11 distilled); the plugin-author guide; a post-build step that emits
  a `.md` twin for every page, `/llms.txt` with *Instructions for agents* and
  `/.well-known/skills/index.json` with a `ever-pay-integrate` skill; a changelog per API version.
- **Rationale**: doc 08 §10; doc 09 §6; the llmstxt.org format; the agentskills.io index; Scalar is
  MIT with a Docusaurus integration. The "Pay for an API by the second" quickstart uses a heartbeat
  flow; the 402 challenge is not built yet and is labelled so.
- **Alternatives considered**: Redoc (rejected: no try-it client); a hand-rolled docs site (rejected:
  Ever One already runs Docusaurus 3 — doc 09 §6).

## R9. Publishing is a maintainer step

- **Decision**: the npm packages, the Rust crate and the MCP Registry entry (`co.ever.pay/mcp`, DNS
  proof for `ever.co`) are prepared and dry-run in CI; a maintainer publishes them, never an agent.
- **Rationale**: AGENTS.md §2 (no agent publishes a package); the registry uses `mcp-publisher` with
  DNS or HTTP namespace proof.
- **Alternatives considered**: none — this is a standing rule.
