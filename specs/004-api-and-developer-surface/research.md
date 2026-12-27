# Research: 004 — API, events, live stream, test clocks, mandates

*Research for [plan.md](plan.md). Each decision points to its source in the design docs (`docs/08`
and others). No `NEEDS CLARIFICATION` remained.*

## R1. One action layer; the HTTP handler is a projection

- **Decision**: every operation is a typed `Action` in `crates/action` executed by
  `execute(Actor, Action)` inside one transaction (engine + ledger + outbox + job upserts); the
  authorization function is one call (actor → scopes → mandate → object ownership). Handlers parse,
  call `execute`, render. The dashboard, MCP and CLI call the same function.
- **Rationale**: doc 03 §3; constitution VII ("a capability reachable in one surface and not
  another is a bug"); the same rule as Ever Now's constitution IX.
- **Alternatives considered**: logic in handlers (rejected: four surfaces drift); a GraphQL layer
  (rejected: plain resource-oriented REST is the DX target).

## R2. Wire conventions

- **Decision**: prefixed ULIDs, decimal-string money with `minor`, one rate shape (`rate` in, `rate`
  + `rate_exact` out), `Idempotency-Key` replayed 24 h with a request hash (`409
  idempotency_key_reused` on a different body), `Ever-Pay-Version` date versioning (header → key pin
  → account default; retired → `410` with a `Link`), RFC 9457 problems with stable slugs, cursor
  pagination (`limit ≤ 100`), `expand[]` depth ≤ 4, JSON bodies only.
- **Rationale**: doc 08 §1.
- **Alternatives considered**: form-encoded bodies (rejected: doc 08 §1, JSON only);
  semantic versioning in the path (rejected: date pins let integrators upgrade one call at a time).

## R3. Errors: status by cause, never `402`

- **Decision**: `EverPayError` (exists, `crates/core/src/error.rs`) maps to `application/problem+json`
  with `type = https://pay-app.ever.co/errors/<slug>`; `409` for state refusals carrying what fixes them
  (`connect_url`, `setup_url`, the flag and its note, the failed charge and `next_action_url`), `403
  confirmation_required` with `approval` and `confirmation_url`, `422` for never-valid requests,
  `404` for objects the caller's mode cannot see.
- **Rationale**: doc 08 §1 status-code rule; a paused-flow error carries what fixes it; `402` is
  reserved for the MPP / x402 challenge (doc 08 §9).
- **Alternatives considered**: `402` for underfunded writes (rejected by doc 08 §1); `403` for
  cross-mode reads (rejected: leaks existence, spec edge case).

## R4. OpenAPI from the handlers with utoipa 5, committed and drift-checked

- **Decision**: `#[utoipa::path]` on every handler and `ToSchema` on every wire type in
  `crates/types`; `ever-pay-server openapi` writes `contracts/openapi/ever-pay.v1.json`; CI regenerates and
  fails on any diff (`tools/check-openapi-drift.mjs`); `tools/check-fee-fields.mjs` walks every schema
  and fails on a field or description that is a percentage, basis point or rate of a rate (FR-038).
- **Rationale**: doc 08 header ("the OpenAPI document generated from the Rust handlers is the
  contract"); utoipa-annotated axum handlers produce `openapi.json` (OpenAPI 3.1), committed and
  diffed in CI, and the AsyncAPI 3.0 document is generated from the same Rust event enums; spec 007
  FR-040 consumes the same file.
- **Alternatives considered**: hand-written OpenAPI (rejected: drifts from the code); `aide`
  (rejected: smaller ecosystem; utoipa is also Ever Now's choice).

## R5. Thin events, Standard Webhooks, a plugin that drains the outbox

- **Decision**: events are thin by default (`id, object, type, created, livemode, reason,
  related_object`), snapshot opt-in per endpoint; delivery by the `webhooks` T4 plugin from the
  outbox after commit, signed with Standard Webhooks headers (`webhook-id`, `webhook-timestamp`,
  `webhook-signature: v1,<base64 HMAC-SHA256>`) plus the `Ever-Pay-Signature: t=…,v1=…` mirror; 5-minute
  tolerance; 10-second 2xx deadline; about ten attempts over 72 hours live, three in test mode; auto-
  disable with a notice; dual-key rotation with a 24-hour overlap; events listable and replayable for
  30 days.
- **Rationale**: doc 08 §4 and §12; the Standard Webhooks signature (HMAC-SHA256 over
  `id.timestamp.body`, a 5-minute replay window); doc 12 §4 (secrets encrypted because HMAC signing
  needs the secret).
- **Alternatives considered**: fat events only (rejected: version-coupled payloads); delivery in the
  API process (rejected: an event could leave before commit; constitution V).

## R6. Live stream: outbox → bounded hub → SSE, deny by default

- **Decision**: the `live` role tails the outbox by `(topic, seq)`, fans out through a bounded
  broadcast hub (no unbounded channel — `clippy.toml` disallows it), coalesces to ≤ 1 message per
  second per subscriber, and serves `text/event-stream` with `id:` = the topic `seq` so
  `Last-Event-ID` resumes; payloads pass `PublicProjection`, an allow-list per event type that denies
  every field it does not name. A `sync` is sent on connect, on every transition and at most once a
  minute otherwise; the client ticks locally from `settled_through`, `stops_at`, `rate_exact`.
- **Rationale**: doc 08 §5; doc 04 §9; constitution V; follows Ever Now's `PublicProjection` and
  hub.
- **Alternatives considered**: WebSockets (rejected: bidirectional invites money actions over the
  stream); polling (rejected: constitution V requires every page live).

## R7. Test clocks drive the whole money path

- **Decision**: a test clock owns `frozen_ns`; payers, payees, pipes and flows bind to it; their jobs
  carry `job.test_clock_id` and live on their own queue; `advance {to}` (forward only, ≤ 90 days,
  ≤ 50 flows per clock) runs every due clock-bound job in `run_at` order against clock time, firing
  every webhook a real run would. The provider of 001 R7 supplies clock time and deterministic ids,
  which is what makes the ledger byte-identical to a real-time run (standing test 10).
- **Rationale**: doc 08 §6; doc 14 §8; doc 15 §2 test 10. The Stripe rail's own test clocks cover
  only Stripe Billing objects (doc 08 §6), so Ever Pay's clocks drive charges, blocks and windows
  themselves.
- **Alternatives considered**: time travel by rewriting timestamps (rejected: breaks the hash chain);
  a mocked rail clock only (rejected: jobs would still run on real time).

## R8. Mandates bound platforms and agents; one approval object

- **Decision**: a mandate (`max_rate`, `max_per_interval` as a consecutive fixed span from the
  mandate's anchor — `P1M` refused, `max_flow_total`, `requires_confirmation_above`, `allowed_payees`,
  `expires_at`) binds a restricted key or an MCP session; the action layer checks it in the one
  authorization function; above the confirmation threshold the action answers `403
  confirmation_required` with one `apr_` object and one expiry; the retry with the `approval_token`
  succeeds once; revocation is immediate; every decision is an audit row.
- **Rationale**: doc 08 §7.
- **Alternatives considered**: token buckets for `max_per_interval` (rejected: doc 18 / spec 002
  FR-019 — a calendar span from the anchor); one approval per retry (rejected: doc 08 §7).

## R9. Identity: API keys, Rauthy sessions, a dev door that stays local

- **Decision**: keys `pk_` / `rk_` / `sk_` (and `agent_`-tagged restricted keys bound to a mandate),
  stored as prefix + last4 + SHA-256 hash, returned once; scopes per resource and verb; test keys see
  only test objects. Dashboard sessions through Rauthy (OIDC at `auth.ever.co`) set the
  `ever_pay_session` cookie (HttpOnly, SameSite=Lax, CSRF token on state changes); first sign-in
  creates the user's test and live twin accounts; `POST /auth/dev-login` exists only with
  `EVER_PAY_DEV_LOGIN=1` on a loopback bind.
- **Rationale**: doc 12 §2 and §6 (dev doors refuse non-loopback binds, as in Ever Now);
  doc 14 §1 (`hash bytea`, never the key); `mvp-surface.md` "Auth and sessions".
- **Alternatives considered**: storing keys encrypted (rejected: a key is verified, never re-used, so
  a hash suffices — unlike a webhook secret); an Ever Pay-local password login (rejected: Rauthy is
  the family's identity, doc 03 §6).

## R10. Rate limits and payload limits

- **Decision**: per-key token-bucket limits in memory per API process (live 100 req/s, test 25
  req/s), `429 rate_limited` with `Retry-After`; `metadata` ≤ 50 keys, key ≤ 40 characters, value ≤
  500 characters, refused with `422` naming the key.
- **Rationale**: doc 08 §1 requires per-key limits without numbers; doc 06 §3.1 records the Stripe
  rail's 100 live / 25 test request budget; matching the rail's budget keeps an Ever Pay test-mode
  integration from outrunning Stripe TEST behind it.
- **Alternatives considered**: a shared Redis limiter (rejected: constitution X — server plus
  Postgres only); no limit in test mode (rejected: the spec's edge cases require it).
