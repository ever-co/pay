# 08 — The API: objects, endpoints, events, test mode and agents

> Design rule: a developer who has used a REST payments API should guess the shape of every call
> correctly, and an AI agent should need about a dozen verbs. The OpenAPI document generated from the
> Rust handlers is the contract; this document is its narrative. **Marks**: everything unmarked is in
> the MVP on the `stripe_direct` pipe; *later* marks what comes after the MVP: the `polar_usage` pipe,
> the balance pipes (prefund, runway, Ever-triggered payouts), composition, more rails, FX, W-2.

---

## 1. Conventions

| Topic | Rule |
|---|---|
| Base URL | `https://pay-api.ever.co/v1` (hosted), `/v1` on any self-hosted origin |
| Auth | `Authorization: Bearer rk_live_…` (restricted keys are the default; `sk_` is break-glass; `pk_` for widgets; `agent_`-tagged restricted keys for autonomous agents, bound to a mandate) |
| Ids | `prefix_` + 26-character Crockford base32 **ULID** (`flow_01JBX…`): time-ordered, 128-bit (TigerBeetle-compatible), the same scheme Ever Now uses. Prefixes: `acct_ pyr_ pye_ agt_ pipe_ flow_ seg_ chk_ rcp_ chg_ pm_ fnd_ rsv_ po_ rf_ dsp_ mnd_ fs_ pd_ pool_ pmt_ pq_ stm_ tid_ pp_ ent_ apr_ evt_ we_ tc_ stl_ rec_ key_` |
| Object shape | every object has `id`, `object`, `created`, `livemode`, `metadata`, `idempotency_key` (echoed) |
| Request bodies | **JSON** (`Content-Type: application/json`) on every `POST` and `PATCH`; form encoding is not accepted. Query strings only on `GET` |
| Money | `{ "amount": "29.06", "currency": "USD" }` — decimal **strings** in major units, exact; never floats; `minor` also returned |
| Rates | **one shape everywhere.** Requests: `rate: { "amount": "120.00", "currency": "USD", "per": "hour" }` (`per` is `second`, `minute`, `hour`, `day` or `week`; never `month`). Responses echo that object and add `rate_exact: { "num": "10", "den": "3" }` — the exact rational in nanominor per nanosecond. The same two fields describe every fee that is a rate (`fees.ever`, `fees.application`) |
| Fees | Ever's fee is **a per-second amount per flow**, shown as `per_second` and `per_hour` (*"$0.000167 per second · $0.60 per hour"*) — never as a percentage on any public surface, in any field or any string. On a direct pipe it is collected as the provider's application fee on each charge (`per_second × seconds charged`). The provider's processing cost is a **separate line** (`fees.rail`), quoted per event (a card block, a bank-debit window, a payout) with `paid_by`: on `stripe_direct` the payee is the merchant and pays it by default; a pipe with `rail_cost_payer: payer` grosses the charge up and carries the surcharge-rules note. `POST /v1/flows/quote` previews all of it before a flow opens (§3) |
| Time | RFC 3339 UTC with nanoseconds where the engine has them |
| Time sources | `time_source` is always an **object**: `{ "kind": "clock" }` (the default when omitted), `{ "kind": "heartbeat", "lease": "PT60S" }`, `{ "kind": "reported", "reporting_window": "P7D" }` |
| Idempotency | `Idempotency-Key` header on every `POST`, ≤ 255 chars; first response (including 5xx) stored 24 h and replayed; same key + different parameters → `409 idempotency_key_reused`. State endpoints are also idempotent by state: pausing a paused flow returns `200` unchanged |
| Versioning | `Ever-Pay-Version: 2026-10-31` header, else the key's pinned version, else the account default; monthly non-breaking releases, a named major at most twice a year; retired versions `410 Gone` with a `Link` to the migration guide |
| Errors | RFC 9457 problem details: `{ "type": "https://pay-app.ever.co/errors/charge_failed", "title": …, "status": 409, "detail": …, "param": "rate", "next_charge": {...} }` with stable slugs. **Status codes**: `409` for a refusal that a party's state explains (`payee_not_connected`, `payer_has_no_payment_method`, `flow_paused_charge_failed`, `insufficient_runway` and `flow_paused_underfunded` on balance pipes, `quote_expired`, `pipe_requires_flag`); `403 confirmation_required` when a mandate cap is hit and a human must approve (§7) — there is no separate `mandate_exceeded` status; `422` for a request that can never be valid; **`402` is reserved** for the MPP / x402 payment challenge of §9 and is never returned by the REST API itself. A write against a paused flow answers with *why* and *what fixes it* in one response (`flow_paused_charge_failed` carries the failed charge and the payer's re-authentication url; `flow_paused_underfunded` carries `exhausted_at`, `shortfall` and the funding instructions) |
| Pagination | cursor: `data`, `has_more`, `next_cursor`; `limit ≤ 100` |
| Expansion | `expand[]=payee.balance`, dot paths, depth ≤ 4 |
| Rate limits | per key; `429 rate_limited` with `Retry-After` |

---

## 2. Objects

```
Account        acct_   your tenancy; modes test/live; default version; event destinations; holding_level {party|platform|own} (read-only: the deployment's level, narrowable per account); flags[] (read-only); default_pipe
Pipe           pipe_   the configured PATH a flow runs through (a flow is the money; a pipe is the plumbing; many flows share one pipe); configuration rows registered by plugins:
                       name,
                       holding_level {party|platform|own},
                       funding_shape {stripe_direct | polar_usage                                  — the DIRECT pipes: the payee is the merchant; money goes payer → payee's own provider account
                                      | stripe_cash_balance | stripe_card_reserve | stripe_connected_payer_debit | moov_wallet | arrears_destination_charge | platform_prepay | own_account | digital_dollar
                                      | <plugin-registered>},                                      — the BALANCE pipes (later): a prefunded balance, a runway, settlement windows
                       funding_rail, payout_rail                          (rail id strings),
                       funding_modes[] ⊆ {reserve | charge | prefund | arrears | manual}   — which funding policies may run on this pipe: stripe_direct allows reserve (authorize the next block on the
                                                                            payee's account, capture what accrued) and charge (one direct charge per window); the balance pipes add prefund, arrears, manual
                       rail_cost_payer {payee (default in stripe_direct) | payer | platform},
                       payout_control {rail_schedule | ever_triggered}   — rail_schedule: the provider's own daily/weekly/monthly schedule runs the payee's account, nothing held back
                                                                            (the only value on stripe_direct: a platform cannot create payouts on a Standard account);
                                                                            ever_triggered (balance pipes, later): the connected account is on manual payouts that Ever's payout-schedule plugin triggers,
                                                                            which is what enables a 12 h cadence, a time of day, min_amount, holds, cooling, reserves and cliffs — and carries the note
                                                                            "Ever directs release from your account"
                       fx_point {transfer | payout}                      — transfer at Level 0 (once per settlement window per payee); payout at Level 1
                       release_policy {tiered_at_risk (default) | finality_wait},
                       cooling_hours {72 | 48 | 24 by payee tier}        (ever_triggered only),
                       free_payout_schedule (ISO duration; P1W on hosted rails — weekly free, a daily payout carries the rail's own cost shown per payout, instant 1%)   (ever_triggered only),
                       compliance_notes[] (generated strings; shown to the party configuring the pipe and in the docs), flags_required[] (deployment flag names)
Payer          pyr_    payment_methods[] (saved once on Ever's platform customer; cloned per payee account by the pipe), funding_policy, default_pipe, tier, mandates[],
                       charges{next{at, amount, pipe}, today, this_week}                     — direct pipes
                       balance{available, runway (ISO 8601), runway_seconds, exhausts_at, net_rate}, funding_sources[]   — balance pipes (later)
Payee          pye_    connect{provider{stripe|polar}, account_id, status{connected|needs_attention|disconnected}, dashboard_url}, payout_policy, standing, link, tax_identity, agents[],
                       balance{earned, charged, provider_balance{available, pending, as_of}}  — direct pipes: `earned` ticks; `charged` is what has been charged to payers so far;
                                                                                              `provider_balance` mirrors the payee's own Stripe balance (Balance API), labelled "in your Stripe balance"
                       balance{available, unsettled, pending, owed, earning_rate}              — balance pipes (later): Ever's ledger is the truth for these
Agent          agt_    payee (the operator — the only party ever paid), display_name, public_key (Ed25519; RFC 9421 Signature-Agent), max_inbound_rate,
                       max_per_interval, allowed_payers, flows[], attestations[]  — a sub-payee: its money accrues to the parent's balance with an `agent` dimension; no payout destination of its own
Flow           flow_   payer, payee, pipe, mandate?, rate, rate_exact, status {scheduled|active|paused|frozen|closed},
                       paused_reason {requested | charge_failed | underfunded | lease_expired | max_session | scheduled | payee_unavailable | cap_reached | mandate},
                       time_source, starts_at, ends_at, cap, owed_limit?,
                       — `frozen`: a sanctions hit on either party: no charge, refund or payout is instructed, accrual continues only as a memo, nothing moves; cleared only by the two-person review
                       accrued{amount, as_of}, charged{amount, through}, next_charge{at, amount, kind{capture|charge}},
                       fees{ever{per_second, per_hour, currency, rate_exact}, application{per_second, per_hour, currency, rate_exact, to}?, rail[]{event, amount, paid_by}},
                       segments[], reference, metadata                       (balance pipes add settled, underfunded)
Segment        seg_    from, through, rate, state, reason                      (read-only)
Checkpoint     chk_    flow, through, gross, fees{ever{amount}, application{amount}} (the amounts booked for this checkpoint; Ever's fee leg is the rounding plug — doc 04 §3.4),
                       net, cost, ledger_entry, charge?, attestation{type, uri, hash, signed_by}, receipt   (read-only)
Charge         chg_    flow, payer, payee, pipe, kind{authorize|capture|charge|refund}, amount, application_fee, rail_cost, status, provider_ref, block{from, through}, failure{code, next_action_url}
                       — a direct charge on the payee's provider account, with Ever's fee as the application fee (direct pipes)
Receipt        rcp_    checkpoint, flow, agent?, through, gross, net, attestation_hash, jws   (Ever-signed; the MPP Payment-Receipt / x402 offer-and-receipt shape)
PaymentMethod  pm_     payer, kind{card|us_bank_account}, brand, last4, mandate{accepted_at, text}, status, usable_on[] (the payee accounts it has been cloned to)
                       — only `card` and `us_bank_account` clone (Stripe); a clone is consumed by one charge, so the pipe re-clones per block or window; EU/UK payees need the SetupIntent
                         `on_behalf_of` their account (SCA); the card terms state how the amount is determined (rate × seconds, blocks of up to N hours, first block authorized in advance,
                         only time worked captured) and the cancellation path (pause or close); the ACH mandate says the authorization extends to connected accounts, discloses the
                         variable amount or a range, and gives 7 days' notice of a timing change
Funding        fnd_    payer, kind{charge|deposit|draw|capture}, amount, status, final_at, rail_ref        (balance pipes, later)
Reservation    rsv_    payer, amount, expires_at, captured, status, adopted_from?   (a rail authorization Ever created, or one adopted by reference — Ever Now's checkout hold made on the same payee account)
Payout         po_     payee, amount, destination, speed{standard|instant}, fee, status, arrives_by   (balance pipes; on a direct pipe payouts are the payee's own at the provider and are mirrored read-only)
Refund         rf_     payer, charge, amount, status
Dispute        dsp_    charge|funding, amount, status, evidence_export, recovery[]              (read-only; on a direct pipe the payee is merchant of record and Ever supplies the evidence)
Mandate        mnd_    payer, grantee{account|key}, allowed_payees, max_rate, max_per_interval{amount, interval}, max_flow_total,
                       requires_confirmation_above, expires_at, revoked_at
Approval       apr_    mandate, action, amount, requested_by, approved_by, expires_at, used_at   (one approval object, one explicit expiry — §7)
FundingSource  fs_     payer, kind{card|bank_debit|bank_transfer|vrp_mandate|digital_dollar}, scheme{ach|sdd_core|sdd_b2b|bacs|cvrp}, rail, last4, status,
                       instructions{account_number|iban|sort_code, beneficiary_name (verbatim — the only name to type), reference}   (balance pipes, later)
PayoutDest.    pd_     payee, kind{bank|card|paypal|digital_dollar}, rail, last4, status, instant_eligible, account_holder_name,
                       name_check{result{match|close_match|no_match|not_possible}, suggested_name, checked_at},
                       usable_for_instant_after (tiered cooling after a destination change: 72 h · 48 h · 24 h by trust tier)   (balance pipes, later)
Pool           pool_   owner, members[]{payee, shares}, remaining_member, fee?, flows[]        (doc 18; later at the API)
Payment        pmt_    payer, payee|pool, amount, effective_at, reason, status, schedule?        (a one-off payment; also the unit of an MPP `subscription`, §9; later at the API)
FxQuote        pq_     pair, rate, rate_type{locked|indicative}, lock_expires_at, provider, reference{source, rate, as_of}, markup, components[], disclosure   (later)
Event          evt_    type, created, reason{request{id, idempotency_key}}, related_object{id, type, url}  (thin by default)
WebhookEndpoint we_    url, enabled_events[], version, secret (whsec_…; returned once at creation and at rotation), status
ApiKey         key_    kind{publishable|restricted|secret}, agent, mandate?, scopes[], prefix, last4, version_pin, last_used_at, status   (the key itself is returned once)
Entitlement    ent_    account, type{rail_limits|cadence_limits|support}, limits, granted_by, granted_at, revoked_at   (narrows behaviour only; §12)
TestClock      tc_     frozen_time, status                                      (test mode only)
Statement      stm_    party, window, totals, seq_no (per payee), self_billing, legend[], vat{rate, amount}, fx{rate, source, at}, format{pdf|ubl|cii|ksef}, immutable_at, download   (read-only once numbered)
TaxIdentity    tid_    party, kind{w9|w8ben|w8ben_e|eu_vat|uk_vat}, legal_name, tin_status{unverified|verified|mismatch|missing}, tax_residence_country, entity_type, signed_at, expires_at   (TIN never returned; balance pipes — on stripe_direct the payee is Stripe's direct customer and Stripe's own 1099-K treatment applies)
PayPeriod      pp_     employer, schedule, start, end, close_at, status, accrual_by_employee[] (gross by earning type and rate; hours by date and work location), funding_gate{partner_funding_status, credit_limit, covered, shortfall}   (W2_PAYROLL flag)
```

**Balances.** On a direct pipe the payee's three honest numbers are **earned** (the sum of live
accrual across flows — the number a widget ticks, rounded down for display), **charged** (what has
been charged to payers so far: captured blocks and settled windows) and **in your Stripe balance**
(`provider_balance{available, pending}`, Stripe's own figures mirrored from the Balance API with
`as_of`; the payee's own Stripe schedule releases it). The payer's numbers are **next charge** (`at`,
`amount`) and **charged today / this week**. Balance pipes (later) add Ever's ledger balances:
`available` (settled into the payee's own account, or released there at risk under the pipe's
release policy), `unsettled` (checkpointed but not yet carried by the settlement window — shown as
*"arriving"*), `pending` (carried, waiting for finality or a tier release), `owed` (a memo, never
money), and the payer's `runway`. In every pipe `available` is a step function that moves only when
money is booked; only `earned` ticks. Balances are sub-resources (`GET /v1/payees/{id}/balance`) and
also arrive over the live stream.

**Pipes.** Every account has a default pipe (`account.default_pipe`; a payer may name its own). The
hosted default is **`stripe_direct`** = `{holding_level: party, funding_rail: stripe,
payout_rail: stripe, funding_modes: [reserve, charge], rail_cost_payer: payee, payout_control:
rail_schedule, fx_point: transfer, flags_required: []}`, USD only — *the payee is the merchant*: the payee connects their own Stripe account (Connect Standard, OAuth;
Stripe hosts onboarding, KYC, payouts including Stripe's own Instant Payouts, disputes and tax
forms); the payer saves a payment method once (card via SetupIntent off-session, or a US bank
account under an ACH Direct Debit mandate) as a customer on Ever's platform account, which holds no
money; creating the pipe for a payer–payee pair clones the payment method to the payee's account
and creates the payer as a customer there; every charge is a **direct charge** on the payee's
account with Ever's fee as the application fee. Cards default to `reserve` (**one authorization per
block, one capture, the remainder reversed, never stacked**; the next block is
authorized when the previous one is captured); bank debits default to `charge` per window (daily),
with the 60-day return note. The Standard accounts run with `losses: stripe`, `fees: account` and no
platform controls (Stripe files the payee's 1099-K for card volume; the payer files 1099-NEC for the
rest; `on_missing_tin: pause` is the only tax mode on this pipe; surcharging is off by default and,
when on, credit-only, state-gated and acquirer-notified). Money never rests anywhere Ever controls. A flow may name its pipe (`POST
/v1/flows {"pipe": "pipe_…"}`); otherwise it runs through the payer's default, else the account's.
Every funding shape is supported at once; the choice is per customer and per flow. Each pipe setting
generates a compliance note that the configuring party sees as they choose it (doc 10 §3.1, doc 11
§1); `flags_required[]` lists the deployment flags a pipe needs before it can be used, and a pipe
whose flags are off is refused with `409 pipe_requires_flag`.

---

## 3. Endpoints

```
Pipes
  POST   /v1/pipes                                       create {name, holding_level?, funding_shape, funding_rail, payout_rail, funding_modes?, rail_cost_payer?, payout_control?, fx_point?, release_policy?, cooling_hours?, free_payout_schedule?}
  GET    /v1/pipes/{id}        GET /v1/pipes             read, list
  PATCH  /v1/pipes/{id}                                  update (a change applies to flows opened afterwards; running flows keep theirs until closed)
  GET    /v1/pipes/{id}/compliance_notes                 the notes generated from this pipe's settings, with the flags each setting requires
Connect (the payee's own provider account)
  POST   /v1/payees/{id}/connect/sessions                start Stripe Connect Standard OAuth (existing or new account; returns url) — later: {provider: "polar"}
  GET    /v1/connect/callback                            the OAuth return; Ever stores the account id and the dashboard link only
  POST   /v1/payees/{id}/connect/disconnect              revoke; flows on that payee pause with reason payee_unavailable
Payers
  POST   /v1/payers                                     create {name, email, external_id, funding_policy?, default_pipe?}
  GET    /v1/payers/{id}        GET /v1/payers           read, list
  PATCH  /v1/payers/{id}                                 update funding_policy, default_pipe, metadata
  POST   /v1/payers/{id}/payment_methods/setup_session   hosted page to save a card (SetupIntent, off-session) or a US bank account (ACH mandate) once; returns url
  GET    /v1/payers/{id}/payment_methods   DELETE /v1/payers/{id}/payment_methods/{pm}
  GET    /v1/payers/{id}/charges                         what this payer has been charged, by flow and pipe
  GET    /v1/payers/{id}/state                           one document: standing, next charge, flows, mandates, entitlements (§12)
  POST   /v1/payers/{id}/offboard                        close flows, release reservations, keep the records
  — balance pipes (later) —
  POST   /v1/payers/{id}/funding_sources/setup_session   hosted page to add a card/bank debit for a prefunded balance (returns url)
  GET    /v1/payers/{id}/funding_sources   DELETE /v1/payers/{id}/funding_sources/{fs}
  GET    /v1/payers/{id}/funding_instructions            bank-transfer details for prefunding (idempotent)
  POST   /v1/payers/{id}/fundings                        manual top-up {amount, source}
  GET    /v1/payers/{id}/fundings   GET /v1/fundings/{id}
  GET    /v1/payers/{id}/balance                         {available, runway, exhausts_at, outflow_rate}
  POST   /v1/payers/{id}/refunds                         return unspent prefund {amount?}
  GET    /v1/payers/{id}/statements?window=2026-10
Payees
  POST   /v1/payees                                      create {name, email, external_id, country, payout_policy?}
  GET    /v1/payees/{id}/standing                        can_receive | needs_connect{url} | needs_attention{url, reason} | restricted{reason}   (from the provider's account status)
  PATCH  /v1/payees/{id}                                 payout_policy, metadata
  GET    /v1/payees/{id}/balance                         direct pipes: {earned, charged, provider_balance{available, pending, as_of}}; balance pipes add {available, unsettled, pending, owed, earning_rate}
  GET    /v1/payees/{id}/charges                         charges made on this payee's account by Ever, with application fees and provider costs
  GET    /v1/payees/{id}/payouts   GET /v1/payouts/{id}  list, read (direct pipes: mirrored from the provider, read-only)
  GET    /v1/payees/{id}/statements?window=2026-10   GET /v1/statements/{id}   GET /v1/statements/{id}/download?format=pdf|ubl|cii
  GET    /v1/payees/{id}/receipts                        signed checkpoint receipts (the REST equivalent of the MCP tool `ever_pay_get_receipts`)
  GET    /v1/payees/{id}/state                           one document (§12)
  POST   /v1/payees/{id}/offboard                        close flows, disconnect, keep the records
  — balance pipes (later) —
  POST   /v1/payees/{id}/onboarding_session              hosted identity verification for an Ever-created connected account (returns url)
  POST   /v1/payees/{id}/payout_destinations/setup_session
  GET    /v1/payees/{id}/payout_destinations   DELETE /v1/payees/{id}/payout_destinations/{pd}
  POST   /v1/payees/{id}/payouts                         withdraw now {amount?, destination?, speed}
  POST   /v1/payees/{id}/payouts/quote                   fee + arrival preview, valid until expires_at; with a foreign-currency
                                                         destination: fx{pair, rate, rate_type locked|indicative, lock_expires_at,
                                                         provider, reference{source: ecb, rate, as_of}, markup, components,
                                                         disclosure{jurisdiction, text}}, destination_amount{exactness: guaranteed}
  POST   /v1/payees/{id}/payouts  … "quote": "pq_…"       a stale quote → 409 quote_expired with a fresh quote in the body
  GET    /v1/payees/{id}/balance  … "indicative": [...]    per destination currency, always rate_type indicative
  POST   /v1/payees/{id}/tax_identity/session            hosted W-9 / W-8 collection (returns url)
  GET    /v1/payees/{id}/tax_identity                    status only; the TIN is never returned
Agents (sub-payees)
  POST   /v1/agents                                      {payee, display_name, public_key, max_inbound_rate?, max_per_interval?, allowed_payers?}
  GET    /v1/agents/{id}        GET /v1/agents?payee=     read, list
  PATCH  /v1/agents/{id}                                 caps, allowed_payers, status
  GET    /v1/agents/{id}/receipts                        signed receipts for this agent's flows
Flows
  POST   /v1/flows/quote                                 {payer, payee, rate, pipe?, fees?} → fees{ever{per_second, per_hour}, application?, rail[]{event, amount, paid_by}}, the first charge, the pipe's notes; nothing opens
  POST   /v1/flows                                       open {payer, payee, rate, pipe?, time_source?, starts_at?, ends_at?, cap?, fees?, mandate?, reference?}
  GET    /v1/flows/{id}        GET /v1/flows?payer=&payee=&pipe=&status=
  POST   /v1/flows/{id}/pause                            {reason?}
  POST   /v1/flows/{id}/resume
  POST   /v1/flows/{id}/rate                             {rate, effective_at?}   (raising needs payer authority)
  POST   /v1/flows/{id}/close                            final checkpoint; the last block is captured for exactly what accrued
  POST   /v1/flows/{id}/heartbeat                        time_source: heartbeat
  POST   /v1/flows/{id}/intervals                        time_source: reported — [{from, to}]
  GET    /v1/flows/{id}/segments     GET /v1/flows/{id}/checkpoints     GET /v1/flows/{id}/charges     GET /v1/flows/{id}/receipts
Charges, refunds, disputes
  GET    /v1/charges   GET /v1/charges/{id}              read-only: every authorize / capture / charge Ever instructed, with its provider reference
  POST   /v1/charges/{id}/refund                         {amount?} — a refund of a captured charge, issued on the payee's account (the payee's authority or the platform's mandate)
  GET    /v1/refunds/{id}
  GET    /v1/disputes   GET /v1/disputes/{id}            read-only; GET /v1/disputes/{id}/evidence exports the flow's segments, heartbeats, intervals and receipts as the evidence pack
Reservations
  GET    /v1/payers/{id}/reservations   GET /v1/reservations/{id}   POST /v1/reservations/{id}/release
  POST   /v1/payers/{id}/reservations/adopt              adopt an authorization already made on the payee's account by reference {rail, rail_ref, amount} (Ever Now's checkout hold; spec 008)
Receipts
  GET    /v1/receipts/{id}                               one signed receipt; verifiable offline against /.well-known/jwks.json
Composition (doc 18; in the engine, later at the API)
  POST   /v1/pools                                       {owner, members: [{payee, shares}], remaining_member?, fee?}
  GET    /v1/pools/{id}        GET /v1/pools?owner=       read, list (members and shares expanded)
  POST   /v1/pools/{id}/members   PATCH /v1/pools/{id}/members/{payee}   DELETE …   share changes are segment boundaries on every derived flow
  POST   /v1/payments                                    one-off payment {payer, payee|pool, amount, effective_at?, reason}
  GET    /v1/payments/{id}     GET /v1/payments?payer=&payee=
  POST   /v1/flows  … with "relay": true                 the payee may fund its own outflows from this inflow
  POST   /v1/flows  … with "schedule": {starts_at, nothing_until, steps: [{at, rate}], ends_at}
  GET    /v1/payees/{id}/balance                         adds final_after, net_rate; GET /v1/payers/{id} adds net_rate
Mandates and approvals
  POST   /v1/mandates   GET /v1/mandates/{id}   GET /v1/mandates?payer=&grantee=   POST /v1/mandates/{id}/revoke
  GET    /v1/approvals/{id}                              the approval object a `403 confirmation_required` points at (§7)
FX (later)
  POST   /v1/fx_quotes                                   {pair, amount, lock: true|false} → pq_ (locked quotes carry lock_expires_at)
  GET    /v1/fx_quotes/{id}
Pay periods (W2_PAYROLL flag; spec 012)
  GET    /v1/pay_periods   GET /v1/pay_periods/{id}   POST /v1/pay_periods/{id}/close
Platform (accounts acting for their users)
  POST   /v1/connect/sessions                            OAuth 2.1 / hosted consent for a payer or payee to join your platform (later)
Keys
  POST   /v1/api_keys   GET /v1/api_keys   GET /v1/api_keys/{id}   PATCH /v1/api_keys/{id}   POST /v1/api_keys/{id}/roll   DELETE /v1/api_keys/{id}
Events & webhooks
  GET    /v1/events   GET /v1/events/{id}
  POST   /v1/webhook_endpoints   GET /v1/webhook_endpoints   GET /v1/webhook_endpoints/{id}   PATCH /v1/webhook_endpoints/{id}   DELETE /v1/webhook_endpoints/{id}
  POST   /v1/webhook_endpoints/{id}/rotate_secret   GET /v1/webhook_endpoints/{id}/deliveries   POST /v1/events/{id}/redeliver
Live
  GET    /v1/live?topics=flow:flow_…,payee:pye_…         text/event-stream
Test mode only
  POST   /v1/test_clocks {frozen_time}   POST /v1/test_clocks/{id}/advance {to}   DELETE /v1/test_clocks/{id}
  POST   /v1/simulations/charges/{id}/{succeed|fail|dispute}
  POST   /v1/simulations/reservations/{id}/decline_next_capture
  POST   /v1/simulations/fundings/{id}/{succeed|fail|dispute}   POST /v1/simulations/payouts/{id}/{pay|fail}   (balance pipes)
Meta
  GET    /v1/meta                                        version, plugins enabled, rails and their economics, holding_level, flags, pipes available (so an integrator can see which mode they are on), the sign-in buttons, the operator's terms_url and privacy_url
```

### 3.1 Opening a flow — the whole contract in one request
```http
POST /v1/flows
Idempotency-Key: contract-42-start
Content-Type: application/json

{ "payer": "pyr_01JBX…", "payee": "pye_01JBY…", "pipe": "pipe_01JBW…",
  "rate": { "amount": "120.00", "currency": "USD", "per": "hour" },
  "time_source": { "kind": "heartbeat", "lease": "PT60S" },
  "cap": { "amount": "4800.00", "currency": "USD" },
  "fees": { "application": { "amount": "12.00", "currency": "USD", "per": "hour", "to": "acct_marketplace" } },
  "reference": "marketplace:contract:42", "metadata": { "project": "Atlas" } }
```
```json
{ "id": "flow_01JBZ…", "object": "flow", "status": "active",
  "pipe": "pipe_01JBW…",
  "rate": { "amount": "120.00", "currency": "USD", "per": "hour" },
  "rate_exact": { "num": "10", "den": "3" },
  "fees": {
    "ever":        { "per_second": "0.000167", "per_hour": "0.60", "currency": "USD", "rate_exact": { "num": "1", "den": "60000" } },
    "application": { "per_second": "0.003333", "per_hour": "12.00", "currency": "USD", "rate_exact": { "num": "1", "den": "3" }, "to": "acct_marketplace" },
    "rail": [ { "event": "card_block_capture", "amount": "3.78", "currency": "USD", "paid_by": "payee", "note": "Stripe's processing fee on a $120.00 capture, as published 2026-10-31" } ] },
  "accrued": { "amount": "0.00", "currency": "USD", "as_of": "2026-10-31T14:00:00.000000000Z" },
  "charged": { "amount": "0.00", "currency": "USD", "through": null },
  "next_charge": { "at": "2026-10-31T15:00:00Z", "amount": "120.00", "kind": "capture", "reservation": "rsv_…" },
  "segments": [ { "id": "seg_…", "from": "2026-10-31T14:00:00.000000000Z", "through": null, "state": "accruing" } ],
  "livemode": false, "created": "2026-10-31T14:00:00Z", "idempotency_key": "contract-42-start" }
```
On `stripe_direct` the open authorized the first one-hour block on the payer's saved card, on the
payee's account; at the block's end exactly the accrued amount is captured (Ever's fee as the
application fee) and the next block authorized. Ever's fee is derived from the rate (0.5% of it by
default, capped by the plan) and **stored and shown as a rate**: `per_second` and `per_hour` are
display strings rounded down; `rate_exact` is the truth; the amount booked at each checkpoint is
`checkpoint.fees.ever.amount`, and that fee leg is the rounding plug (the payee never loses a cent
to rounding; doc 04 §3.4, doc 18 law 4). The application fee is a rate the platform
states in the request in the same shape as `rate`; on a direct pipe it is collected together with
Ever's as the provider's application fee and transferred to the platform's account each window.
Refusals are `409` problems: `payee_not_connected` (with the connect url), `payer_has_no_payment_method`
(with the setup-session url), `pipe_requires_flag` (with the flag and its note); on balance pipes
`insufficient_runway` (with `shortfall` and the funding instructions); a mandate cap is `403
confirmation_required` (with the `confirmation_url`, §7).

---

## 4. Events and webhooks

**Thin events by default**: `{id, object:"event", type, created,
livemode, reason{type, request{id, idempotency_key}}, related_object{id, type, url}}`; fetch the
object for its current state. Snapshot events (with `data.object` and `previous_attributes`) are an
opt-in per endpoint, pinned to a version.

**Naming rule**: `object.verb_in_past_tense` (`flow.paused`, `charge.captured`); an event names a
fact that has already happened. Two exceptions are kept because they read better as states and are
documented as such: `payer.runway_low` (a threshold crossing on balance pipes; carries
`lead_seconds`) and `reconciliation.break` (a case opened). Nothing else may break the rule, and the
AsyncAPI document is checked against it.

Types:
```
flow.opened flow.paused flow.resumed flow.rate_changed flow.rate_change_refused flow.checkpointed flow.closed
flow.lease_expired flow.cap_reached flow.intervals_reported flow.schedule_step_reached flow.cliff_released
flow.frozen flow.unfrozen (a sanctions hit and its two-person clearance)
charge.authorized charge.captured charge.failed (pauses the flow at once; carries next_action_url) charge.refunded charge.disputed
payee.connected payee.connect_needs_attention payee.disconnected payee.balance_updated (coalesced, ≤ 1/min; includes the provider mirror) payee.standing_changed payee.state_changed payee.offboarded
payer.payment_method_saved payer.payment_method_removed payer.payment_method_expiring payer.state_changed payer.offboarded
dispute.opened dispute.evidence_due dispute.won dispute.lost
pipe.created pipe.updated
reservation.created reservation.adopted reservation.captured reservation.released reservation.declined reservation.expiring reservation.expired
mandate.created mandate.revoked approval.requested approval.granted approval.expired
entitlement.granted entitlement.revoked
api_key.created api_key.rolled api_key.revoked
statement.issued
agent.created agent.budget_exceeded checkpoint.receipt_issued attestation.accepted attestation.rejected
— balance pipes (later) —
flow.underfunded payer.runway_low (at runway_min and again at half; carries lead_seconds, exhausts_at) payer.exhausted payer.funded payer.tier_changed
funding.created funding.succeeded funding.failed funding.finalized funding.disputed funding.dispute_closed
funding_source.added funding_source.removed
settlement.posted settlement.deferred (below the rail minimum; rolls forward as `unsettled`) reconciliation.break
payout.created payout.in_transit payout.paid payout.failed payout.reversed
payee.tier_changed payee.released_at_risk (a tier released card money before finality; the amount is marked in the ledger)
payout_destination.added payout_destination.name_checked payout_destination.changed (starts the tier's instant cooling: 72 / 48 / 24 h) payout_destination.removed
pool.created pool.members_changed  payment.created payment.posted payment.failed
tax.identity_required tax.identity_verified tax.withholding_started tax.withholding_stopped tax.form_filed
pay_period.closed pay_period.funding_short pay_period.paid            (W2_PAYROLL flag)
```
(There is no `mandate.exceeded` event: a cap hit is `approval.requested`, and the API answer is
`403 confirmation_required`.)

**Delivery**: Standard Webhooks headers (`webhook-id`, `webhook-timestamp`, `webhook-signature:
v1,<base64 HMAC-SHA256 over id.timestamp.body>`) and a second signature header,
`Ever-Pay-Signature: t=<ts>,v1=<hex>`; 5-minute tolerance; 10-second 2xx deadline; **exponential retries
over 72 hours in live mode (about ten attempts), three in test mode**; an endpoint failing for
72 hours is disabled with a notice; no ordering guarantee; dedupe by event id; secret rotation with a
24-hour overlap (dual-key window); replay from the dashboard or `GET /v1/events` for 30 days.
Deliveries are drained from the transactional outbox by the `webhooks` plugin: an event exists only
after its fact is committed.

---

## 5. The live stream (SSE)

`GET /v1/live?topics=flow:flow_…,payer:pyr_…,payee:pye_…` with `Accept: text/event-stream` and a
publishable key plus a short-lived `client_secret` for browser widgets. Messages carry `id:` so the
browser resends `Last-Event-ID` on reconnect, and `retry:`.

```
event: sync
id: 01JBZ…
data: {"flow":"flow_01JBZ…","settled":"29.06","residue_nano":666666666,"rate_exact":{"num":"10","den":"3"},
       "state":"accruing","settled_through":"2026-10-31T14:14:32.000000000Z",
       "stops_at":"2026-10-31T15:00:00.000000000Z","server_now":"2026-10-31T14:14:32.000Z"}
```
`settled_through` is the instant of the last checkpoint — everything before it is inside `settled`
and `residue_nano`, so the client adds accrual only from that instant: `accrued = settled×10⁹ +
residue + rate_exact × (min(client_now, stops_at) − settled_through + skew)`. `stops_at` is the
earliest of the end of the authorized block (direct pipes), `exhausts_at` (balance pipes), the cap
instant, `ends_at`, `lease_until` and the session end; the client clamps to it, so a ticker with the
stream down never shows money the payee has not earned. A `sync` is sent on every state change and
at most once a minute otherwise; the client ticks the accrual locally (doc 04 §9). **No money action
is ever accepted over the stream.** Topics are redacted to public fields by an allow-list per event
type (Ever Now's `PublicProjection`), denying by default.

---

## 6. Test mode, test clocks and simulations

- A test account mirrors live; test keys see only test objects. The fake rail scripts outcomes.
- **Test clocks** (the headline testing feature — streams are about time):
  `POST /v1/test_clocks {frozen_time}` → create payers, payees and flows with `test_clock: tc_…` →
  `POST /v1/test_clocks/{id}/advance {to}` runs accrual, checkpoints, charge blocks and windows,
  funding and payout policies at the frozen time and **fires every webhook that would have fired**.
  Forward only; ≤ 90 days per advance; ≤ 50 flows per clock; deleting a clock deletes its objects.
  *"Watch a month of streaming in ten seconds."* Test clocks cover the whole money path.
- **Simulations** fabricate the outside world: make a charge succeed/fail/dispute, the next capture
  decline, and on balance pipes a funding succeed/fail/dispute or a payout pay/fail.
- **CLI**: `pay listen --forward-to localhost:4242/webhooks`, `pay trigger flow.paused`,
  `pay fixtures flows.json` (fixtures reference each other with `${name:path}`), `pay clock
  create|advance`, `pay docs <topic>`, `pay agent setup`.
- **`ever-pay-mock`**: an HTTP server generated from the OpenAPI document for offline tests.

---

## 7. Mandates — bounded standing permission (for platforms and agents)

```json
POST /v1/mandates
{ "payer": "pyr_…", "grantee": { "account": "acct_marketplace" },
  "allowed_payees": "any",
  "max_rate": { "amount": "250.00", "currency": "USD", "per": "hour" },
  "max_per_interval": { "amount": "25000.00", "currency": "USD", "interval": "P1W" },
  "max_flow_total": { "amount": "10000.00", "currency": "USD" },
  "requires_confirmation_above": { "amount": "5000.00", "currency": "USD" },
  "expires_at": "2027-10-31T00:00:00Z" }
```
The fields map onto Open Payments grant `limits` + `interval`, AP2 open mandates and Visa's
`declineThreshold`/`effectiveUntilTime`. `max_per_interval.interval` is a **consecutive fixed span
from the mandate's anchor** (`P1D`, `P1W`, `PT12H`); `P1M` is refused for the same reason `per:
"month"` is — a month has no fixed length. A restricted key or an MCP session is **bound** to a
mandate; an action above a cap returns `403 confirmation_required` with a `confirmation_url` and an
`approval` id (`apr_`); once a human approves in the dashboard the caller retries with the issued
`approval_token` — one approval object, one explicit expiry, used
once. Every mandate decision is an audit-log row.

A mandate exports as an **SD-JWT credential** so it can ride inside AP2 open mandates and Mastercard
Verifiable Intent credentials: `max_per_interval` ↔ their budget caps and
recurrence terms, `max_flow_total` ↔ a closed-mandate amount / Visa `declineThreshold` / Stripe SPT
`max_amount`, `allowed_payees` ↔ merchant allowlists, `expires_at` ↔ `exp` / `effectiveUntilTime`,
`requires_confirmation_above` ↔ human-present vs human-not-present, `grantee.key` ↔ the agent key
(`cnf`). `max_rate` has no counterpart anywhere — Ever proposes it as the `ever_rate_budget` constraint
type. **Agents are never payees**: an agent's money accrues to its operator's payee account through a
sub-payee (`agt_`, §2) that carries its own key, caps and flows but no payout destination.

---

## 8. MCP — the agent surface

Served at `pay-mcp.ever.co` on **MCP spec 2026-07-28**: stateless (`server/discover`,
version and capabilities in `_meta`, no `Mcp-Session-Id`), RFC 9728 protected-resource metadata
pointing at Ever's authorization server (RFC 8414, PKCE, RFC 9207 `iss`, Client ID Metadata Documents;
dynamic registration only for legacy clients), RFC 8707 `resource` enforced, `scope` hints with
`insufficient_scope` step-up; scopes `read`, `flows:write`, `money:write`, `payouts:write`, `admin`.
The only bearer alternative is an `agent_`-tagged restricted key — never `sk_` — with a dated cut-over
after which untagged keys are refused. Approvals use **multi-round-trip
requests**: a call above the mandate returns `resultType: "input_required"` with a dashboard URL; the
human approves; the client retries with the `approval_token` — one approval object with one explicit
expiry. `tools/list` is deterministic with `ttlMs` and `cacheScope`. Generated from the OpenAPI
document with hand-curated descriptions; **≈ 16 tools**, not one per endpoint (the test-mode clock
tool is not counted):

```
ever_pay_search_docs          ever_pay_api_read            ever_pay_api_write        (generic, allow-listed)
ever_pay_create_payee         ever_pay_get_balance         ever_pay_get_next_charge   (balance pipes: ever_pay_get_runway)
ever_pay_open_flow            ever_pay_pause_flow          ever_pay_resume_flow
ever_pay_set_flow_rate        ever_pay_close_flow          ever_pay_list_flows
ever_pay_fund_payer    (balance pipes; human confirmation above the mandate)
ever_pay_request_payout (balance pipes; human confirmation by default — on a direct pipe payouts are the payee's own at the provider)
ever_pay_pay_for        (fulfils a `ever` MPP challenge under the caller's mandate — §9)
ever_pay_get_receipts   (signed checkpoint receipts for a flow or an agent — REST: GET /v1/flows/{id}/receipts, GET /v1/agents/{id}/receipts)
ever_pay_advance_test_clock (test mode; via the tasks extension)
```
Every tool is a thin wrapper over a REST endpoint of §3 (constitution VII: a capability reachable in
one surface and not another is a bug). Default approval rules for agent keys: `fund_payer` above a
threshold, `request_payout`, any payout-destination or connected-account change (blocked outright),
mandate creation or raise, closing a flow with `owed > 0`. The server is listed as `co.ever.pay/mcp`
in the MCP Registry (DNS proof for `ever.co`), then in the Stripe Directory and as Claude and ChatGPT
connectors. Tool-call logs appear in the developer dashboard. Agents get the same words developers
get. `ever_pay_get_next_charge` returns the next charge instant and amount; on a balance pipe
`ever_pay_get_runway` returns `runway_seconds`, `exhausts_at`, `net_rate` and the next `runway_low`
instant, so an operator's agent can top up before the pause rather than discover it; the paused-flow
error (§1) carries what fixes it.

---

## 9. Paying for an API by the second — the 402 pattern (later)

Ever Pay is an **MPP payment method** and an **x402 network binding** — never a protocol of its own.

**MPP method `ever`** (`draft-httpauth-payment-01`, 2026-10-26, registers methods under IANA
*Specification Required*; the identifier charset is `a-z`, so `ever`, not `ever-flow`; nothing ties a
method to any particular rail — Stripe's `stripe` method settles card payments and Visa authored
`card`). Session semantics are defined inside the method (no session-intent draft exists yet), so
`ever` defines its own: *open a flow at rate R to payee P; the flow is the channel; Ever's ledger is
the shared state*.
```
HTTP/1.1 402 Payment Required
WWW-Authenticate: Payment id="…" realm="api.example.com" method="ever" intent="session"
  request="<base64url JCS {amount:"0.002", unitType:"second", currency:"USD", recipient:"pye_…",
            methodDetails:{api:"https://pay-api.ever.co", minRunway:"PT10M", acceptsMandate:true}}>"
```
The agent (holding a mandate) opens the flow — `POST /v1/flows`; `409 insufficient_runway` and `403
confirmation_required` surface as MPP `payment-action-required` — and retries with
`Authorization: Payment <base64url {challenge, source:"pyr_…", payload:{action:"open"|"attach"|"close",
flow:"flow_…", credential:<JWS>}}>`. The `credential` is a short-lived Ever-signed JWS over `{flow,
payer, recipient, rate, status, exp}` (JWKS at `/.well-known/jwks.json`), so a server verifies offline
or via `GET /v1/flows/{id}`, checks `recipient`, `rate ≥ amount × units/s`, `status == active` and
runway ≥ `minRunway`, serves while the live stream says `active`, emits `event: payment-need-funding`
when runway falls below the threshold, and returns a
`Payment-Receipt` — `{status, method:"ever", timestamp, reference:"chk_…", flow, accrued,
settled_through, units, rate}` — also as the final SSE event. **Settlement is a checkpoint**; the
server may request one at stream end. Sub-cent accrual is exact to the nanominor; nothing is
rounded away at settlement. `charge` is a
zero-duration flow or a one-off payment; `subscription` is **a schedule of one-off payments
(`pmt_`), one per calendar month** on the day the subscription started — never a flow with `per:
"month"`, which the core refuses because a month has no fixed length (doc 04 §2).

**x402 `batch-settlement` binding `ever:402`** — x402 v2 allows networks that are ordinary payment
rails, named with CAIP-2 identifiers (`ach:us`, `sepa:eu`), lets `asset` be an ISO 4217 code, and
allows `batch-settlement` with USD cents; `upto` is explicitly *not* for streaming. Ever publishes a binding, not a scheme: network `ever:402`, `asset: "USD"`, `amount` in
cents (the per-request maximum), `payTo` the payee link, trust model *credit-backed by the payer's
Ever funding* (the guarantee to the seller is "the flow was active and funded at commit time"), the
same Ever JWS as the commitment, RFC 9421 signatures (`ever-agent-auth`, interoperable with Web Bot
Auth) for agent identity, plus the `offer-and-receipt` and `payment-identifier` extensions. Ever runs
its own **facilitator** at `pay-x402.ever.co` — `GET /supported`, `POST /verify` (credential,
mandate, runway), `POST /settle` (books a checkpoint; `transaction: "chk_…"`) — and it **stays inside
Level 0**: it verifies and books ledger entries between party-held balances; it never holds funds. A
later `auth-capture` binding with `paymentFlow: escrow` maps onto Ever's two-phase hold for one-off
agent jobs with recourse; escrow is Ever holding money, so it ships **behind the `ESCROW` flag**
(doc 11 §1.1), off by default.

**Discovery and delivery.** Prices appear as `x-payment-info.offers[]` on each OpenAPI operation
(`{intent:"session", method:"ever", amount:"0.002", unitType:"second", currency:"USD",
description:"0.002 USD per second"}`) — one price, written one way: a decimal amount per unit of
time, as everywhere else in this API — and in `llms.txt`; `pay validate-402` wraps `npx
mppx@latest validate` plus the x402 facilitator checks. MPP SDK repos refuse external pull requests, so
the method ships as **separate plugin packages** — `@ever-pay/mppx-ever` for `mppx` and the Rust crate
`mpp-ever` implementing the `mpp` crate's method traits — and the method text (`draft-ever-charge-00`,
`draft-ever-session-00`) is proposed to `tempoxyz/mpp-specs` while a copy lives in this repo.
Checkout protocols (AP2 in FIDO, UCP, ACP) are for goods; Ever fits them only as a UCP payment handler
`co.ever.pay` and an AP2 payment-instrument type `ever_flow` with a `ever_rate_budget` mandate
constraint, later (§7).

---

## 10. Docs for people and for machines

Three-column reference (Scalar, MIT, over the committed OpenAPI) with a language switcher across
curl, TypeScript, Python, Go and Rust; task quickstarts (*Stream to a contractor · Pay for an API by
the second · Connect your Stripe account · An agent opens a flow via MCP · Test a month in ten
seconds*); every page served as `.md`; `/llms.txt` with an *Instructions for agents* section (use the
latest version, use restricted agent keys, never ask a user for an `sk_` key, prefer thin events);
`/.well-known/skills/index.json` with a `ever-pay-integrate` skill; `pay docs` in the CLI.

---

## 11. The ten-line integration

```ts
import EverPay from "@ever-pay/sdk";
const pay = new EverPay(process.env.EVER_PAY_KEY!);                  // rk_test_…
const payee = await pay.payees.create({ name: "Alice", email: "alice@example.com", country: "US" });
const connect = await pay.payees.connectSession(payee.id);           // send Alice to connect.url: her own Stripe account
const flow = await pay.flows.open(
  { payer: "pyr_01JBX…", payee: payee.id, rate: { amount: "120.00", currency: "USD", per: "hour" } },
  { idempotencyKey: "contract-42" });                                // runs through the payer's default pipe (stripe_direct)
await pay.flows.pause(flow.id);
await pay.flows.setRate(flow.id, { amount: "130.00", currency: "USD", per: "hour" });
await pay.flows.resume(flow.id);
const balance = await pay.payees.balance(payee.id);                  // { earned, charged, provider_balance }
await pay.flows.close(flow.id);                                      // final checkpoint; the last block captured for exactly what accrued
```

```python
import ever_pay
pay = ever_pay.Client(os.environ["EVER_PAY_KEY"])
payee = pay.payees.create(name="Alice", email="alice@example.com", country="US")
flow = pay.flows.open(payer="pyr_01JBX…", payee=payee.id,
                      rate={"amount": "120.00", "currency": "USD", "per": "hour"},
                      idempotency_key="contract-42")
pay.flows.pause(flow.id); pay.flows.resume(flow.id)
print(pay.payees.balance(payee.id).earned)
pay.flows.close(flow.id)
```

```sh
curl https://pay-api.ever.co/v1/flows -u rk_test_…: -H 'Idempotency-Key: contract-42' \
  -H 'Content-Type: application/json' \
  -d '{"payer":"pyr_01JBX…","payee":"pye_01JBY…","rate":{"amount":"120.00","currency":"USD","per":"hour"}}'
curl -X POST https://pay-api.ever.co/v1/flows/flow_01JBZ…/pause -u rk_test_…:
curl -N 'https://pay-api.ever.co/v1/live?topics=flow:flow_01JBZ…' -u rk_test_…: -H 'Accept: text/event-stream'
```

The agent version is the same verbs as MCP tools, bound to a mandate.

---

## 12. More of the surface

Additions to the surface above:

| Addition | Shape |
|---|---|
| **State object**: `GET /v1/payees/{id}/state` and `/v1/payers/{id}/state` return one document — party, standing, connect status, active flows, balances, mandates, entitlements — plus `payee.state_changed` / `payer.state_changed` events | one read answers "may this party do X" |
| **Balance names**: `balance.settled` (checkpointed into the ledger) and `balance.ongoing` (computed live, exact) beside `earned / charged / provider_balance` on direct pipes and `available / unsettled / pending / owed` on balance pipes; the runway endpoint carries `exhausts_at`, `pauses_at_zero`, `as_of`, `lag_ms` | the two-balance model made explicit |
| **Entitlements** on an account: `plan → entitlement{type, limits}`; an entitlement's `type` (`rail_limits`, `cadence_limits`, `support`) **narrows** what an account may do and never widens it: no entitlement can enable a holding level, a licence-shaped flag or a pipe whose `flags_required` are off — those are deployment flags printed at boot (doc 11 §1.1); `entitlement.granted/revoked` events | plans as data, not code |
| **Event dedup**: every ingested event or report carries `external_id`; duplicates within **32 days** are rejected and counted in the response (`{inserted, duplicates}`) | longer than any calendar month, so a monthly re-send is caught |
| **Cost on checkpoints**: each checkpoint records the rail cost attributable to it (`cost{amount, currency}`), so margin per flow and per party is a query | Ever Pay knows the provider's fee per charge |
| **Webhooks**: Standard Webhooks with a **dual-key rotation window**, exponential retries over 72 hours (about ten attempts), auto-disable after the retry window with a notice, redelivery from the dashboard | the operational half the spec leaves open |
| **SDK version pinning** by import path (`@ever-pay/sdk/2026-10`, `ever_pay.v2026_10`) beside the header | upgrades are a one-line diff |
| **Reverse (self-billing) invoice per payout** as the payee's statement artefact on balance pipes; per-period payee statements carry hours by flow and rate (on `stripe_direct` the payee's own Stripe invoices and 1099-K apply; Ever's statement is the hours-by-rate record) | the model for payee statements |
| **Ingestion helper** in the SDKs: `pay.flows.while(flow, async () => work)` opens/heartbeats/pauses around a unit of work | time measured around the work itself |
| **Agent self-signup, then human claim**: an agent registers anonymously, builds payees/flows in test mode with a 30-day identity assertion, and hands the account to a human via a one-shot claim code | agents first, humans confirm |
| **Embed-host allow-list** for widgets and hosted pages | stops credential phishing through look-alike embeds |
| **Fee billing is a plugin seam** (`fees-billing`): Ever's own fees to integrators that are not collected as application fees on a direct pipe are billed by a provider plugin — `fees-stripe-billing` (Stripe Billing + Tax, Ever as merchant) or `fees-polar` (Polar as merchant of record) — both built; which one a deployment uses is configuration (doc 13 §7) | more providers tomorrow without touching the core |
| **`polar_usage` pipe** (later): the payee is a Polar seller; Ever feeds Polar's usage meter with seconds per flow; Polar, as the payee's merchant of record, bills the payer on Polar's billing cycle and pays the seller; the pipe's note says the cadence is Polar's, not the flow's | a second direct pipe with no Ever-held money |
