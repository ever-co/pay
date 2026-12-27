# Data Model: 006 — Dashboard (MVP), hosted pages, widgets, admin

*Design for [plan.md](plan.md). This feature owns almost no stored data: it reads the objects of
[`mvp-surface.md`](../004-api-and-developer-surface/contracts/mvp-surface.md) (Pipe, Payee, payee
balance, Payer, PaymentMethod, Flow, Sync, Charge, Checkpoint, Event) and shapes them into view
models. Field names below are the API's; a view model never invents a money field the API does not
return. Money is formatted from integers (`minor`) with `Intl.NumberFormat`; rates from
`rate_exact`; nothing is a float.*

## 1. Session and navigation

| View model | Source | Fields used | Rules |
|---|---|---|---|
| `Session` | `GET /auth/me` | `account{id,name,livemode,twin}`, `user{email,name}`, `party{kind,id}` | 401 → `/auth/login?return_to=`; `POST /auth/switch {mode}` flips test/live (the visible switch, doc 10 §4); a user with a `party` sees that party's home; an account owner sees the developer view; a payee who is also a payer gets a view switcher (spec edge case) |
| `PortalSession` | `GET /p/portal?token=` → `GET /v1/portal/state` | the party's state document | scoped to one party; renders the same payee/payer home components; no developer view |
| `Meta` | `GET /v1/meta` | `plugins[]`, `rails[]`, `flags{}`, `pipes[]`, `holding_level` | decides which `packages/plugins/*` halves load (a disabled plugin ships zero bytes) and whether the later balance-pipe views exist (behind `BALANCE_PIPES`) |

## 2. Payee home (FR-067)

| Field | Source | Display rule |
|---|---|---|
| `earned` (ticking) | `GET /v1/payees/{id}/balance` → `live: Sync[]` + SSE `sync` | `Σ` over flows of the local accrual (research R3); rounds **down**; clamps each flow to `stops_at`; labelled *earned*; never `available` |
| `pipeSentence` | each flow's `pipe` → funding mode + cadence | words from `packages/plugins/funding-*`: *"Charged hourly to Acme's card; lands in your Stripe account"* · *"Charged daily by bank debit; bank debits can be returned for 60 days"* |
| `periodTotals.today`, `.thisWeek` | `GET /v1/flows/{id}/checkpoints` since the period start + live accrual since `settled_through` | browser time zone; ISO week; computed in the browser |
| `chargedSoFar` | `balance.charged` and `GET /v1/payees/{id}/charges` | captured blocks and settled windows; next charge instant beside it |
| `providerBalance` | `balance.provider_balance{available,pending,as_of}` | labelled *"in your Stripe balance — Stripe's figures, as of hh:mm"*; `null` → *"connect Stripe to see it"* |
| `flows[]` | `GET /v1/flows?payee=` | payer name, rate (per hour), state + reason, `next_charge` |
| `stateLine` | latest of flow `paused_reason`, the failed charge's `failure`, `payee.connect.status` | *"Paused — Acme's card was declined at 14:02. Resumes when Acme updates the card and presses resume."* |
| `stripeDashboardLink` | `payee.connect.dashboard_url` | *"Payouts, instant payouts, disputes and tax forms are in your Stripe dashboard →"* (FR-069 on `stripe_direct`) |
| `connect` | `payee.connect.status`, `standing` | `needs_connect` → the connect button (returns when disconnected, spec edge case) |

## 3. Payer home (FR-068)

| Field | Source | Display rule |
|---|---|---|
| `nextCharge` | `payer.charges.next{at, amount, kind, flow}` | headline: *"next charge: $120.00 at 15:00"* |
| `chargedToday`, `chargedThisWeek` | `payer.charges.today`, `.this_week` | beside the headline |
| `methodCard` | `payer.payment_methods[]` (`brand`, `last4`, `exp_*`, `mandate.text`, `status`) | *change* opens `/p/save-method/{cs}` via `POST /v1/payers/{id}/payment_methods/setup_session`; mandate text verbatim |
| `cadence` | pipe `funding_modes` + flow's mode | *"your card is authorized for the next hour and charged for the seconds worked"* · *"your bank account is debited once a day …; a debit can be returned for 60 days"* |
| `onFailure` | constant per pipe class | *"the flow pauses at once; nothing is charged until you fix the card and press resume"* |
| `perSecondCounter` | the same live accrual as §2 | drill-down only, never the headline |
| `flows[]` | `GET /v1/flows?payer=` | pause / resume / rate / close with an optional reason; activity feed from `segments`, `checkpoints`, `charges` |
| `fees` | `flow.fees.ever{per_second,per_hour}`, `fees.rail[]{amount,paid_by,note}` | per second and per hour only; rail cost a separate line with who pays it |

## 4. Pipe editor (FR-068)

| Element | Source | Rule |
|---|---|---|
| settings form | pipe settings schema (`funding_shape`, `funding_modes`, `rail_cost_payer`, `payout_control`, `fx_point`, `release_policy`, …) | rendered from the schema, not hand-written per field |
| note per chosen value | `contracts/pipes/notes-catalogue.v1.json` | shown beside the setting as it is chosen; never in a tooltip |
| flag state | `/v1/meta.flags` + the value's `flags_required` | an off flag shows the flag, the obligation and *"cannot be used until the deployment turns it on"*; save answers `409 pipe_requires_flag` |
| saved notes | `GET /v1/pipes/{id}/compliance_notes` | replace the preview after save (the server is the truth) |

## 5. Developer view (US3)

API keys (`/v1/api_keys`: kind, scopes, `agent` tag, last4, roll, revoke) · webhook endpoints
(`/v1/webhook_endpoints`, `…/deliveries`, `…/rotate_secret`, `POST /v1/events/{id}/redeliver`) ·
events (`/v1/events`) · request logs and MCP tool-call log (`GET /v1/request_logs?source=api|mcp`)
· test clocks (`/v1/test_clocks`, `advance`) · simulations (`/v1/simulations/…`) · pipes and
notes · test/live switch.

## 6. Admin (US6, FR-061)

| View | Source (`/admin/v1/…`) | Notes |
|---|---|---|
| Pipes catalogue | `pipes/notes` | every setting value with its note and flags |
| Mirror check | `reconciliation_cases` | ledger vs each payee's Balance API figures and charge list, daily; cases opened |
| Disputes | `disputes` | with the evidence pack link (`GET /v1/disputes/{id}/evidence`) |
| Accounts | `accounts` | platform accounts |
| Plugins | `plugins` + `/v1/meta` | enabled plugins and rails with economics |
| Ledger | `POST verify-ledger` | results per shard; copy says "entry sequence", never the banned word |
| Pilot metrics | `pilot_metrics` | H1–H10 rows: value, threshold, status `pass · fail · not measurable on this pipe · needs the survey round`; per A/B arm; H8 reads ticket tags staff record here, stored as `ever_pay_audit` rows (`action = support.ticket_tagged`, `detail {party_kind, tag}`) — no new table |
| Audit | `audit` | every admin action |

Roles: `staff_read` (all views), `staff_finance` (resolve a reconciliation case, run
verification), `staff_admin` (accounts, plugins). Resolving a money case needs `staff_finance`.

## 7. Experiments (A/B variant hooks)

`packages/kit/src/experiments.ts` — versioned list `{id, arms[], weights[], surfaces[], enabled}`:

| Experiment | Arms | Surfaces | Reads |
|---|---|---|---|
| `payee_headline` | `ticker` · `today_so_far` · `both` | payee home, `<ever-pay-ticker>` | H1, H10 |
| `fee_presentation` | `per_second` · `per_hour` · `both` | pipe editor, `/p/save-method`, flow quote | (no H-row; comprehension via tickets, H8) |
| `mode_sentence` | `v1` · `v2` | payee home, hosted pages | H5 (marked "needs the survey round") |

Assignment: `arm = weights-pick(fnv1a64(experiment_id + ":" + party_id))`; the same function in
Rust (`crates/api` admin metrics) with a shared vector test; an integrator may pin `variant` on a
widget. Nothing is stored.

## 8. Client state

| Key | Where | Rule |
|---|---|---|
| theme | `localStorage` `ever-pay:theme` | dark default |
| ticker paused | `localStorage` `ever-pay:ticker-paused` | the WCAG 2.2.2 control persists per viewer |
| last tab, filters | `localStorage` | conveniences only; every read wrapped in try/catch |
| live syncs | memory (`packages/runtime/live`) | last `sync` per topic; `Last-Event-ID` on reconnect |

## 9. `notify-email` plugin table (schema `p_notify_email`)

`delivery (event_id uuid, recipient_hash bytea, template text, sent_at timestamptz,
provider_ref text, primary key (event_id, recipient_hash))` — one e-mail per event and recipient; the
recipient is stored hashed so the dedupe table is not a second contact list. Templates exist only for the event-driven set of
doc 10 §2: `charge.captured`/`charge.authorized` (charge made), `charge.failed`, `flow.paused`,
`flow.resumed`, `flow.rate_changed`, `payee.connect_needs_attention`, `payee.disconnected`; a template
that proposes a money movement or announces earnings fails the template lint.
