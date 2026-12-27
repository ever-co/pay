# Research: 006 — Dashboard (MVP), hosted pages, widgets, admin

*Research for [plan.md](plan.md). The evidence lives in docs 09–10; each decision points to it
rather than repeating it. No `NEEDS CLARIFICATION` remained.*

## R1. Single-page apps on Vite 8, not SolidStart

- **Decision**: `apps/dashboard` and `apps/admin` are SolidJS 1.9 single-page apps built by Vite 8 and
  served as static files; the API stays the only server.
- **Rationale**: one stack (SolidJS + Vite SPA + Kobalte + Tailwind 4);
  every view reads the API and the live stream anyway (doc 10 §6), so server rendering adds a second
  Node server to operate without changing what a viewer sees; constitution X keeps
  `docker compose up` to the server plus Postgres.
- **Alternatives considered**: SolidStart as spec 006 FR-060 and `apps/README.md` say (Ever Now's
  `apps/web` uses `@solidjs/start` 2.x) — rejected for the reasons above; doc 10 §6's "server-rendered complete,
  then patched" becomes "static shell, then the first read, then patched", and the Lighthouse gate
  (≥ 0.98) is what keeps that honest.

## R2. The Ever kit: Kobalte + vendored shadcn-solid + Tailwind 4, dark by default

- **Decision**: `packages/kit` vendors shadcn-solid components on Kobalte primitives with Tailwind 4
  and exposes the design variables as CSS custom properties (the same variables theme the widgets);
  dark by default, light by toggle.
- **Rationale**: Kobalte 0.13.14, MIT; shadcn-solid MIT and actively maintained; solid-ui stale
  since 2026-02 — vendor, do not depend; doc 10 §7.
- **Alternatives considered**: depending on solid-ui (rejected: maintenance stalled); a chart library
  for the MVP (deferred: the MVP shows numbers and lists; uPlot, MIT, is the named choice when a
  sparkline lands).

## R3. The ticker: local exact accrual from a sync, rounded down, clamped

- **Decision**: `packages/runtime/live` keeps the last `sync` per topic and computes
  `settled×10⁹ + residue + rate_exact × (min(now, stops_at) − settled_through + skew)` with `BigInt`
  each animation frame, rounds **down** to the cent, labels it *earned*, and steps per minute under
  `prefers-reduced-motion`; tested against spec 002's 1,000 shared vectors.
- **Rationale**: doc 04 §9 and doc 09 §3; spec 002 US7 (`$29.06` at `settled_through`, `$31.06` sixty
  seconds later, clamped at `$245.36`); per-second values are never streamed from the
  server.
- **Alternatives considered**: server-pushed ticks (rejected: cost per viewer, doc 10 §6); floating
  point (rejected: constitution III).

## R4. Widgets: `solid-element` custom elements with a publishable key and a client secret

- **Decision**: each widget is a Solid component exported twice — as a Solid component and as a
  `<ever-pay-*>` custom element (Shadow DOM, attributes hyphenated); the host passes
  `publishable-key` and `client-secret`; card and bank entry happen only inside the rail's hosted
  fields.
- **Rationale**: doc 09 §4; a publishable key plus a server-issued client secret keeps secret keys
  off the page, and `solid-element` reflects props as attributes. The client
  secret is the portal-session or hosted-session id the integrator's server creates through
  `mvp-surface.md`'s routes.
- **Alternatives considered**: iframes for every widget (rejected: heavier, harder theming; kept only
  for the rail's own fields); React-only components (rejected: one codebase must serve any host).

## R5. Payee headline: the earned ticker, anchored, with period totals and three separate numbers

- **Decision**: the payee home leads with **earned** (ticking, rounded down), the pipe sentence and
  period totals; **charged so far** and **in your Stripe balance** (*as of*, Stripe's figures) are
  separate numbers; payouts, disputes and tax forms are a deep link to the payee's Stripe dashboard.
- **Rationale**: doc 10 §2; ticker-first and anchored (behavioural research on period anchors);
  the headline is not `available` and the copy never says "what you see, you have": on
  `stripe_direct` the money is the payee's own merchant proceeds, so the copy says *billed*. Period
  totals are computed in the browser.
- **Alternatives considered**: `available` as the ticking number (rejected: spec 006 FR-067 forbids
  it); a daily total only (kept as an A/B arm — H10).

## R6. Payer headline: the next charge, never a draining meter

- **Decision**: *next charge: $X at hh:mm · charged today · this week* first; the per-second counter
  is an opt-in drill-down; one card holds the saved method, the mandate text, the cadence and what
  happens when a charge fails.
- **Rationale**: doc 10 §3 (the taxi-meter effect); runway-first is the
  balance-pipe form of the same rule (later).
- **Alternatives considered**: a live drain (rejected for the same reason).

## R7. Guardrails and accessibility as CI gates

- **Decision**: one pause/slow control per page with a ticker (WCAG 2.2.2), `prefers-reduced-motion`
  stepping, no per-frame `aria-live` (a `polite`, `aria-atomic` region announces periodic and final
  values and pause switches it off), tabular numerals, no celebratory animation, no streaks, no
  notification proposing a money movement; axe for WCAG 2.2 AA; a custom Playwright check fails an
  auto-updating region with no pause control; a template lint fails a "you've earned $X" message.
- **Rationale**: doc 10 §2.1 and §8; evidence on gamified money apps (the FCA's 2024 randomised
  experiment; a US state enforcement action over gamified trading); H1, H3, H10 as kill switches (doc 15 §7).
- **Alternatives considered**: review-only enforcement (rejected where a check is possible — spec
  006 FR-066).

## R8. The pipe editor renders from the schema and shows each note as it is chosen

- **Decision**: the editor is a form generated from the pipe settings schema; beside each setting it
  shows the note for the chosen value from the notes catalogue (`contracts/pipes/notes-catalogue.v1.json`,
  the artefact that also renders the docs' Pipes page); after save, the server's `compliance_notes[]`
  replaces the preview; a value whose `flags_required` is off shows the flag, the obligation and the
  refusal.
- **Rationale**: doc 10 §3.1; spec 003 FR-029 (catalogue keyed by setting value, versioned); Ever
  Now's schema-driven forms. The public API has notes per pipe only, so the catalogue is
  exported as data.
- **Alternatives considered**: a round trip per choice (rejected: no route; slower); hard-coded
  strings in the UI (rejected: two sources of truth).

## R9. Pilot metrics and A/B hooks without client analytics

- **Decision**: the admin pilot view lists H1–H10 with their thresholds; rows the MVP pipe cannot
  produce (payout cadence, instant fees, runway, prefund) or that need the skipped surveys say so;
  H1 is counted server-side from reads per payee-day; arms are a deterministic hash of party id and
  experiment id, computed the same way in TypeScript and Rust, so nothing is stored; the "percent"
  fee arm is dropped.
- **Rationale**: doc 15 §7; no interviews and no surveys are run; no fee as a percentage (the
  constitution wins over doc 15's arm list); constitution XI (say what cannot be measured).
- **Alternatives considered**: a third-party analytics script (rejected: privacy, CSP on hosted
  pages, SAQ A); stored assignments (unnecessary with a stable hash).

## R10. Notifications and the embedded assistant

- **Decision**: notifications are e-mail through `crates/plugins/notify-email` (Resend; SMTP for
  self-host), event-driven only, templates per pipe; SMS waits for a provider choice. The assistant
  builds on Ever Now's `assistant` + `model-openrouter` plugins, off unless a model key is
  configured, calling the MCP tool registry with the signed-in session's authority.
- **Rationale**: doc 10 §2 (event-driven only); doc 03 §2 (`notify-email`: Resend behind the seam,
  self-host SMTP); spec 006 FR-065 (same capabilities as the API) and constitution VII (one action
  layer); Ever Now's plugin pair exists (`crates/plugins/assistant`, `crates/plugins/model-openrouter`).
- **Alternatives considered**: a new SMS vendor now (rejected: no provider chosen yet); an
  assistant with its own tool set (rejected: a capability in one surface and not another is a bug).

## R11. Admin on its own origin with staff roles

- **Decision**: `apps/admin` on `pay-admin.ever.co` talks only to `/admin/v1/*` on the separate
  listener; sign-in through Rauthy with staff roles from group claims; every action is an audit row;
  the role that reads cases is not the role that resolves money cases.
- **Rationale**: doc 10 §1 and §5 (moderation ≠ money); `mvp-surface.md` admin
  routes.
- **Alternatives considered**: admin pages inside the dashboard (rejected: shared cookies and CSP).
