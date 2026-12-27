# Implementation Plan: 004 — API, events, live stream, test clocks, mandates

**Branch**: `004-api-and-developer-surface` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/004-api-and-developer-surface/spec.md`. The pinned MVP
surface is [contracts/mvp-surface.md](contracts/mvp-surface.md) (this plan references it and never
restates it).

## Summary

Every operation exists once, as a typed action in `ever-pay-action` with one authorization function
(actor → scopes → mandate → ownership), an idempotency contract and an effect set; the REST API
(`ever-pay-api`, axum 0.8 + utoipa 5), the dashboard, MCP and the CLI are thin projections of it
(doc 03 §3). This feature builds that layer and the surfaces around it: accounts, keys and
Rauthy sessions (`ever-pay-auth`); the routes of `mvp-surface.md` with RFC 9457 errors, cursor
pagination, `expand[]`, date versioning, per-key rate limits and a committed, drift-checked OpenAPI
document; thin events with Standard Webhooks delivery, retries, rotation and replay (the `webhooks`
plugin); the live stream from the outbox through a bounded hub to SSE with a deny-by-default
`PublicProjection`; test clocks and simulations whose ledger output is byte-identical to a
real-time run (standing test 10); mandates and approvals; `/v1/meta`; and the `ever-pay-server` binary's
`serve`, `openapi`, `dev-key` and `pipes` subcommands, so `docker compose up` boots the whole
platform on the fake rail. Beyond the core, the MVP surface adds connect, payment-method sessions,
disputes and evidence, keys and state objects; the balance-pipe and composition endpoints are
later.

## Technical Context

**Language/Version**: Rust 1.98, edition 2024 (root `Cargo.toml`); Node 24 for the guard scripts.

**Primary Dependencies**: `axum` 0.8 (`macros`, `http2`), `tower` 0.5 / `tower-http` 0.6 (trace,
CORS), `utoipa` 5 (`axum_extras`, `time`, `uuid`) for OpenAPI 3.1, `sqlx` 0.9 runtime queries,
`tokio` 1 + `tokio-stream` (SSE), `serde`/`serde_json`, `hmac` 0.12 + `sha2` 0.10 + `base64` 0.22
(Standard Webhooks signatures), `subtle` 2 (constant-time compares), `reqwest` 0.12 rustls (webhook
delivery, OIDC), `clap` 4, `rand` 0.9 (key material), an OIDC client for Rauthy (
`auth.ever.co`) from the permissive options (`openidconnect`, MIT/Apache-2.0 — to be confirmed by
`cargo deny`), and an AEAD for secrets at rest (`chacha20poly1305`, Apache-2.0/MIT).

**Storage**: PostgreSQL 17. New core tables in `crates/db/migrations/<ts>_api.sql` (account,
api_key, mandate, approval, entitlement, audit, idempotency, event, test_clock, and the tables doc 14
lacks — user, membership, web_session, hosted_session, portal_session, request_log); the
`webhooks` plugin's tables in its own schema `p_webhooks` (doc 14 header convention). Money
`bigint` minor; `max_rate_num` `bigint` (the doc 04 §2.4 bound, see 001 data-model).

**Testing**: `cargo test --workspace` on real Postgres (`EVER_PAY_REQUIRE_DB_TESTS=1`); HTTP-level
integration tests in `crates/integration-tests` against an in-process router on the fake rail;
standing tests 5 (idempotency) and 10 (test-clock parity: thirty days, byte-identical ledger entries
against a deterministic real-time run, with a known-dirty control that lets one write reach `now()`);
the public-projection allow-list test with a known-dirty control; the event-naming test over the
AsyncAPI document; `tools/check-openapi-drift.mjs` and `tools/check-fee-fields.mjs` with
`--self-test`; k6 for `GET /v1/flows/{id}` p99 on the scale corpus.

**Target Platform**: Linux containers; the one `ever-pay-server` binary with `--roles api,worker,webhooks,live`
(doc 03 §1); `docker compose up` = server + Postgres (constitution X).

**Project Type**: web service (REST + SSE) over the framework crates.

**Performance Goals** (doc 15 §4 — budgets to measure, not promises): `GET /v1/flows/{id}` p99
< 20 ms; SSE fan-out 10k subscribers on one hot payer topic coalesced to ≤ 1 message/s each; both
measured on the scale corpus of spec 001 (100k flows, 10k payers, power-law rates), named in the
result.

**Constraints**: JSON bodies only; no endpoint returns `402` (reserved for MPP / x402, doc 08 §9);
`409` for state refusals with the fields that fix them; `403 confirmation_required` for mandate caps;
`404`, never `403`, for objects the caller's mode cannot see; no fee field is a percentage, basis
point or rate of a rate (FR-038); money actions never ride the stream; events leave only from the
outbox after commit; webhook secrets encrypted, never hashed (doc 12 §4); dev doors (fake rail,
`dev-key`, `EVER_PAY_DEV_LOGIN`) refuse a non-loopback bind unless flagged (doc 12 §6).

**Scale/Scope**: ≈ 100 MVP routes counted from `mvp-surface.md` (public, hosted-session, inbound
provider, admin and health routes together), the event types in
`EventType::ALL` (`crates/core/src/event.rs`), 4 roles, 3 test-mode limits (forward only,
≤ 90 days per advance, ≤ 50 flows per clock).

## Constitution Check

*GATE: passed before research; re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | Webhook delivery is the `webhooks` T4 plugin contributing its routes, job kind and migrations; the action layer and API are T5; no rail type reaches `action` or `api` | PASS |
| II. Permissive licences only | Every new dependency MIT/Apache-2.0; `cargo deny` gates the OIDC and AEAD crates when added | PASS |
| III. The money path is privileged | Actions write the domain change, ledger entry and outbox event in one transaction; rails only via jobs after commit; idempotency store with request hash; no money action over SSE | PASS |
| IV. Rail-neutral | Routes speak `rail: "stripe" \| "fake"` strings and opaque refs only; the conformance and neutrality tests are spec 003/005's | PASS |
| V. Real-time; stream never a dependency | Outbox → bounded hub (no unbounded channel) → SSE; `Last-Event-ID` resume from the gapless `seq`; every value also readable over REST; the allow-list denies by default | PASS |
| VI. Plain English | Error titles, OpenAPI descriptions and event docs pass `check-vocabulary.mjs` | PASS |
| VII. Developer experience | Prefixed ids, decimal strings, `Idempotency-Key`, `Ever-Pay-Version`, RFC 9457, thin events, Standard Webhooks, replay, test clocks firing real webhooks, simulations, committed OpenAPI; one action layer for every surface | PASS |
| VIII. Measured performance | p99 and fan-out measured on the named corpus | PASS |
| IX. Spec first; done = spec + docs + tests | Standing tests 5 and 10; known-dirty controls for the projection, idempotency and parity tests; tests on real Postgres | PASS |
| X. Self-hostable; compliant by default | `docker compose up` boots server + Postgres on the fake rail; `EVER_PAY_*` env with safe defaults; a real rail without `EVER_PAY_OPERATOR_ENTITY` refuses to boot (doc 03 §6) | PASS |
| XI. Honesty in the artefact | Contract gaps listed below instead of silently added; `/v1/meta` reports what is actually enabled | PASS |

**Post-design re-check**: PASS. The added tables and the retry/rate/metadata numbers are defaults,
not principle changes.

## Contract gaps (spec ↔ `contracts/mvp-surface.md`)

The pinned surface wins on shapes; where a spec requires something the pin omits, the default
applied is recorded here.

| Gap | Spec | Default applied |
|---|---|---|
| "Every object" lists `id, object, created, livemode, metadata` without `idempotency_key` | 004 US1 AS-1, doc 08 §1 | objects created by a keyed `POST` echo `idempotency_key` (null otherwise), as the spec requires |
| `POST /v1/payees/{id}/payouts` absent | 003 US6 AS-1 | served as a refusal: `409 payouts_are_the_payees_own` with the provider dashboard link |
| No statement routes | 004 FR-031, 005 FR-057, 006 US1–US2 | statements are a period view over charges and checkpoints |
| No receipts or agents routes | 004 FR-031, 007 FR-043 | not in the MVP; MCP registers only tools with a REST twin |
| No route issues a widget `client_secret` | 004 US3, 006 US5 | `POST /v1/{payees\|payers}/{id}/portal_sessions` also returns a topic-scoped `client_secret` with the same expiry, accepted by `/v1/live` in a header |
| `paused_reason` has no `payer_has_no_payment_method` | 005 US2 AS-3 | `paused_reason: underfunded` (no usable method, nothing attempted) and a resume answers `409 payer_has_no_payment_method`; a failed charge is `charge_failed` |
| `POST /v1/payers/{id}/offboard`, `GET /v1/refunds/{id}`, `GET/PATCH /v1/api_keys/{id}` in doc 08 §3 but not pinned | doc 08 only | not built in the MVP; a refund is a `charge` with `kind: refund` (`mvp-surface.md` Charge) |
| Event names differ from doc 08 §4 (`charge.succeeded` vs `charge.captured`, `payee.restricted` vs `payee.connect_needs_attention`, `dispute.closed` vs `dispute.won/lost`, `approval.approved` vs `approval.granted`) | 004 US2 | `crates/core/src/event.rs` is the build's list; [contracts/events-and-webhooks.md](contracts/events-and-webhooks.md) records the doc 08 names as the reconciliation item |

## Project Structure

### Documentation (this feature)

```text
specs/004-api-and-developer-surface/
├── spec.md                     # the feature specification
├── plan.md                     # this file
├── research.md                 # decisions R1–R10
├── data-model.md               # tenancy, authority, events, sessions
├── quickstart.md               # the ten-line integration in curl on the fake rail
└── contracts/
    ├── mvp-surface.md          # the pinned MVP routes and JSON (referenced, not rewritten)
    └── events-and-webhooks.md  # event types, naming rule, delivery, retries, replay
```

### Source Code (repository root)

```text
Dockerfile                                  # the ever-pay-server image (all roles)
docker-compose.yml                          # + service `server` beside 001's `db`
contracts/openapi/ever-pay.v1.json          # generated by `ever-pay-server openapi`, committed, drift-checked
contracts/asyncapi/ever-pay.v1.yaml         # webhooks + SSE messages from the event enums
tools/check-openapi-drift.mjs  tools/check-fee-fields.mjs  tools/fixtures/{openapi-drift,fee-fields}/
tools/perf/flows_get.k6.js                  # API p99 on the corpus
crates/
├── types/src/                  # T0 ever-pay-types: wire models of mvp-surface.md (shared with sdk-rust, spec 007)
├── auth/src/                   # T2 accounts.rs keys.rs scopes.rs sessions.rs oidc.rs dev_login.rs secrets.rs
├── realtime/src/               # T2 hub.rs projection.rs topics.rs sse.rs
├── plugins/webhooks/src/       # T4 lib.rs sign.rs deliver.rs schedule.rs rotate.rs routes.rs
├── action/src/                 # T5 actor.rs authorize.rs idempotency.rs execute.rs mandate.rs actions/*.rs
├── api/src/                    # T5 router.rs problem.rs extract.rs version.rs pagination.rs expand.rs ratelimit.rs openapi.rs routes/*.rs
├── worker/src/                 # T5 runner.rs clock.rs (test-clock advance) outbox_pump.rs
├── server/src/                 # T5 main.rs roles.rs config.rs cli/{serve,openapi,dev_key,pipes}.rs
└── integration-tests/tests/    # standing_05_idempotency.rs standing_10_test_clock_parity.rs ten_line.rs webhooks.rs
                                #   live_stream.rs public_projection.rs mandates.rs versioning.rs pipes_api.rs connect_api.rs simulations.rs
```

**Structure Decision**: the root `Cargo.toml` tiers, with the two members this feature adds
(`crates/types` T0, `crates/plugins/webhooks` T4). Routes live one file per resource under
`crates/api/src/routes/`, each calling exactly one action in `crates/action/src/actions/`; no handler
touches `sqlx` directly. The composition root (`crates/server/src/plugins.rs`) wires
`webhooks`, `rail-fake` and the policy plugins.

## Complexity Tracking

No constitution violation to justify.
