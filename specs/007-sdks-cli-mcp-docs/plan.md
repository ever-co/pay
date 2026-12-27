# Implementation Plan: 007 — SDKs, CLI, MCP server, docs site

**Branch**: `007-sdks-cli-mcp-docs` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/007-sdks-cli-mcp-docs/spec.md`. The API every surface
wraps is pinned in
[`specs/004-api-and-developer-surface/contracts/mvp-surface.md`](../004-api-and-developer-surface/contracts/mvp-surface.md).

## Summary

Give people and agents the same capabilities the API has, in their own tools: the TypeScript SDK
`@ever-pay/sdk` (generated, hand-polished, committed; amounts as strings; fees typed as rates with no
percentage field; typed errors from the RFC 9457 slugs; webhook verification; the live client), the
Rust client `ever-pay-client` over shared wire types (`ever-pay-types`), the MCP server as a Rust
plugin over the action layer on MCP spec 2026-07-28 with mandates and `input_required` approvals,
the developer commands of the `pay` CLI, the AsyncAPI document beside the committed
OpenAPI, and the docs site (Docusaurus 3 + Scalar) whose every page is also Markdown with
`llms.txt` and a skills index. The open-source generator path is used (research R2); the MCP server
is Rust, not a generated package (research R4). Python, Go and the mock server are not built yet.

## Technical Context

**Language/Version**: TypeScript 5.9 (strict, ESM) on Node 24 / pnpm 10 for `@ever-pay/sdk`,
`@ever-pay/live` and `apps/docs`; Rust 1.98 / edition 2024 for `ever-pay-types`, `ever-pay-client`,
the `mcp` plugin and the CLI.

**Primary Dependencies**: `utoipa` 5 (OpenAPI 3.1 from the handlers, spec 004); AsyncAPI 3.0 written
by `ever-pay-server openapi --asyncapi` from the event enums in `crates/core/src/event.rs`; **`perseid`**
(Apache-2.0, doc 09 §1) for the TypeScript
client in `packages/runtime/api-client`; `reqwest` 0.12 + `serde` for the hand-written Rust client
(no `progenitor`: it is MPL-2.0, which `deny.toml` does not allow);
`axum` 0.8 for the MCP transport inside the `ever-pay-server` binary; `clap` 4 for the subcommands;
Docusaurus 3 + Scalar's Docusaurus integration (MIT) for the docs; `standardwebhooks`
(MIT, used by Ever Now) as the conformance reference for the verify helper.

**Storage**: none new. MCP tool calls are written to the request-log store spec 004 serves at
`GET /v1/request_logs?source=mcp`; mandates and approvals are spec 004's tables.

**Testing**: the doc 08 §11 quickstart as a CI test for TypeScript and Rust against the fake-rail
server; a schema round-trip test over every OpenAPI schema through `ever-pay-types`; type-level tests
that no SDK fee type has a percentage field; MCP protocol tests (`server/discover`, deterministic
`tools/list`, RFC 9728/8707/9207 checks) and a mandate + approval round trip on real Postgres; CLI
integration tests (`listen` forwards an event the TS helper verifies); docs machine-readability
tests (`.md` twin per page, `llms.txt`, skills index); examples run in CI on the fake rail.

**Target Platform**: Node ≥ 20 and evergreen browsers for `@ever-pay/sdk` (the live client needs
`EventSource`, polyfilled on Node); Linux/macOS/Windows for the `pay` CLI; MCP served at
`pay-mcp.ever.co` by the same binary with role `mcp`; docs at `pay-app.ever.co/docs`.

**Project Type**: libraries (TS, Rust) + an MCP server plugin + CLI subcommands + a static docs site.

**Performance Goals**: none beyond the API's; `tools/list` cached by clients (`ttlMs` 3,600,000,
`cacheScope: "server"`; MCP 2026-07-28 requires both fields; the value is this plan's default);
SDK retries bounded (3 attempts, exponential backoff with jitter, same `Idempotency-Key`).

**Constraints**: every capability in one surface exists in the others (constitution VII); the MCP
server registers a tool only when its REST twin exists; fees are rates, never percentages
(spec 004 FR-038); plain English in tool descriptions, SDK docs and the docs site (standing
test 9); generated code is committed and contributors never need a generator; **publishing** an npm
package, a crate or an MCP Registry listing is a maintainer step (AGENTS.md §2) — CI prepares it
as a dry run.

**Scale/Scope**: ≈ 90 API operations of the MVP surface wrapped twice (TS, Rust); 14 MCP tools
registered in the MVP (13 + the test-clock tool), 4 more later; ≈ 15 CLI subcommands; ≈ 40 docs
pages; 4 examples.

## Constitution Check

*GATE: passed before research; re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | The MCP server is the T4 plugin `crates/plugins/mcp` over the action layer (doc 03 §2), backend plugins 100% Rust; the SDKs and docs are frontend/TS packages outside the server | PASS |
| II. Permissive licences only | perseid Apache-2.0, Docusaurus MIT, Scalar MIT, reqwest/serde MIT/Apache; `progenitor` (MPL-2.0) is not used; commercial generators are not required to build or change the SDKs | PASS |
| III. The money path is privileged | SDKs never expose a float; amounts are strings; the live client is `@ever-pay/live` (BigInt, spec 006); MCP money tools pass through the same authorization and mandate function as REST | PASS |
| IV. Rail-neutral by construction | SDK and tool names are Ever's nouns; provider fields appear only where the API returns them (`connect.provider`, `provider_balance`) | PASS |
| V. Real-time; the stream is never a dependency | `pay.live.subscribe` is optional; every SDK method is HTTPS; MCP has no stream dependency | PASS |
| VI. Plain English | Vocabulary lint over SDK docs, MCP descriptions and `apps/docs/**` | PASS |
| VII. Developer experience, for people and for agents | Generated SDKs pinned to the API version, typed errors, verify helper, curated MCP tools bound to mandates, `.md` for every page, `llms.txt`, CLI listen/trigger/fixtures/clock; a capability in one surface and not another is a bug — `contracts/mcp-tools.md` lists each tool's REST twin | PASS |
| VIII. Measured performance | No performance claim made here | PASS |
| IX. Spec first; done means spec + docs + tests | The quickstart is a CI test; docs are part of done | PASS |
| X. Self-hostable; compliant by default | The CLI, SDKs and MCP take a base URL; `examples/self-host` runs on `docker compose` | PASS |
| XI. Honesty in the artefact | The 402 quickstart is labelled future; tools that are not registered are listed as later, not stubbed | PASS |

**Post-design re-check (after data-model, contracts and quickstart)**: PASS — no violation. The plan
departs from two spec lines toward the constitution: the MCP server is a Rust plugin rather than a
package produced by the generator (FR-041), and the Rust client is hand-written rather than generated
with `progenitor` (FR-042; licence).

## Project Structure

### Documentation (this feature)

```text
specs/007-sdks-cli-mcp-docs/
├── spec.md              # the feature specification
├── plan.md              # this file
├── research.md          # decisions R1–R9
├── data-model.md        # SDK types, MCP tool and approval shapes, CLI config
├── quickstart.md        # run and verify
└── contracts/
    ├── sdk-surface.md   # @ever-pay/sdk and ever-pay-client, mapped to mvp-surface routes
    ├── mcp-tools.md     # every tool: REST twin, scopes, approval rule, MVP or later
    └── cli.md           # every `pay` and `ever-pay-server` subcommand
```

### Source Code (repository root)

```text
contracts/
├── openapi/ever-pay.v1.json      # spec 004 (committed, drift-checked)
└── asyncapi/ever-pay.v1.yaml     # this feature (FR-040)
crates/
├── types/                        # T0 ever-pay-types: the wire types of mvp-surface.md
├── sdk-rust/src/                 # T5 ever-pay-client: client.rs resources/ errors.rs webhooks.rs
├── plugins/mcp/src/              # T4: transport.rs discover.rs tools.rs auth.rs approvals.rs log.rs
└── server/src/cli/               # the one binary: listen.rs trigger.rs fixtures.rs clock.rs pipes.rs
                                  #   flows.rs docs.rs login.rs agent.rs (+ 001/004/005's operator commands)
packages/
├── runtime/api-client/           # @ever-pay/api-client: perseid output, committed
└── sdk/                          # @ever-pay/sdk: client.ts resources/ errors.ts webhooks.ts live.ts; exports "./<yyyy-mm>" of its API version
apps/docs/                        # Docusaurus 3 + Scalar; docs/{quickstarts,concepts,pipes,compliance,plugins,changelog}
│   └── scripts/                  # gen-pipes-page.mjs emit-markdown.mjs
examples/
├── contractor-timer/  connect-and-charge/  agent-mcp/  self-host/
tools/
├── regen-sdks.sh                 # maintainer step; --check in nightly (edge case: generator drift)
└── check-event-names.mjs         # the naming rule over OpenAPI + AsyncAPI (with its listed exceptions)
```

**Structure Decision**: libraries and the docs live in the pnpm workspace; the Rust pieces are
workspace members at the tiers of doc 03 §2 (`types` T0, `mcp` T4, `sdk-rust` T5). The
developer commands are `crates/cli` (`pay`); the operator commands are subcommands of `crates/server`'s
`ever-pay-server` binary. The MCP plugin is mounted by the
composition root only when the `mcp` role runs. Generated TypeScript is committed under
`packages/runtime/api-client/src/generated/`; `@ever-pay/sdk` wraps it with the hand-polished layer.

## Cross-spec dependencies

- Spec 004: the OpenAPI document and its drift guard, `check-fee-fields.mjs`, the action layer
  (FR-030), mandates and approvals (FR-036), `GET /v1/request_logs`, and its handlers
  serialising through `ever-pay-types` (this feature defines the types; spec 004's plan names the crate).
- Spec 006: `@ever-pay/live` (`packages/runtime/live`) re-exported by `@ever-pay/sdk`; the approval page a
  `confirmation_url` points at; the MCP log view.
- Spec 003: `contracts/pipes/notes-catalogue.v1.json` for the docs' Pipes page.
- Spec 008: the Ever Now plugin calls Ever Pay through `ever-pay-client`.

## Complexity Tracking

No constitution violation to justify.
