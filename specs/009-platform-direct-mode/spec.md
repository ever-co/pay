# Feature Specification: 009 — Direct mode for platforms (outline)

**Feature Branch**: `009-platform-direct-mode` · **Status**: outline, not built

**Input**: `docs/13` §6, `docs/02` §7, `docs/11` §1, §7 and §10, `docs/08` §3 (composition).

## Scope
A platform account (a freelance marketplace, an agency, a staffing company) uses Ever Pay as engine and ledger
while money moves inside the platform's **own** provider accounts from its clients to its workers.
**In the MVP every payee already is a Standard account of their own** (`stripe_direct`), so "direct"
is the default shape of the product; this spec adds what a *platform* needs on top: its own provider
accounts and licences, consent flows, platform risk policy, platform fees as rates, and the
composition API that agencies and marketplaces use.

## Stories (to expand)
1. **Bring-your-own rails** — the platform supplies its Stripe keys (and later another processor's); Ever
   Pay orchestrates charges as direct charges on the workers' accounts or (balance pipes) destination
   charges / separate charges and transfers in the platform's account; Ever never sees funds; the
   platform's fee is a rate (`fees.application`, per second and per hour, never a percentage) per
   checkpoint; the platform may absorb rail costs (`rail_cost_payer: platform`).
2. **Connect flow** — OAuth 2.1 / hosted consent for a client (payer) or worker (payee) to join the
   platform's Ever Pay account with a mandate shown in words.
3. **Work-diary import** — `time-reported` intervals in arrears first; `heartbeat` from the desktop
   app later; (balance pipes) `prefund` for clients who want the runway.
4. **Platform risk policy** — the platform sets its own tiers, holds and `owe` limits on its balance
   pipes; Ever Pay never claws back `available` (doc 12 §7 names the fraud exception).
5. **Platform statements and 1099 configuration** — the platform is the TPSO/filer where its pipes
   make it one; exports.
6. **Consumer payers through the platform's checkout** — the only way a consumer pays on Ever Pay;
   a `consumer_payer` capability on the platform account, granted when its
   checkout carries the disclosures of doc 11 C34.
7. **Composition at the API** — pools, members and shares, one-off payments, relays, schedules
   (doc 18; the engine has had them since spec 002), for agencies and marketplaces.

## Functional Requirements
- FR-090 Platform accounts: `platform: true`, bring-your-own provider credentials stored encrypted,
  the platform's pipes (direct and, behind the flags, balance) in its own provider accounts; the
  neutrality test — no Ever balance ever appears in direct mode.
- FR-091 OAuth 2.1 / hosted consent for payers and payees joining a platform (the later
  half of spec 004 FR-032); consent screens name the party and the mandate's limits in words.
- FR-092 Platform fees as rates on every flow and checkpoint; `rail_cost_payer: platform`; the
  platform's own fee-billing through the `fees-billing` seam (`fees-stripe-billing` or `fees-polar`;
  doc 13 §7) for what is not collected as application fees.
- FR-093 Platform risk policy: tiers, holds and `owe` limits per platform on its balance pipes;
  never a claw-back of `available`.
- FR-094 Work-diary import example (`time-reported` intervals from a work diary) and the platform
  statements / 1099 configuration exports.
- FR-095 **Composition at the API**: `POST /v1/pools`, members and shares, `POST /v1/payments`
  (one-off), `relay` flows, schedules with `nothing_until` (`CLIFFS_PENDING` for individuals off);
  pool splits mapped to `k` charges or transfers under one group; dashboard surfaces for pools and
  relays; the agency example end to end.
- FR-096 **`consumer_payer` capability** (doc 11 C34): granted to a platform account only when
  its checkout carries Regulation E preauthorized-transfer disclosures for consumer bank debits
  (written authorization with a copy, 10-day advance notice of a varying amount or an agreed range,
  stop-payment, error resolution), Regulation Z handling on cards, and ROSCA terms for recurring
  online charges (clear and conspicuous material terms before billing details, express informed
  consent, a simple way to stop); without it a platform's payers are businesses (KYB) only; the
  capability is an entitlement that *narrows* nothing and a deployment setting that *enables* the
  disclosures check — never a holding flag.
- FR-097 Mandate templates for platforms ("up to $X per week to workers on this platform") and the
  per-client mandate as the standing permission behind work-diary ticks.
- FR-098 Platform accounts in `apps/admin`: pre-approval state (balance pipes), provider status,
  the platform's pipes and notes.
- FR-099 Reserved.

## Standing tests
Neutrality (no Ever balance ever appears in direct mode), mandate enforcement, fee legs as rates,
pool split exactness at the API, the `consumer_payer` gate refusing a consumer bank debit without the
disclosures (known-dirty control).
