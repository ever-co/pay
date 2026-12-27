# Contract: the MVP `<ever-pay-*>` widgets (006)

*Five custom elements built with `solid-element` from the dashboard's own Solid components and
published by `packages/widgets` (`@ever-pay/widgets`), both as Solid components and as custom
elements. The list is doc 09 §4 and spec 006 US5. The later widgets (`runway`, `fund`, `withdraw`,
`onboard`) are not built yet and not registered until `BALANCE_PIPES` ships. A breaking change here is a spec change.*

## Common to every widget

| Attribute | Required | Meaning |
|---|---|---|
| `publishable-key` | yes | `pk_test_…` / `pk_live_…` |
| `client-secret` | yes | created by the integrator's **server**: the portal-session secret from `POST /v1/payees/{id}/portal_sessions` or `POST /v1/payers/{id}/portal_sessions` for read views, or the hosted-session id `cs_…` from the connect / setup-session routes for `connect` and `save-method`. Never a secret key. The attribute is never called "token" (doc 01 §5) |
| `api-base` | no | defaults to `https://pay-api.ever.co`; self-hosters set their origin |
| `theme` | no | `dark` (default) · `light` · `auto` |
| `locale` | no | BCP 47; defaults to the page's `lang`; money and time via `Intl` |
| `variant` | no | pins an A/B arm (`contracts/hosted-pages.md` §4); otherwise the stable hash decides |

**Events** (bubbling, composed `CustomEvent`s, `detail` shown): `ever-pay:ready {}` ·
`ever-pay:state {flow?, state, reason?}` · `ever-pay:error {slug, title, detail}` (an RFC 9457
problem from the API) · per widget below. No event carries a secret or a full card or bank number.

**Theming** (CSS custom properties, read through the Shadow DOM boundary; no host CSS leaks in):
`--ever-pay-font-family`, `--ever-pay-font-size`, `--ever-pay-color-fg`, `--ever-pay-color-muted`,
`--ever-pay-color-bg`, `--ever-pay-color-surface`, `--ever-pay-color-accent`,
`--ever-pay-color-danger`, `--ever-pay-radius`, `--ever-pay-space`. Defaults come from
`packages/kit` tokens; numbers always render with `font-variant-numeric: tabular-nums`.

**Rules for every widget**: live over `/v1/live` with the client secret; *"as of hh:mm"* when the
stream is down; money rounds down; no fee as a percentage; plain English (the vocabulary lint runs
over `packages/widgets/**`); a ticking region has a pause control and is never per-frame
`aria-live` (doc 10 §2.1).

## `<ever-pay-ticker>`

| Attribute | Meaning |
|---|---|
| `flow="flow_…"` **or** `payee="pye_…"` | one flow, or the payee's total across running flows |
| `show-mode` | `true` (default) prints the pipe's mode label in words |
| `show-pause` | `true` (default) renders the pause / slow control (WCAG 2.2.2) |

Shows **earned**, ticking to the second, rounded down, clamped to each flow's `stops_at`; state and
reason (*paused — card declined*); the mode label (*charged hourly to Acme's card* · *charged daily by
bank debit*). Event: `ever-pay:paused-by-viewer {paused}` when the viewer pauses the animation.
**Budget**: ≤ 12 KB gzipped including `@ever-pay/live` (doc 15 §4, size-limit). Agreement: on spec
002's shared vectors the ticker never exceeds the engine.

## `<ever-pay-connect>`

| Attribute | Meaning |
|---|---|
| `payee="pye_…"` | the payee to connect |
| `client-secret` | a connect session id `cs_…` (`POST /v1/payees/{id}/connect/sessions`) |
| `return-url` | optional; where the provider sends the payee back |
| `provider` | `stripe` (default) · `polar` (spec 013 FR-138) |

Shows *Connect your Stripe account* → the provider's hosted flow (the session `url`); then the
status (`needs_connect · connected · needs_attention · disconnected`) and a link to the payee's own
Stripe dashboard. Events: `ever-pay:connected {payee}`, `ever-pay:needs-attention {payee, url}`.

## `<ever-pay-save-method>`

| Attribute | Meaning |
|---|---|
| `payer="pyr_…"` | the payer |
| `client-secret` | a setup session id `cs_…` (`POST /v1/payers/{id}/payment_methods/setup_session`) |
| `kind` | `card` (default) · `us_bank_account` |

Card or US bank account entry happens only in the rail's hosted fields (Stripe Elements on
`stripe_direct`; the fake form on the fake rail); the mandate text (`GET /v1/sessions/{cs}`
`mandate_text`) is shown verbatim before the payer confirms; saved methods list with *remove*.
Events: `ever-pay:method-saved {payment_method, kind, brand?, last4}`, `ever-pay:method-removed
{payment_method}`.

## `<ever-pay-charges>`

| Attribute | Meaning |
|---|---|
| `party="pyr_…"` or `party="pye_…"` | the payer or the payee |
| `limit` | rows to show (default 10) |

Payer: *next charge: $X at hh:mm · charged today · this week* card and the charges list. Payee:
*charged so far · in your Stripe balance (as of …)* and the charges list. Each row: amount, kind,
status, instant, receipt = the charge itself (`GET /v1/charges/{id}`).

## `<ever-pay-statement>`

| Attribute | Meaning |
|---|---|
| `party="pyr_…"` or `party="pye_…"` | the party |
| `window="2026-10"` | a calendar month (`YYYY-MM`) or a tax year (`YYYY`) |
| `payee` | payer view only: one payee (the per-payee annual statement split by instrument, spec 005 FR-057) |

Hours by flow and rate for the window, gross, Ever's fee, net, charged — a period view over the
charges and checkpoints; *download CSV*. Event: `ever-pay:downloaded {window}`.
