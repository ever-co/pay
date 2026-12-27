# Implementation Plan: 006 — Dashboard (MVP), hosted pages, widgets, admin

**Branch**: `006-dashboard-and-widgets` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/006-dashboard-and-widgets/spec.md`. The API every screen
reads is pinned in
[`specs/004-api-and-developer-surface/contracts/mvp-surface.md`](../004-api-and-developer-surface/contracts/mvp-surface.md)
and is not restated here.

## Summary

Build the MVP web surfaces on the `stripe_direct` pipe: a dashboard with the payee view (the
**earned** ticker, anchored, rounded down and clamped to `stops_at`; **charged so far** and **in your
Stripe balance** as separate numbers; the Stripe dashboard deep link), the payer view (the **next
charge** first, the saved method with its mandate text, the cadence in words, the pipe editor with
every setting's note), the developer view (keys, webhooks, events, request and MCP logs, test clocks,
simulations); the hosted pages `/p/connect/{cs}`, `/p/save-method/{cs}` and `/p/portal`; five
`<ever-pay-*>` widgets; a minimal admin on its own origin with the pilot-metrics view; and the
event-driven e-mail notifications. Every page is live over SSE through `packages/runtime/live` and
works with the stream down ("as of"); no money action rides the stream. The guardrails of doc 10
§2.1 are CI-checked where checkable. The approach follows Ever Now's web stack and kit,
as single-page apps, with the ticker's arithmetic ported from
`engine::math` and tested on spec 002's shared vectors (research R3). The balance-pipe views
(US8, FR-069's controls) are not built yet and stay behind their flags.

## Technical Context

**Language/Version**: TypeScript 5.9 (strict), SolidJS 1.9, Node 24, pnpm 10 (`package.json`
`packageManager`); Rust 1.98 / edition 2024 for the `notify-email` plugin.

**Primary Dependencies**: Vite 8 (single-page apps), `@solidjs/router`, Kobalte
(`@kobalte/core` 0.13.x, MIT) with vendored shadcn-solid components (MIT) in
`packages/kit`, Tailwind 4, `solid-element` (custom elements with Shadow DOM),
Stripe.js loaded from `js.stripe.com` on the save-method page only (hosted fields, SAQ A — spec 005
FR-059), Cloudflare Turnstile on the card-save page (spec 005 FR-058). Server side: the API of spec
004 (`crates/api`, axum 0.8 + utoipa 5); the admin listener `/admin/v1/*`; `crates/plugins/notify-email`
behind `ever-pay-notify-api` (Resend over HTTPS, SMTP for self-host — doc 03 §2). All MIT or
Apache-2.0 (JS licence gate of doc 15 §1).

**Storage**: none new in Postgres for the apps; the `notify-email` plugin owns one dedupe table in
schema `p_notify_email`. Per-viewer conveniences (tab, theme, ticker paused) in `localStorage`
wrapped in try/catch. A/B arms are computed, not stored.

**Testing**: Vitest (+ `happy-dom`) for components and `packages/runtime/live`; the ticker/engine
agreement test over spec 002's 1,000 shared vectors; Playwright E2E on the fake rail (`apps/*/e2e`)
including stream-down and disconnect scenarios; `@axe-core/playwright` for WCAG 2.2 AA plus a custom
check that fails an auto-updating region without a pause control (WCAG 2.2.2); size-limit; Lighthouse
CI on the main routes against the scale corpus; the vocabulary lint over `apps/**` and
`packages/**` strings (standing test 9).

**Target Platform**: evergreen browsers (last two versions of Chrome, Edge, Firefox, Safari);
dashboard at `pay-app.ever.co` (same origin as `/v1`, session cookie `ever_pay_session`), admin at
`pay-admin.ever.co`, hosted pages at `pay-app.ever.co/p/*`; widgets inside integrators' pages
(plain HTML and React tested).

**Project Type**: web applications (two SPAs) + a web-component library + one Rust plugin.

**Performance Goals**: Lighthouse ≥ 0.98, target 1.00, on the dashboard's main routes (doc 15 §4,
measured against the scale corpus of 100k flows / 10k payers — doc 15 §3); `<ever-pay-ticker>` ≤
12 KB gzipped (doc 15 §4, size-limit); no network traffic between syncs (doc 04 §9); the ticker
redraws per animation frame, or per minute under `prefers-reduced-motion` (doc 10 §2.1).

**Constraints**: plain English, no crypto vocabulary on any string (constitution VI — note that
"chain" and "token" are banned words, so admin copy says "entry sequence" and attributes say
`client-secret`); no fee shown as a percentage anywhere (spec 004 FR-038); display rounds
down; `available` is never the ticking number; the copy says "billed", never an unqualified "what you
see, you have"; no money action over SSE; WCAG 2.2 AA; dark by default;
sensitive card or bank entry only inside the rail's hosted fields.

**Scale/Scope**: 2 apps, 14 dashboard routes, 4 admin routes, 3 hosted pages, 5 widgets, 6 packages,
1 Rust plugin; thousands of flows per payer handled by virtualised lists (spec edge case).

## Constitution Check

*GATE: passed before research; re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | Frontend halves of `funding-reserve`, `funding-charge`, `rail-stripe`, `rail-fake` live in `packages/plugins/*` and are loaded only when their backend plugin is enabled (`/v1/meta.plugins`), so a disabled plugin ships zero bytes; notifications are the `notify-email` plugin behind `notify-api`; frontend plugins 100% TypeScript | PASS |
| II. Permissive licences only | Kobalte, shadcn-solid, Tailwind, solid-element, Vite, Playwright, axe-core (MPL-2.0 — dev-only test tool, never shipped; listed as a named exception in the JS licence gate), size-limit: MIT or Apache-2.0 otherwise; the JS licence gate runs in CI | PASS |
| III. The money path is privileged | The UI never computes a money value beyond display: the ticker ports `engine::math` with `BigInt`, rounds down, clamps to `stops_at`, and is tested against the engine's vectors; every money action is an idempotent HTTPS call with an `Idempotency-Key` | PASS |
| IV. Rail-neutral by construction | Views read `pipe` settings and `provider_balance`; Stripe-specific glue (Stripe.js, the dashboard link wording) is in `packages/plugins/rail-stripe`; the fake rail has its own glue | PASS |
| V. Real-time; the stream is never a dependency | Every page patches from `/v1/live`; with the stream down it shows "as of hh:mm"; an E2E test kills the stream and completes every money action | PASS |
| VI. Plain English | Vocabulary lint over all strings; mode sentences in words; fees per second and per hour | PASS |
| VII. Developer experience | Developer view reaches every capability of the action layer the API exposes (keys, webhooks, replay, events, logs, clocks, simulations, pipes); widgets take a publishable key + client secret | PASS |
| VIII. Measured performance | Lighthouse and byte budgets gate CI; every number names the scale corpus | PASS |
| IX. Spec first; done means spec + docs + tests | E2E, a11y, budget and agreement tests per story | PASS |
| X. Self-hostable; compliant by default | Apps build to static files served by the `pay-dashboard`/`pay-admin` images or any static host; the pipe editor prints every compliance note and refuses a pipe whose flag is off; `EVER_PAY_DEV_LOGIN=1` signs in locally without OIDC | PASS |
| XI. Honesty in the artefact | The balance-pipe views are absent, not stubbed with fake numbers; the pilot view marks the rows that cannot be measured on `stripe_direct` | PASS |

**Post-design re-check (after data-model, contracts and quickstart)**: PASS. doc 15 §7 lists a
"percent" arm for the fee-presentation A/B test; the no-percentage rule of spec 004 FR-038 wins: no
percent arm exists.

## Project Structure

### Documentation (this feature)

```text
specs/006-dashboard-and-widgets/
├── spec.md              # the feature specification
├── plan.md              # this file
├── research.md          # decisions R1–R11
├── data-model.md        # view models, client state, the notify-email table
├── quickstart.md        # run and verify
└── contracts/
    ├── widgets.md       # the five MVP <ever-pay-*> elements
    └── hosted-pages.md  # /p/connect, /p/save-method, /p/portal, A/B hook names
```

### Source Code (repository root)

```text
pnpm-workspace.yaml               # apps/*, packages/**, examples/*
apps/
├── dashboard/                    # pay-app.ever.co — Vite SPA
│   ├── index.html  vite.config.ts  size-limit.json  lighthouserc.json
│   ├── src/
│   │   ├── main.tsx  app.tsx  routes.tsx
│   │   ├── auth/                 # /auth/me, login, dev-login, switch test/live
│   │   ├── payee/                # home, flows, charges, statement (FR-067)
│   │   ├── payer/                # home, flows, methods, charges, mandates, statement, pipe editor (FR-068)
│   │   ├── developer/            # keys, webhooks, events, logs, clocks, simulations, pipes (US3)
│   │   ├── hosted/               # /p/connect, /p/save-method, /p/portal (FR-062)
│   │   └── lib/                  # state line, money/time formatting, experiments
│   └── e2e/                      # Playwright on the fake rail
├── admin/                        # pay-admin.ever.co — Vite SPA, own origin (FR-061)
│   ├── src/{pipes,mirror,disputes,accounts,plugins,ledger,pilot,audit}/
│   └── e2e/
packages/
├── kit/                          # @ever-pay/kit: tokens (CSS custom properties), ui (Kobalte + shadcn-solid), Money/Rate/Instant formatters, experiments.ts
├── shell/                        # @ever-pay/shell: three-zone shell (sidebar, assistant, canvas)
├── runtime/
│   ├── api-client/               # @ever-pay/api-client: generated from contracts/openapi/ever-pay.v1.json (spec 007)
│   └── live/                     # @ever-pay/live: SSE client + local ticker (BigInt), shared vectors
├── widgets/                      # @ever-pay/widgets: <ever-pay-ticker|connect|save-method|charges|statement>
└── plugins/
    ├── rail-stripe/              # Stripe.js save-method glue, provider wording, dashboard link
    ├── rail-fake/                # fake connect + fake card form
    ├── funding-reserve/          # cadence sentence + block form
    └── funding-charge/           # cadence sentence + window form
crates/plugins/notify-email/      # T4: event-driven e-mail (Resend / SMTP), templates per pipe
contracts/pipes/notes-catalogue.v1.json   # generated by spec 003's catalogue; read by the pipe editor
```

**Structure Decision**: two Vite single-page apps and four publishable packages in the pnpm
workspace, following doc 03 §5. The hosted pages are routes of
`apps/dashboard` (same origin as the API, so `GET /v1/sessions/{cs}` needs no CORS). The widgets are
built from the same Solid components the dashboard renders, exported twice (Solid components and
custom elements). The admin app talks only to the separate admin listener. `packages/runtime/api-client`
is the generator output spec 007 produces; this feature consumes it.

## Cross-spec dependencies

- Spec 004: every `/v1` route of `mvp-surface.md`, `/auth/*`, `/v1/live` (sync + event), and the
  two routes this feature needs that the pinned surface lacks — `GET /v1/request_logs` and
  `GET /admin/v1/pilot_metrics` (the latter built here) — plus `/v1/live` accepting a
  portal-session client secret.
- Spec 002: the shared sync vectors file the ticker is tested on (`crates/engine/tests/vectors/`).
- Spec 003: the notes catalogue exported as `contracts/pipes/notes-catalogue.v1.json`.
- Spec 005: the save-method page's Stripe.js flow, CSP directives and Turnstile (FR-058, FR-059).
- Spec 007: `packages/runtime/api-client` (generator output) and the MCP tool registry the assistant
  and the MCP log read.

## Complexity Tracking

No constitution violation to justify.
