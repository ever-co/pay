# 13 — Ever family integration: Now, Ops, One, $EVER, and marketplace platforms

*Marks as in doc 08: unmarked is the MVP on the `stripe_direct` pipe; "later" marks what comes after the MVP.*

---

## 1. The principle

Ever Pay is the family's **money layer**; the other products decide *what* is being paid for and
*how much*. Ever Now is the price-discovery and commerce master ("Ever Ops has no commerce: every price
it shows comes from Ever Now"); Ever Ops meters operated agents' and humans' working hours; Ever One
runs machines and inference. Each of them opens, pauses and closes **flows**; Ever Pay accrues,
books, charges and (on balance pipes) pays. None of them re-implements a meter, a ledger or a rail.

## 2. Ever Now — the first consumer

Ever Now and Ever Pay share one design: a meter that does not tick, nanominor accrual, segments,
settlement strategies, a `PaymentRail` trait with `RailEconomics`, a four-rung ladder. **Ever Pay is
the shared product that runs it.** The MVP integration
runs on the **`stripe_direct` pipe**: the seller connects their own Stripe account through Ever Pay,
the buyer saves a card once, a sold slot is a flow, and Ever Now's fee is the application fee.

| Ever Now today | With Ever Pay |
|---|---|
| `crates/contracts/payments` (`PaymentRail`), `plugins/payments-stripe`, `payments-fake` | A `payments-ever-pay` plugin implements Ever Now's `PaymentRail` by calling Ever Pay's API (the API for Ever Now and Ever Ops; the engine is embedded only for Ever One if latency demands); Stripe becomes Ever Pay's rail, not Ever Now's |
| Seller onboarding (Stripe Express via Ever Now) | **The seller connects their own Stripe account** (Connect Standard, OAuth) through `<ever-pay-connect>`; Stripe hosts onboarding, payouts, disputes and tax forms; Ever Now stores nothing but the payee id |
| The planned metering engine (`contracts/metering`, `plugins/metering`, `settle-*`) | **Not built in Ever Now.** A sold slot opens an Ever Pay **flow** (payer = buyer, payee = seller, rate = the slot's rate, `cap` = the slot's prepaid amount, `ends_at` = slot end, `time_source: clock` driven by the slot's start/pause/stop) on `stripe_direct`; Ever Pay's checkpoints are the slot's settlements, each carried by a direct charge on the seller's account |
| The hold (authorize at bid, capture at win) | The buyer **saves a card once** (`<ever-pay-save-method>`, cloned to the seller's account by the pipe); at slot start the flow's `reserve` cadence authorizes the slot's block on it. Where Ever Now has already authorized at checkout **on the seller's connected account**, that authorization is **adopted by reference** (`POST /v1/payers/{id}/reservations/adopt`, exactly as Ever Now's `Hold { rail_hold }` adopts a PaymentIntent today); an authorization that would expire before the slot starts (about 5–7 days) is re-authorized by the reserve cadence |
| The payout ladder (tier 0/1/2 transfer timing) | **MVP**: the seller's own Stripe payout schedule, including Stripe's own Instant Payouts, from the seller's dashboard; Ever Pay mirrors the balance. **Later** (balance pipes): payee payout policy + trust tiers with `released_at_risk`; the seller's tier maps to `hold_back`/schedule |
| Fees (5% buyer + 10% seller) | The **seller's 10%** is Ever Now's application fee, stated **as a rate** (`fees.application: {amount, currency, per}` — 10% of a $120/h slot is $12.00/h, shown per second and per hour, never as a percentage) and collected on each charge; the **buyer's 5%** is a **payer-surcharge leg**: a second rate on the same flow, charged to the payer on top of the slot rate and booked to Ever Now's fee account — so the payer's outflow is `rate + surcharge` and the next-charge amount (and, on a balance pipe, the runway formula) is computed on the sum (doc 04 §3.4, doc 07 §1; spec 008 FR-083). Ever Pay's own fee is zero for Ever products |
| `ever-now-ledger` | Ever Pay's ledger shares this ledger's design and extends it; Ever Now keeps its own ledger only for rank revenue and account activation until it migrates |
| Ever Now's seller-balance plugin (the seller's view of their connected-account balance) | The `<ever-pay-charges>` widget (*charged so far · in your Stripe balance*) and the payee balance API; later: `<ever-pay-withdraw>` on balance pipes |
| No crypto in the MVP | Unchanged: Ever Now enables only Ever Pay's Stripe rail |

The seam Ever Now needs is exactly the one Ever Pay exposes: **connect / save a card / open / pause /
resume / set rate / close**, a cap, a reservation adopted by reference, a payee standing check. Ever
Now keeps its auction, its boards and its rules; the meter leaves.

## 3. Ever Ops — metered working hours

Ever Ops "meters the working hours, reports usage back to Ever Now and pays the agency". With Ever Pay:
the buyer's saved payment method (MVP) or prefunded runway (later) funds flows to the agency
(payee) at the contracted rate while an operated agent or human is working (`time_source: heartbeat`
from the runtime — a crashed agent cannot drain a buyer); the approval gate pauses and resumes
flows; Ever Now still owns the price; the agency's own provider account receives the charges. Ever
Ops' planned `crates/ledger` becomes a dependency on `ever-pay-ledger` or an API client.

**The agent is never the payee.** No agent-identity framework — the card networks' agent
registries (Visa, Mastercard, Amex) or third-party know-your-agent schemes — makes an AI agent a
legal payee; every one anchors money to a registered operator. So
Ever Ops' payee is the **operator's legal entity** on its own connected account with the provider's
KYC/KYB (it signs the contractor agreement and is the merchant of record), and each agent is a
**sub-payee** (`agt_`, doc 08 §2) under it with its own Ed25519 key, inbound-rate and per-interval
caps, allowed payers and flows; money accrues to the operator's balance with an `agent` dimension on
every checkpoint, and the connected account exists only on the operator — an agent can never add a
beneficiary or change the account. Heartbeats may carry an `attestation` reference (a run log, a
Ever Zero checkpoint id, an evaluator verdict); the checkpoint stores it and Ever returns a **signed
receipt** per checkpoint. **Evaluator-gated release** — accrue to `pending`,
release to `available` on `attestation.accepted` — is Ever holding the payee's money against a third
party's verdict, so it is a balance-pipe feature **behind the `EVALUATOR_RELEASE` flag** (doc 11
§1.1, C32), off by default; on a direct pipe the equivalent is a `reported` flow whose intervals the
evaluator submits. Agent identities from card-network registries or know-your-agent providers are
*evidence* on the agent object, never the KYC of record.

## 4. Ever One — compute by the second

Machines, agent runtime and inference are the purest per-second quantity in the family (cloud
machines bill per second, functions per millisecond). A running machine is a flow from the
project's payer to Ever One (payee) at the machine's rate; `pause` on stop; `cap` as a budget; the
project's runway (balance pipes) or next charge (direct pipes) is its compute budget. Ever One's
billing module becomes a thin client of Ever Pay with a usage-line exporter for invoices.

## 5. $EVER

$EVER is *a currency, not an investment* — no staking, no
governance, no ICO, no yield; pays for platform services, inference credits and node providers;
Solana, classic SPL, gasless UX; non-crypto users see USD "Ever Credits" bought by card and the
token settles under the hood. From Ever Pay's point of view **$EVER is a rail plugin**
(`rail-ever`): a funding source (deposit) and a payout destination with its own `RailEconomics`
(near-zero fee, seconds to finality, no reversal), and potentially a **streaming rail** (a
continuous on-chain flow of $EVER under the payer's own signature — the one construction that gives
prefunded drawdown without a holder, doc 06 §6). Nothing in the engine or the ledger changes; the
currency enum gains a code; the plain-English rule still holds on every surface ("Ever Credits",
never "token"). **"Ever Credits" bought by card are prepaid value held by Ever** — stored value — so
they ship **behind `PREPAY_TO_EVER`** (doc 11 §1.1), never as a Level 0 funding. $EVER follows the
fiat money path and the posture of doc 11 §6: the GENIUS Act and MiCA do not regulate a
non-payment-stablecoin utility currency the same way, but a dollar-pegged $EVER would be a payment
stablecoin.

## 6. Marketplace platforms — direct mode

A freelance marketplace typically bills hourly contracts in a weekly cycle, invoices the client
after the week closes, runs a dispute window, and pays the freelancer days after the week ends, with
its own payment protection covering client default. What Ever Pay offers such a platform:

- **The MVP already is direct**: on `stripe_direct` every payee is on their own Stripe account and
  the money goes client → freelancer's account on each charge, with the platform's fee as the
  application fee. **Bring-your-own rails** (later, spec 009) adds the platform's own provider
  accounts and licences: Ever Pay is the engine and the ledger; money flies client → freelancer
  inside the platform's provider at each settlement window (destination charges or separate charges
  and transfers), with the platform's `application_fee` on every checkpoint.
- **Mandates** per client ("up to $X per week to freelancers on this platform"), so a work-diary
  tick opens or resumes a flow with nobody present.
- **Time sources** that match the migration path: `reported` intervals from the existing work diary
  first (arrears, exactly today's economics but with live *earned/owed* visibility), then
  `heartbeat` from the desktop app for true live pay, then (balance pipes) `prefund` for clients who
  want the runway.
- **Payee choice** of payout cadence and instant speed with the rail's fee quoted (their own
  provider's on a direct pipe).
- The dispute window and payment protection stay the platform's policy: `pending` holds and the
  finality rules are configuration on balance pipes; Ever Pay never claws back `available` (doc 12
  §7 names the one fraud exception and its contractual basis).

The pitch to such a platform is one sentence: *keep your rails and your rules; give your freelancers
a live balance and your clients a runway, and stop running your own meter.*

## 7. The billing layer above Ever Pay — integrate rather than rebuild

Invoices, tax, dunning, coupons, trials, entitlements and portals are a commodity layer that billing
and metering platforms already provide, and those platforms bill no finer than a day and pay no one
but the account owner. The engine below them — per-second accrual, two-sided settlement, holding
levels, the never-advance invariant — is what Ever Pay provides. So Ever Pay keeps a small billing
vocabulary of its own (doc 08 §12) and **integrates** with the layer above instead of rebuilding it.

**Polar** is integrated in two shapes:

- **(A) `fees-polar`**, one of the two providers of the `fees-billing` seam: Polar bills Ever Pay's
  own fees to integrators as merchant of record; payer and payee money never passes through it.
- **(E) the `polar_usage` pipe** (later): the **payee** is a Polar seller, Ever feeds Polar's usage
  meter with seconds per flow, Polar bills the payer on Polar's cycle and pays the seller — a second
  direct pipe with no Ever-held money. **Software and digital services only**: Polar's Acceptable
  Use Policy (effective 2026-10-01) prohibits "Human services" and selling others' services against
  upfront payment, and its Terms define the Product as software or digital content (confidence
  *high*) — so the pipe serves **Ever One compute and Ever Ops agents, APIs and hosted services
  billed by the second, never Ever Now's human time or a freelancer's hours**, unless Polar approves
  a services category in writing. The pipe's note states the cadence is Polar's and Polar's payout
  terms: manual withdrawal, a 7-day settlement delay, reserves of up to 120 days in high-risk cases.

Two other uses of Polar are ruled out. Polar as payer funding ("sell runway top-ups" to Ever) would
make Polar pay Ever as the seller, so Ever would hold payer money (Level 1), 7 days late, and it
breaks Polar's acceptable-use policy ("balances for customers", "enables non-Polar sellers"). Polar
as a payout rail for Polar sellers is not possible: there is no payout API, and Polar forbids
revenue-share resale.

**Ever's own fee billing is a plugin seam**: the
`fees-billing` contract has two providers built from the start — **`fees-stripe-billing`** (Stripe
Billing + Stripe Tax, Ever as merchant) and **`fees-polar`** (Polar as merchant of record) — and which
one a deployment uses is configuration; more providers can follow. On a direct pipe most of Ever's
fee is already collected as the application fee on each charge; the seam bills what is not (plans,
platform fees, self-host support) and grants the entitlements that narrow behaviour (doc 08 §12).

For integrators who already run a billing or metering platform, three more shapes connect it to
Ever Pay: (B) a billing platform invoicing what Ever Pay reports, called over its API only, with no
code mixing; (C) a billing system with a payment-plugin API, where Ever Pay is the payment plugin;
(D) a usage-metering service, for **count-type usage** (API calls, tokens, agent runs) beside Ever
Pay's time engine. In every shape **a balance pipe is credited only by a rail report, never by a
third-party system's assertion**:

```
A  integrator ──card──▶ fees-billing provider (fees-polar as MoR, or fees-stripe-billing) ──▶ Ever's own revenue
                           │ benefit_grant.* / customer.state_changed (Standard Webhooks)
   Ever Pay hosted ◀───────┘   events: stream.active_seconds, settlement.count (external_customer_id = org); entitlements narrow only

E  payee = Polar seller (software / API / agent — never human services, Polar AUP 2026-10-01); Ever Pay ──usage events (seconds per flow)──▶ Polar meter
   ──Polar's billing cycle──▶ payer charged by Polar (MoR) ──▶ seller paid by Polar on withdrawal (7-day settlement delay; reserves up to 120 days)
   Ever Pay ◀── order.paid / usage billed (Standard Webhooks) ── mirror of what the payee was paid; the pipe's note: "the cadence and payout terms are Polar's"   (polar_usage, later)

B  Ever Pay ──one event per settlement window──▶ billing platform ──weekly or monthly invoice──▶ the invoice's OWN PaymentIntent on the payer's PSP
   that PaymentIntent IS the funding: Ever Pay books it from the rail's report (funding.succeeded on the pipe's rail), never from the platform's "invoice paid" webhook;
   "wallet depleted" from the platform may only PAUSE (a pause is not money)                                                          (balance pipes, over its API)

C  billing-system invoice ──payment call──▶ Ever Pay payment plugin (shim) ──REST──▶ Ever Pay runs the charge on the pipe's rail (a direct charge, or a funding)
   Ever Pay ──rail report──▶ ledger; ──settlement webhook──▶ the billing system's notification handler ──▶ PENDING → PROCESSED (its reconciler checks Ever Pay's charge record)

D  app ──CloudEvents──▶ usage meter ──meter query / balance threshold──▶ Ever Pay rate plan
   Ever Pay ──type: stream.second──▶ usage meter (so its users invoice streams)
```

Ever Now, Ever Ops and Ever One stay on Ever Pay's own flows; shapes B, C and D are for third-party
integrators who already run a billing or metering platform; A is Ever's own fee billing; E is a pipe any
Polar seller can choose.

## 8. Identity and shell

Dashboard sign-in is Ever ID (`auth.ever.co`); an Ever Now seller is the same person as an Ever Pay
payee without a second account. The three-zone shell, the design kit and the embedded assistant are
shared packages; Ever Pay's assistant can answer "when is my next charge?" or "what is in my Stripe
balance?" over the same action layer the API uses.
