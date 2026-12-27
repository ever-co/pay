# Feature Specification: 006 — Dashboard (MVP), hosted pages, widgets, admin

**Feature Branch**: `006-dashboard-and-widgets` · **Status**: built

**Input**: `docs/10-platform-and-ui.md`, `docs/09` §3–4, `docs/08` §2 (balances per pipe class);
Ever Ops / Ever One kit.

## User Scenarios & Testing

### User Story 1 — A payee sees "every second is billed to the payer and lands in your own Stripe account" (P1)
**Acceptance**: the home view ticks **earned** to the second (rounded down; no network traffic
between syncs; clamped to `stops_at`); the pipe's sentence in words; per flow: payer, rate, state,
next charge; **charged so far** and **in your Stripe balance** (`provider_balance` with its *as of*
time, labelled as Stripe's figures) as separate numbers; a deep link to the payee's own Stripe
dashboard for payouts, instant payouts, disputes and tax forms; the charges list with each charge's
status and receipt; offline degrades to "as of"; Lighthouse ≥ 0.98 on the home view against the
scale corpus. The copy never says an unqualified "what you see, you have".

### User Story 2 — A payer saves a method once and watches the next charge (P1)
**Acceptance**: home leads with **next charge: $X at hh:mm · charged today · this week** (no ticking
drain by default; the per-second counter is a drill-down); the saved payment method card with
*change* opening the rail's hosted fields and the mandate text shown verbatim; the pipe's cadence in
words and what happens when a charge fails; flows list with pause/resume/rate/close and reasons;
mandates; the charges list with receipts; statements; the **pipe editor** with every setting's
compliance note beside it (doc 10 §3.1) and every fee shown per second and per hour, the rail cost
as a separate line with who pays it.

### User Story 3 — A developer gets keys, webhooks and logs (P1)
**Acceptance**: create restricted keys with scopes; agent-tagged keys with approval rules; webhook
endpoints with delivery logs and replay; event inspector; request logs; test clocks and simulations
as UI; test/live switch; MCP tool-call log; the pipes and their notes.

### User Story 4 — Hosted pages for integrators (P1)
**Acceptance**: `/p/connect/{session}` (the payee's Stripe Connect Standard OAuth, or Polar)
and `/p/save-method/{session}` (card or US bank account in the rail's hosted fields; the ACH mandate
text verbatim) reached by short-lived links; return URLs honoured. *Later*: `/p/fund/{session}`,
`/p/onboard/{session}`, `/p/withdraw/{session}` for balance pipes.

### User Story 5 — Widgets embed anywhere (P1)
**Acceptance**: `<ever-pay-ticker>`, `<ever-pay-connect>`, `<ever-pay-save-method>`,
`<ever-pay-charges>`, `<ever-pay-statement>` (the doc 09 §4 list) work in a plain HTML page and a
React page with a publishable key + client secret; Shadow DOM; theme variables; ticker ≤ 12 KB
gzipped; the ticker agrees with the engine on the shared vectors and never exceeds `stops_at`.
*Later*: `<ever-pay-runway>`, `<ever-pay-fund>`, `<ever-pay-withdraw>`, `<ever-pay-onboard>`.

### User Story 6 — Admin runs the MVP (P2)
**Acceptance**: the pipes catalogue and notes; the daily mirror check (ledger versus each payee's
Balance API figures and charge list) with the cases it opens; disputes with their evidence packs;
platform accounts; plugin state and `/v1/meta`; ledger verification results; the pilot-metrics
view (H1–H10) and the A/B hooks' results; every action audited; separate origin. *Later*:
reconciliation cases with candidate entries, recovery sequences, trust tiers and risk gates,
pre-approval state, two-person adjustments.

### User Story 7 — Every page is live and works with the stream down (P1)
**Acceptance**: SSE patching in place; reorder deferral under pointer; "as of" fallback; no money
action over the stream (E2E with the stream killed).

### User Story 8 — The fuller payee and payer views (later, balance pipes)
**Acceptance**: payee: **available**, **unsettled** (*arriving*), **pending** (with date), **owed**
(never styled as money); *Withdraw now* shows the free row first then the paid rows, each with the fee
as an absolute amount **and** the net, never a percentage (*"to your bank Friday, free"* · *"tomorrow,
$0.49"* · *"in 30 min, $1.50"*); a monthly instant-fee recap; the arrears review period labelled *in
review*. Payer: runway-first in time (runway, next top-up, alert threshold, auto-top-up rule,
what-happens-at-zero in one card); funding instructions with the beneficiary name verbatim; the
funding-policy editor from the plugin's JSON schema; fundings and reservations with finality; refunds.

### Edge cases
Two tabs; token expiry mid-session; a payee who is also a payer; thousands of flows per payer
(virtualised lists); RTL locales for amounts; a payee whose Stripe account is disconnected while the
page is open (the state line updates; the connect button returns).

## Functional Requirements
- FR-060 `apps/dashboard` (SolidStart) with the MVP payee, payer and developer views; Rauthy
  sign-in; the later views behind the balance-pipe flags.
- FR-061 `apps/admin` on its own origin with RBAC: the MVP set of US6, including the **pilot-metrics
  view** for the H1–H10 table (doc 15 §7) with thresholds and the results of the A/B variant hooks.
- FR-062 Hosted pages under `/p/*` (MVP: `connect`, `save-method`; later: `fund`, `onboard`,
  `withdraw`), carrying the A/B variant hooks for the headline and fee-presentation tests.
- FR-063 `packages/kit` (design variables, UI; dark default), `packages/shell`,
  `packages/runtime/live` (clamps to `stops_at`; rounds down).
- FR-064 `packages/widgets` via `solid-element`; theming via CSS custom properties; the MVP widget
  list of US5 with the later widgets behind the flags; the widgets carry the A/B variant hooks.
- FR-065 Embedded assistant over the action layer (same capabilities as the API).
- FR-066 Byte budgets, Lighthouse gate, a11y checks (WCAG 2.2 AA) in CI; Playwright E2E on the fake
  rail; and the **anti-gamification guardrails** (doc 10 §2.1) CI-checked where
  checkable — a pause/slow control on every auto-updating region (WCAG 2.2.2), `prefers-reduced-motion`
  stepping, no per-frame `aria-live`, tabular numerals — and review-checked otherwise: no celebratory
  animation on a charge or payout, no streaks or leaderboards, no notification that proposes a money
  movement.
- FR-067 Payee home is ticker-first and anchored (doc 10 §2): the live **earned** number (rounded
  down; `available` is never the ticking number), the pipe sentence, period totals; **charged so far**
  and **in your Stripe balance** (the provider mirror with *as of*) as separate numbers with the
  dashboard deep link; the state line on every pause/resume/charge; the promise worded *"every second
  is billed to the payer and lands in your own Stripe account"*. Later (balance pipes): `available`
  steps at checkpoints, `unsettled` as *arriving*, `pending` with date, `owed` never styled as money;
  withdraw shows the free row first and the paid rows each with the fee as an absolute amount and the
  net; a monthly instant-fee recap.
- FR-068 Payer home is next-charge-first (doc 10 §3): next charge, charged today / this week, the
  saved method with the mandate text, the cadence in words and the failure behaviour; the
  per-second counter only on drill-down; reasons on pause and rate change; an activity feed per flow;
  **the pipe editor** with each setting's compliance note beside it and fees per second / per hour
  only (doc 10 §3.1). Later: runway-first in time with the one card of doc 10 §3; the optional
  `arrears` review period labelled *in review*.
- FR-069 Payout-destination controls (later, balance pipes): step-up
  authentication to change a destination; the tiered instant cooling (72 h · 48 h · 24 h,
  `usable_for_instant_after`) with standard payouts continuing to the old destination; old-contact
  notification with a freeze link; `name_check` state shown and gating payouts in EU/UK. On
  `stripe_direct` the page only links to the payee's own Stripe dashboard.

## Plugin surface
Frontend halves of `funding-*` (incl. `funding-charge`), `payout-schedule`, `rail-stripe`
(hosted-page glue) in `packages/plugins/*`.

## Out of scope
Public marketing site (Ever's `ever.co`); mobile apps.
