# Contract: hosted pages and A/B hooks (006)

*Routes of `apps/dashboard` on the dashboard origin (`pay-app.ever.co`), reached by short-lived links an
integrator obtains from the API (`mvp-surface.md` "Hosted sessions"). The session id in the path is
the only credential (`GET /v1/sessions/{cs}` is public by design). The later pages — `/p/fund`,
`/p/onboard`, `/p/withdraw` — are not built yet and not routed until `BALANCE_PIPES` ships.*

## 1. `/p/connect/{cs}`

| | |
|---|---|
| **Created by** | `POST /v1/payees/{id}/connect/sessions {return_url?}` → `{object:"connect_session", id:"cs_…", url, rail, expires_at}` |
| **Stripe rail** | the session `url` is Stripe's Connect Standard OAuth url (`read_write`); the integrator sends the payee there directly. `GET /v1/connect/callback` stores the account id and redirects to `/p/connect/{cs}`, which shows the result (*connected* with the Stripe dashboard link, or the error and *try again*) and then `return_url` |
| **Fake rail** | the `url` is `/p/connect/{cs}`: the page shows the payee's name and *Connect (test)*; pressing it calls `POST /v1/sessions/{cs}/complete {}` |
| **Reads** | `GET /v1/sessions/{cs}` → `{kind:"connect", rail, status, party:{name}, return_url}` |
| **States** | `open` → `complete` · `expired` (shows *this link has expired — ask for a new one*) |
| **Return** | `return_url` honoured with `?session=cs_…&status=complete\|failed`; no other data in the query |
| **Polar rail** | `provider: polar` (spec 013 FR-132) |

## 2. `/p/save-method/{cs}`

| | |
|---|---|
| **Created by** | `POST /v1/payers/{id}/payment_methods/setup_session {kind?, return_url?}` → `{object:"setup_session", id:"cs_…", url:"/p/save-method/cs_…", rail, expires_at}` |
| **Reads** | `GET /v1/sessions/{cs}` → `{kind:"save_method", rail, status, party:{name}, return_url, stripe?:{publishable_key, client_secret, account?}, mandate_text}` |
| **Stripe rail** | Stripe.js + Elements mounted with `stripe.publishable_key` and the SetupIntent `client_secret`; card (off-session terms) or US bank account (ACH Direct Debit mandate); `mandate_text` shown verbatim above the confirm button; after Stripe.js confirms, `POST /v1/sessions/{cs}/complete {setup_intent:"seti_…"}` |
| **Fake rail** | a plain form; `POST /v1/sessions/{cs}/complete {card:{number, exp_month, exp_year, cvc}}` (test numbers only) |
| **Security** | Turnstile before the form (spec 005 FR-058); the CSP of spec 005 FR-059 (Stripe's directives, nothing else); no third-party script; SRI on everything first-party; the weekly page-integrity job covers this route |
| **Return** | `return_url` with `?session=cs_…&status=complete\|failed` |

## 3. `/p/portal?token=…`

| | |
|---|---|
| **Created by** | `POST /v1/payees/{id}/portal_sessions` or `POST /v1/payers/{id}/portal_sessions` → `{url, expires_at}` (the query parameter's name is the API's, `mvp-surface.md`) |
| **Behaviour** | exchanges the query value for a party-scoped session (cookie), removes it from the address bar, then renders the payee or payer home of spec 006 US1/US2 from `GET /v1/portal/state` — without the developer view, keys or pipe editing |
| **Expiry** | `expires_at`; an expired link shows *ask for a new link* |

## 4. A/B variant hooks (FR-062, FR-064)

| Hook | Arms | Where | Default arm |
|---|---|---|---|
| `payee_headline` | `ticker` · `today_so_far` · `both` | payee home, `/p/portal` (payee), `<ever-pay-ticker>` | `both` |
| `fee_presentation` | `per_second` · `per_hour` · `both` | `/p/save-method` fee line, pipe editor, flow quote | `both` |
| `mode_sentence` | `v1` · `v2` | payee home, `/p/connect` result, `/p/save-method` | `v1` |

Assignment is `fnv1a64(hook + ":" + party_id)` mapped over the arm weights in
`packages/kit/src/experiments.ts`; a widget's `variant` attribute pins it; the admin pilot view
recomputes the same hash server-side. There is **no percent arm**: doc 15 §7 lists "absolute vs
absolute + net vs percent", but spec 004 FR-038's fee display contract forbids a fee as a
percentage on any surface, so the percent arm is dropped.
