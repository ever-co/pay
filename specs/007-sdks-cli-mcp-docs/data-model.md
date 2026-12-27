# Data Model: 007 — SDKs, CLI, MCP server, docs site

*Design for [plan.md](plan.md). This feature stores nothing new in Postgres: the SDKs and the CLI
carry the API's objects (`mvp-surface.md`), the MCP server reuses spec 004's mandates, approvals and
request-log store. What it defines are the **types** every surface shares and a few client-side
shapes.*

## 1. Wire types (`crates/types`, `ever-pay-types`, T0) and their TypeScript twins

One Rust module per `mvp-surface.md` object; `serde` field names are the wire names; `utoipa::ToSchema`
behind a `schema` feature so `crates/api` derives the OpenAPI document from the same structs.

| Type | Wire shape (mvp-surface) | TS (`@ever-pay/sdk`) | Rules |
|---|---|---|---|
| `Money` | `{amount:"29.06", currency:"USD", minor:2906}` | `{ amount: string; currency: string; minor: number }` | `amount` is a decimal string; `minor` an integer; no float |
| `Rate` / `RateExact` | `{amount, currency, per}` + `rate_exact {num, den}` (strings) | `{ amount: string; currency: string; per: string }`, `{ num: string; den: string }` | `num`/`den` as strings so no JS precision is lost |
| `Fee` | `fees.ever {per_second, per_hour, currency, rate_exact}`, `application`, `surcharge`, `rail[] {event, amount, currency, paid_by, note}` | `{ perSecond: string; perHour: string; currency: string; rateExact: RateExact }` | **no field holds a percentage, basis points or a rate of a rate** (spec 004 FR-038; type-level test) |
| `Sync` | `{flow, settled, residue_nano, rate, currency, state, settled_through, stops_at, server_now}` | same, camel-cased | the ticker's only input (doc 04 §9) |
| `Pipe`, `Payee`, `PayeeBalance`, `Payer`, `PaymentMethod`, `Flow`, `Charge`, `Checkpoint`, `Event`, `ConnectSession`, `SetupSession`, `Mandate`, `Approval`, `ApiKey`, `WebhookEndpoint`, `TestClock`, `Meta`, `List<T>` | as `mvp-surface.md` | generated (perseid) + polished names | every object: `id`, `object`, `created`, `livemode`, `metadata` |
| `Problem` | RFC 9457 `{type, title, status, detail, slug, param?, …extra}` | `EverPayError` subclasses by `slug` | `contracts/sdk-surface.md` §3 |

The SDKs camel-case field names (`settledThrough`); the wire stays snake_case; the TS layer maps
both ways and the round-trip test (`crates/sdk-rust/tests/schema_roundtrip.rs`) proves the Rust side.

## 2. SDK client state

| Item | Shape | Rules |
|---|---|---|
| `EverPayOptions` | `{ version?, testClock?, apiBase?, maxRetries?, timeoutMs?, fetch? }` | `version` → `Ever-Pay-Version`; `testClock` binds created objects; `apiBase` default `https://pay-api.ever.co` |
| `RequestOptions` | `{ idempotencyKey?, expand?, signal? }` | an `Idempotency-Key` is sent on every `POST` — the caller's, or a generated UUID v4 reused across the SDK's own retries |
| Retry policy | 3 attempts on `429`, `5xx` and network errors; exponential backoff with jitter; `Retry-After` honoured | the same idempotency key on every attempt (spec 007 edge case) |

## 3. MCP shapes (`crates/plugins/mcp`)

| Entity | Fields | Rules |
|---|---|---|
| `Tool` | `name`, `description` (hand-curated, plain English), `inputSchema` (from the OpenAPI operation), `restTwin` (method + path), `scope`, `approval` (`none · above_mandate · always · blocked`), `availability` (`mvp · balance_pipes · later · test_mode`) | registered only when `availability` is met and the twin route exists (`contracts/mcp-tools.md`) |
| `ToolsList` | `{tools[], ttlMs: 3600000, cacheScope: "server"}` | deterministic order (by name); identical bytes for identical deployments |
| `InputRequired` | `{resultType:"input_required", inputRequests:[{kind:"url", url: confirmation_url, approval: "apr_…", expires_at}]}` | wraps spec 004's `403 confirmation_required`; one approval object, one expiry |
| Retry | the client resends the call with `inputResponses: {approval_token}` | used once; an expired or used approval answers spec 004's problem for it, mapped to an MCP tool error |
| Tool-call log row | `{at, key_id, mandate_id?, tool, rest_twin, status, problem_slug?, approval_id?}` | written to spec 004's request-log store with `source = mcp`; no argument values that carry a secret |

**Approval state** (spec 004's `ever_pay_approval`, reused): `requested → granted → used` or
`requested → expired`; a granted approval is used once.

## 4. CLI configuration (`crates/server/src/cli`)

| Item | Where | Rules |
|---|---|---|
| Profile file | `$XDG_CONFIG_HOME/ever-pay/config.toml` (Windows `%APPDATA%\ever-pay\config.toml`) | `[profile.default] api_base, key_ref`; the key itself in the OS keychain when available, else the file with `0600` permissions |
| Environment | `EVER_PAY_KEY`, `EVER_PAY_API_BASE` | override the profile; the ten-line integration reads `EVER_PAY_KEY` |
| `listen` session secret | printed at start, held in memory | signs forwarded events with Standard Webhooks headers; never written to disk |
| Fixture file | JSON `{fixtures:[{name, path, method, params}]}` | `${name:path}` resolves an earlier response field |

## 5. Docs artefacts (`apps/docs`)

| Artefact | Source | Rule |
|---|---|---|
| Reference | `contracts/openapi/ever-pay.v1.json` | Scalar, three columns, curl / TypeScript / Rust samples (Python, Go later) |
| Pipes page | `contracts/pipes/notes-catalogue.v1.json` | generated at build; one row per setting value with its note and flags |
| `.md` twin | every page | `<link rel="alternate" type="text/markdown">` on the HTML page |
| `/llms.txt` | the sidebar + an *Instructions for agents* section | H1, blockquote summary, H2 link lists, *Optional* section (llmstxt.org) |
| `/.well-known/skills/index.json` | `ever-pay-integrate` skill | agentskills.io index shape |
| Search index | the docs build | read by `ever_pay_search_docs` and `pay docs <topic>` |
