# 03 — Architecture: a framework inside a platform

> Ever Pay is two things with one codebase: a **framework**
> (Rust crates any service can embed — the flow engine, the ledger, the rail and policy contracts)
> and a **platform** (the server, the dashboards, the SDKs, the hosted service at `pay-app.ever.co`).
> The framework is what Ever Now, Ever Ops and Ever One consume; the platform is what a marketplace or
> a weekend developer signs up for. Both follow the Ever house rules: Rust + SolidJS, everything a
> product decision could still change is a plugin, tiered crates with no upward dependency, Apache-2.0
> throughout, `docker compose up` to run.

---

## 1. The shape

```
                         ┌─────────────────────────────── platform ───────────────────────────────┐
                         │  apps/dashboard (pay-app.ever.co)   apps/admin (pay-admin.ever.co)  apps/docs  │
                         │  packages/widgets  <ever-pay-*>   packages/sdk  @ever-pay/sdk    sdks/{py,go}  │
                         │  ever-pay-server --roles api,worker,webhooks,live       pay CLI    MCP server  │
                         ├─────────────────────────────── framework ──────────────────────────────┤
  Ever Now ─┐            │  engine (flows, accrual, checkpoints, runway)   ledger   policies   rails  │
  Ever Ops ─┼─ embed ───▶│  contracts: rail-api · policy-api · time-api · identity-api · plugin-api   │
  Ever One ─┘            │  core: Money · Rate · Accrued · ids · events · Clock                      │
                         └──────────────────────────────────────────────────────────────────────────┘
                                   │                                    │
                              PostgreSQL                       the holder's rails (Stripe …)
```

Four ways to run it (doc 02 §7): hosted on Ever's rails, hosted on your rails, self-hosted, embedded.
The same crates, the same ledger, the same contracts in all four; only the composition root differs.

---

## 2. Crates — tiered, acyclic, plugin-first

Follows the crate layout of `ever-co/now`, `ever-co/one` and `ever-co/ops` so that moving between Ever
repos costs nothing. Crate names are `ever-pay-*`; npm packages `@ever-pay/*`.

```
crates/
  core/                      T0  ever-pay-core        Money, Currency (ISO 4217 code + exponent table + allow-list), Rate, Accrued,
                                                      Segment, ids (ULID), errors, event envelope, Clock trait, MoneyCommand (closed enum)
  types/                     T0  ever-pay-types       the wire types shared by the API, SDKs and MCP (generated into TypeScript/Python/Go; doc 09)
  test-utils/                T0  ever-pay-test-utils  deterministic clock, fixtures, property generators

  plugin-api/                T1  ever-pay-plugin-api  Plugin, PluginContext, capabilities, Effects {Money, Event, Job}
  contracts/
    rail/                    T1  ever-pay-rail-api    FundingRail · PayoutRail · PartyAccountRail · StreamingRail · RailEconomics (per method) · RailEvents
    policy/                  T1  ever-pay-policy-api  FundingPolicy · PayoutPolicy · RiskGate · RateModel
    pipe/                    T1  ever-pay-pipe-api    Pipe (the configured path a flow runs through: funding shape, rails, holding level,
                                                      payout control, fx point, release policy, compliance notes, flags required — doc 02 §7.4)
    time/                    T1  ever-pay-time-api    TimeSource (clock · heartbeat · reported)
    identity/                T1  ever-pay-identity-api  Kyc/Kyb hand-off, Standing
    notify/                  T1  ever-pay-notify-api  mail / push / chat delivery seam
    export/                  T1  ever-pay-export-api  statements, accounting exports, payroll feeds

  db/                        T2  ever-pay-db          PgPool, migrations as data, outbox, jobs (FOR UPDATE SKIP LOCKED), test databases
  ledger/                    T2  ever-pay-ledger      append-only, zero-sum, hash-chained per shard; holds (pending/post/void); LedgerBackend trait
  engine/                    T2  ever-pay-engine      THE framework core: flows, segments, exact accrual, checkpoints, runway,
                                                      exhaustion/cap/lease/session jobs, mandates. Pure logic in `engine::math`, store in `engine::pg`
  auth/                      T2  ever-pay-auth        accounts, API keys (publishable/restricted/secret/agent), sessions, OAuth for platforms, RBAC
  realtime/                  T2  ever-pay-realtime    outbox → bounded hub → SSE; PublicEvent redaction

  plugin-host/               T3  ever-pay-plugin-host registry, lifecycle, topological activation, service registry, effect application

  plugins/                   T4  EVERYTHING ELSE IS A PLUGIN — no sibling edges, ever
    rail-fake/                   scripted outcomes; the sandbox rail
    rail-stripe/                 Tier 1 (async-stripe pinned behind the trait): Standard accounts + direct charges (`stripe_direct`, the MVP);
                                 the separate-charges-and-transfers and cash-balance paths for the later balance pipes
    rail-polar/                  the `polar_usage` pipe — Ever feeds Polar's usage meter, Polar bills and pays as merchant of record
    rail-moov/                   later: account and wallet per party, wallet-to-wallet transfers
    rail-card-p2p/ and further payout and orchestration rails                Level 1 rails — built, flagged
    rail-usdc/ rail-x402/ rail-mpp/ (and a second card processor, a bank-debit rail)  later tiers; rail-x402 and rail-mpp are StreamingRail implementations
                                 for digital-dollar buyers, while `agent-402` (below) is the MPP method / x402 binding + facilitator that
                                 books checkpoints over any pipe — three plugins, two jobs, no overlap
    pipes/                       the pipe registry: `stripe_direct` (default), `polar_usage`, and every later shape as a configuration row with
                                 its compliance notes and flags_required; plugins register shapes here
    funding-prefund/ funding-reserve/ funding-arrears/ funding-manual/       FundingPolicy providers
    payout-schedule/             PayoutPolicy provider for `ever_triggered` pipes (every · manual · instant_on_checkpoint on free rails);
                                 on `rail_schedule` pipes it only mirrors the holder's payouts
    name-check/                  VoP / CoP results on payout destinations (doc 06 §1.1a)
    fx/                          FxQuoteSource and FxReferenceSource providers (doc 06 §1.1b); conversion once per settlement transfer at Level 0
    card-connect/                payee debit-card tokenization and instant push eligibility on top of the Level 0 rails (doc 06 §2.3)
    fees-billing/                the seam for billing Ever's own fees to integrators: `fees-stripe-billing` (Stripe Billing + Tax, Ever as merchant)
                                 and `fees-polar` (Polar as merchant of record) — both built; which one a deployment uses is configuration
    rate-models/                 flat · scheduled (features; overtime · tiered · minimum later)
    time-clock/ time-heartbeat/ time-reported/
    risk-basic/                  caps, velocity, first-flow-must-prefund, sanctions results as gates
    kyc-stripe/                  identity hand-off via the rail
    webhooks/                    signed outbound deliveries off the outbox (Standard Webhooks headers + `Ever-Pay-Signature: t=<ts>,v1=<hex>`; doc 08)
    notify-email/                mail delivery (a mail provider behind the seam, self-host SMTP)
    statements/                  statements as self-billing invoices per payout (PDF + EN 16931 twin), receipts
    tax-forms/ tax-withholding/  W-9 / W-8 collection, TIN status, 1099 filing via the rail or a vendor (both forms, both filer roles); backup-withholding policy pause|withhold
    reporting-dac7/              DAC7 / MRDPP per-seller quarterly aggregates (flag; data-provider mode for integrators)
    export-csv/ export-accounting/ export-payroll/   QuickBooks Online / Xero / CSV summarised journals; payroll-partner feed (pay_period.closed, accrual by period)
    mcp/                         the MCP server as a plugin over the action layer
    agent-402/                   the MPP method `ever` and the x402 `ever:402` batch-settlement binding + facilitator; JWS flow credentials, JWKS, receipts (later)
    hello/                       the reference plugin, kept forever

  action/                    T5  ever-pay-action      the ONE action layer: every operation exists once here and is exposed by API, UI, MCP, CLI
  api/                       T5  ever-pay-api         axum, utoipa-generated OpenAPI, versioning, idempotency, errors
  worker/                    T5  ever-pay-worker      jobs, exhaustion/cap/lease sweeps, settlement windows, reconciliation
  server/                    T5  ever-pay-server      one binary: `ever-pay-server --roles api,worker,webhooks,live`; composition root lives here only
  cli/                       T5  ever-pay-cli         the `pay` command (also `ever-pay`): login · listen · trigger · fixtures · clock · pipes · docs
  sdk-rust/                  T5  ever-pay-client      generated from the committed OpenAPI; publishable
  integration-tests/         T6  publish = false
```

Rules, enforced by `tools/check-crate-tiers.mjs` in CI (shared with Ever Now, with the crate list
changed): no crate depends upward; T4 plugins never depend on each other; same-tier edges among
non-plugin crates are allowed while acyclic; a cycle fails the build. `cargo deny` enforces MIT or
Apache-2.0 only. `clippy::unwrap_used = deny` workspace-wide (a panic in the money path is a
financial event). The `disallowed-methods` ban on `tokio::sync::mpsc::unbounded_channel` protects
the real-time fan-out. `f64` is a `disallowed-type` in `core`, `ledger` and `engine`.

### 2.1 What is core and what is a plugin — the test
*Could a product decision change it?* If yes, plugin. The engine's arithmetic cannot change (it is
mathematics); the ledger's guarantees cannot change (they are the product); the rails, the policies,
the rate models, the time sources, the risk rules, the notifications, the exporters, the KYC
hand-off and the agent surfaces all can. A disabled plugin ships zero bytes to the browser and must
not break boot; a standing test deletes a plugin and expects a green build (constitution I).

### 2.2 The engine as a library
`ever-pay-engine` exposes two layers:
- `engine::math` — pure functions over `Rate`, `Segment`, `Accrued`: `accrue(segments, t)`,
  `checkpoint(state, t)`, `exhaustion(available, outflow, now)`, `cap_instant(...)`. No I/O, no
  clock, property-tested. An Ever Now plugin can call these without a database.
- `engine::pg` — the store and the transitions over `sqlx`, taking the caller's transaction so a
  host application commits a flow transition, its ledger entry and its own domain change together.

Embedding Ever Pay in another Rust service means depending on `core`, `ledger`, `engine` and the
contracts, bringing your own rail implementations or the shipped ones, and calling the action layer.
That is "the framework".

---

## 3. The action layer — one implementation, four surfaces

Every operation exists **once**, in `ever-pay-action`, as a typed action with an authorization
check, an idempotency contract and a documented effect set. The REST API, the dashboard, the MCP
server and the CLI are thin projections of it; a capability reachable in one surface but not another
is a bug. The action layer is also where **mandates** are enforced: an
action carries the caller's authority (an API key, a session, an agent key bound to a mandate), and
the mandate check is one function every surface passes through.

```
HTTP (axum) ─┐
Dashboard   ─┼─▶ ever-pay-action::execute(Actor, Action) ─▶ one transaction: engine + ledger + outbox + jobs
MCP tool    ─┤                                                        │
CLI         ─┘                                                        └─▶ after commit: realtime hub, webhooks, rails (via jobs)
```

A rail is **never called inside a database transaction**: the action ledgers the command and
enqueues a job; the job owns retries, the idempotency key and posting the outcome back (the same
payments contract as Ever Now).

---

## 4. Data flow — one flow's life, end to end

1. **Open.** `POST /v1/flows` → action checks the mandate, the payer's runway, the payee's standing →
   transaction: flow row, first segment, outbox event `flow.opened`, exhaustion/cap/session jobs
   upserted → commit → SSE sync to subscribers, webhook delivery job.
2. **Run.** Nothing happens in the database. Clients tick locally. Heartbeats (if any) update one
   column.
3. **Checkpoint.** On a transition or the periodic sweep: payer advisory lock → flow lock → compute
   `accrued(T)` → ledger entry (payer position → payee position, fee legs) → `settled_through`,
   `residue` → outbox `flow.checkpointed` → commit.
4. **Settle.** Each settlement window, per pipe: on `stripe_direct`, one direct charge per payee on
   the payee's own account (a capture of the authorized block, or a bank debit) for that payee's
   checkpoints; on a balance pipe, **1 + k rail calls** for a payer with k payees — one
   `draw`/`capture`/`charge` on the payer's side and one `credit` per payee. The ledger mirrors what
   the rail reports, never what was asked.
5. **Fund.** The funding policy's job keeps the next block authorized (cards), schedules the window's
   debit (bank), or — in balance pipes — watches runway, issues instructions and pulls a
   replenishment. Rail events (`funding.succeeded`, finality) post to the ledger.
6. **Pay out.** On `rail_schedule` pipes the holder pays the payee on the payee's own schedule and
   Ever mirrors it from the holder's balance and payout events. On `ever_triggered` pipes the payout
   policy's job creates payouts from settled `available`; rail events confirm.
7. **Close.** Final checkpoint; flow is immutable history; statements read it for ever.

Every step writes an outbox event in the same transaction as the fact it announces; nothing reaches
a client, a webhook or a rail before it is committed.

---

## 5. Frontend — packages and apps

```
packages/
  kit/tokens  kit/ui          the Ever design system (Kobalte + Tailwind 4), vendored shadcn-solid components; dark by default like Ever Ops and Ever One
  runtime/api-client          TypeScript client generated from contracts/openapi/ever-pay.v1.json
  runtime/live                SSE client + local ticker (accrual math ported from engine::math, tested against the same vectors)
  sdk/pay                     @ever-pay/sdk — the public SDK (wraps api-client + live + webhooks verification)
  widgets/                    <ever-pay-ticker> <ever-pay-fund> <ever-pay-withdraw> <ever-pay-onboard> as solid-element web components
  plugins/*                   frontend halves of plugins (a rail's hosted-page glue, a policy's form from its JSON schema)
  shell/                      the three-zone app shell shared with other Ever apps
apps/
  dashboard/                  pay-app.ever.co — payer, payee and developer views (SolidStart)
  admin/                      pay-admin.ever.co — staff: reconciliation cases, disputes, risk, plugin state (separate origin)
  docs/                       pay-app.ever.co/docs — Docusaurus 3 like Ever One, plus Scalar for the API reference; every page also served as .md
sdks/
  python/  go/                generated (the generator is chosen in doc 09) and hand-polished
```

Every page is live (SSE) and works fully with the stream down; money actions never ride the stream.
Lighthouse gated at ≥ 0.98. Light/dark follow the Ever kit's rule (dark by default, the Ever Ops /
Ever One convention).

---

## 6. Deployment

| Mode | Shape |
|---|---|
| **Self-host** | `docker compose up`: the `ever-pay-server` image (all roles) + Postgres 17. Everything else optional. Configuration by environment variables with one prefix `EVER_PAY_*` and safe defaults; a real rail without `EVER_PAY_OPERATOR_ENTITY` refuses to boot (no silent default merchant of record). The licence-shaped behaviours are flags, all off: `EVER_PAY_HOLDING=party` (default; `platform` is Level 1, `own` is Level 2 — **the one Level 2 switch**; `OWN_ACCOUNTS` in doc 11 is an alias for `EVER_PAY_HOLDING=own`, not a second flag), `EVER_PAY_PREPAY_TO_EVER`, `EVER_PAY_W2_PAYROLL`, `EVER_PAY_DIGITAL_DOLLAR_CUSTODY` — a flag that is on prints the holder at boot, and every pipe prints its `compliance_notes[]` and checks its `flags_required[]` at boot (doc 11 §1.1). |
| **Hosted** (`pay-app-dev` / `pay-app-stage` / `pay-app.ever.co`) | One image, `ghcr.io/ever-co/ever-pay-server` (the `ever-pay-server` binary plus the built dashboard, admin and docs), built by `.github/workflows/k8s-build.yml`: `develop` → `:dev`, `stage` → `:stage`, `main` → `:prod`, plus `:sha-<sha>`; deployed by ArgoCD + Image Updater from the GitOps repository into namespaces `ever-pay-{dev,stage,prod}`; secrets from OpenBao via External Secrets only; every host public (no Basic-Auth gate). |
| **Embedded** | A Cargo dependency; the host runs the migrations (`MigrationSet` as data) and the jobs. |

Hosts: `pay.ever.co` (website), `pay-app.ever.co` (dashboard, API at `/v1`, docs at `/docs`, MCP at
`/mcp`), `pay-admin.ever.co`, with `-dev` / `-stage` variants (doc 01 §4). Identity: Ever ID
(`auth.ever.co`, ZITADEL OIDC) and Rauthy (OIDC, the second OSS provider, off on Ever's hosted
service) for dashboard sign-in, per deployment by `EVER_PAY_SIGN_IN_PROVIDERS`; API keys for
integrations; OAuth 2.1 for platform accounts acting for their users.

---

## 7. Observability and operations

- Tracing (`tracing` + OTLP) on every action with the flow/payer/payee ids as fields; metrics
  (Prometheus families on an internal `/metrics` listener, Ever One's pattern): active flows,
  accrual outflow per currency, checkpoint lag, settlement window duration, rail error rates, runway
  distribution, webhook delivery lag.
- `ever-pay-server verify-ledger` nightly; reconciliation cases as first-class rows with an admin UI.
- Runbooks in `docs/runbooks/` from the first incident, never after.

---

## 8. Process — Spec Kit, like every Ever repo

`specs/constitution.md` (the Ever Pay constitution, which follows Ever Now's) → `specs/NNN-*/spec.md`
→ `plan.md` → code, with the CI gates: fmt, clippy `-D warnings`, `cargo deny`,
tier check, core-purity check, unit, Postgres-backed integration, E2E on the fake rail and on Stripe
TEST, size budgets, Lighthouse. Branches cascade `develop → stage → main`; never cherry-pick. A
spec is approved before its implementation begins (constitution IX). A disabled-plugin build, a
known-dirty reconciliation control, and a property test over random segment histories are standing
tests.
