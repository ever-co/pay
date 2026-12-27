# 11 — Compliance architecture, funds flow and risk

***Not legal advice.** This is the design's own compliance assessment: for every pipe and flag it
states the conclusion, the confidence and the sources as read on the date given. An operator gets
its own legal view for its jurisdictions; the questions behind each conclusion are listed in §11.*

---

## 0. The posture in five sentences

1. **The MVP needs no legal paperwork and no special review by the providers, by construction.**
   The default pipe is **`stripe_direct`** — *the payee is the merchant*: the payee connects their
   **own** Stripe account (Connect Standard, OAuth; Stripe hosts onboarding, KYC, payouts, disputes
   and tax forms, and the payee is Stripe's direct customer); the payer saves a payment method once
   on Ever's platform customer, which holds no money; every charge is a **direct charge on the
   payee's account** for the seconds worked, with Ever's per-second fee collected by Stripe as the
   **application fee**. Ever is the payee's billing software on the payee's own account — a
   technical service provider that *instructs* charges and never possesses the funds. **The design
   assessment** (sources read 2026-10-31) finds that under `stripe_direct` Ever neither accepts nor transmits funds
   — outside 31 CFR 1010.100(ff)(5) and the MTMA's "receiving money for transmission" (confidence
   *high*); that it is not Stripe's restricted "payment facilitation", which Stripe defines by
   *receiving settlement funds on behalf of third-party sellers* — Ever receives none, and Stripe's
   own docs name direct charges with application fees as the SaaS pattern (confidence *medium-high*
   that no restricted-business approval is needed; the platform profile is still described to Stripe
   in writing, C4); and that in the EU/UK it is a PSD2 / PSRs technical service provider, not a
   payment initiation service (confidence *medium-high*).
   **Every other pipe carries its own note.** The balance pipes (later) — a prefunded runway in
   a `stripe_cash_balance`, a card reserve on Ever's account, the parties' own balances at Moov, platform-held balances,
   Ever's own accounts — each change who holds what for how long, and each setting prints the
   obligation it creates (§1, doc 10 §3.1). This document never claims "Ever never possesses funds
   and needs no licence" as a fact about the product: it states, per pipe, the lightest shape and
   its note. With `stripe_cash_balance`, for example, the payer's prefund rests in a customer balance
   **on Ever's Stripe account** and transits Ever's platform balance once per settlement window —
   a fact pattern the assessment finds (with the destination-charge shape) **inside** the
   transmission definition, defensible only under the
   federal payment-processor exemption and the state agent-of-payee exemptions with a payee-side
   agreement, needing Stripe's written approval, and **off** in the ~13 US jurisdictions without
   that exemption (AL, AK, DE, DC, FL, MS, NJ, NM, OK, OR, RI, UT, WY as of September 2024;
   Massachusetts added one from 2026-01-01) and **off in the EU/UK**, where the window's transit is
   possession of funds.
2. **Ever Pay never advances money.** On a direct pipe the payee's money is whatever the payer has
   been charged, landing in the payee's own account; on a balance pipe a payee's `available`
   consists only of payer money that has reached the holder and reached finality, or that a trust
   tier released early **at Ever's risk and marked so** (`released_at_risk`; Ever or the platform
   bears the loss and it is never clawed back from the payee). Nobody is ever paid before a payer
   has paid. That invariant keeps the product outside earned-wage-access and consumer-credit
   regimes, whose defining feature is a *provider advance recouped on payday*.
3. **Contractors first; business payers direct.** Paying 1099 contractors (and their equivalents
   abroad) is a proven, licence-light structure; **payers are businesses (KYB) when they come to
   Ever directly, and consumers reach Ever Pay only through a platform's own checkout** (Ever Now,
   marketplaces) under that platform's consumer terms (§7). W-2 wages add
   payment-method, wage-statement, garnishment, payroll-tax-deposit and Reg E questions; they ship
   later through a licensed payroll partner acting as Reporting Agent.
4. **The platform of record is whoever runs the software.** Hosted on Ever's rails, Ever is the
   Connect platform. Bring-your-own-rails and self-hosted operators are their provider's customer
   and inherit every obligation; the software ships with the lightest configuration as its default.
5. **Digital dollars are a payout destination owned by a licensed provider**, never something Ever
   issues, custodies, converts or transmits.

---

## 1. Who holds what — per pipe and holding level

Every pipe (doc 08 §2) is one row of this table and prints its row's note to the party configuring
it. A **direct pipe** is the first column; the **balance pipes** (later) sit at Level 0, 1 or 2.

| Position | **Direct pipe** (`stripe_direct`, the MVP; `polar_usage`, later) | **Level 0 — party-held balance pipes** (later: `stripe_cash_balance`, `stripe_card_reserve`, `moov_wallet`, `arrears_destination_charge`) | **Level 1 — platform-held** (flag) | **Level 2 — own accounts** (P3) |
|---|---|---|---|---|
| The payer's money before it is charged | Stays in the payer's own card or bank account; Ever holds a saved payment method, never money | **`stripe_cash_balance`**: a customer cash balance **on Ever's Stripe platform account**, applicable only to payments through Ever Pay or returned to the payer — the payer owns it, but it sits on Ever's account and is drawn into Ever's platform balance for the window's transfer (C1). **`stripe_card_reserve`**: an authorization on the payer's card; no money moves until capture. **`moov_wallet`**: the payer's own wallet at Moov | The same, or **Ever's platform balance** when the payer prepays Ever (`PREPAY_TO_EVER`) | Payer funds in Ever's safeguarded account |
| The path between payer and payee | A **direct charge on the payee's own account**; the money never touches Ever | One draw per payer per settlement window into Ever's platform balance, then one transfer per payee (separate charges and transfers — `on_behalf_of` is unsupported with `customer_balance`); or a destination charge in arrears | Ever's platform balance, for as long as the payee's cadence says | Ever's account |
| Payee balance | The payee's **own** Stripe (or Polar) balance, under their own agreement, mirrored read-only | Payee's **own** connected account, with a direct Stripe agreement | **Money Ever holds for the payee**, paid out on the payee's schedule | Ever's safeguarded liability to the payee |
| Who releases the payee's money | The payee's own payout schedule at the provider, including the provider's instant payouts (`payout_control: rail_schedule`; a platform cannot create payouts on a Standard account) | `rail_schedule` (the provider's own schedule, nothing held back) **or** `ever_triggered` (manual payouts the payout-schedule plugin triggers — needed for a 12 h cadence, time of day, `min_amount`, holds, cooling, reserves and cliffs; **"Ever directs release from your account"**, flag `EVER_TRIGGERED_PAYOUTS`) | Ever | Ever |
| Ever's platform balance holds | **Only Ever's own application fees** (its revenue) | Ever's fees **and the window's transit** of payer money (minutes to an hour); the 90-day sweep of unreconciled cash-balance funds (C41) | the whole buffer plus prepayments | n/a — Ever's own accounts |
| Integrators' application fees | Collected by the provider on each charge and transferred to the integrator's own account | Transferred to the integrator's own connected account **in the same window**; never left in Ever's balance | same | same |
| Negative-balance liability | **The payee's** (Standard account: the connected account is liable; Ever carries none) | **The platform's** on Express accounts (Stripe's Connect terms as read 2026-10-31; re-verify) — stated once here and referenced from docs 07, 10, 12 | the platform's | Ever's |
| Float interest | Stripe keeps it | Stripe keeps it | Stripe keeps it | Ever's, subject to state law and contract |
| Who is regulated | Stripe (and the payee as its merchant); Ever is software | Stripe; Ever is a platform / technical service provider **if** C1's analysis of the transit and the directing holds | Stripe for the funds; Ever's directing-and-holding is the question C1 answers state by state | Ever |

Ever Pay's ledger (doc 05 §1.1) tracks every one of these positions in every pipe; what changes is
which asset backs each liability and when the payee credit happens. On a direct pipe the asset is
the payee's own provider balance, mirrored from the Balance API and checked daily; on a balance pipe
the reconciliation job compares the ledger to the holder's reported balances daily.

### 1.1 The flags, and what each one turns on

| Flag (`EVER_PAY_…`) | Default | What it enables | Why it is a flag |
|---|---|---|---|
| `HOLDING=party` · `platform` · `own` | `party` | The holding level above (`OWN_ACCOUNTS` below is the same switch as `HOLDING=own`; one switch, two spellings) | Level 1 is what the licensed peers do; Level 2 is being a licensed institution |
| `BALANCE_PIPES` | off | Any balance pipe at Level 0 (`stripe_cash_balance`, `stripe_card_reserve`, `moov_wallet`, `arrears_destination_charge`): prefunded runway, settlement windows, Ever-created connected accounts | Payer money transits Ever's platform balance once per window and the payer's prefund sits on Ever's provider account — C1 |
| `EVER_TRIGGERED_PAYOUTS` | off | `payout_control: ever_triggered` on a balance pipe: manual payouts that Ever's plugin triggers, holds, cooling, reserves, cliffs | Ever directs release of money in the payee's own account — C31 |
| `PREPAY_TO_EVER` | off | Payers top up Ever's balance, spendable across their payees ("my Ever balance"); **also** a stablecoin pay-in to Ever as an agent "deposit" (doc 06 §6) and **"Ever Credits"** bought by card (doc 13 §5) — both are prepaid value held by Ever | Stored value / float; requires `HOLDING=platform` or `own` |
| `PAYEE_RESERVES` | off | Rolling reserves on payees (card-connect tiers: none at T0; 30%/60 d only on demotion after a dispute) | Ever holds back the payee's own money — C32; prompt-payment laws (C40) |
| `CLIFFS_PENDING` | off | Schedules with `nothing_until` that book into `pending` until the cliff; multi-week holds. Default off for individual freelancers; allowed for B2B and agent pipes | Money earned but withheld — C40 |
| `EVALUATOR_RELEASE` | off | Evaluator-gated release (doc 13 §3): accrue to `pending`, release on `attestation.accepted` | Ever holds the payee's money pending a third party's verdict — C32 |
| `ESCROW` | off | The x402 `auth-capture` escrow binding (doc 08 §9): a two-phase hold with recourse for one-off agent jobs | Escrow is holding money for two parties — C33 |
| `WITHHOLD_FILER` | off | `on_missing_tin: withhold` with Ever as the filer holding the withheld 24% until the Form 945 deposit (§8) | Custody of withheld tax — C42 |
| `W2_PAYROLL` | off | Flows that pay employee wages (per-period statements, partner payroll feed) | Payroll-processor, tax-agent, wage-statement and Reg E regimes (§4) |
| `OWN_ACCOUNTS` | off | Ever's own bank accounts, Global Payouts, interest on float (= `HOLDING=own`) | Stripe: "for businesses that already hold the licences"; MSB/MTL/EMI (§9) |
| `DIGITAL_DOLLAR_CUSTODY` | off | Ever receiving, converting or transmitting digital dollars itself | MSB / CASP (§6); the default hands the order to a licensed provider |
| *(no `ADVANCE` flag)* | — | Paying a payee before the payer funded is **not a feature**; a licensed operator can only do it by becoming a payer through a plugin | The never-advance invariant is the product's legal posture (§3) |

A flag that is on prints at boot who the holder is and that the operator should hold a legal
review's view for its jurisdictions. Every pipe lists the flags it needs in `flags_required`
and is refused while they are off. **Entitlements** (doc 08 §12) may only *narrow* behaviour; no
plan, billing row or entitlement can turn a flag on or enable a holding level — those are deployment
configuration printed at boot. Ever's hosted service runs with every flag off and the
`stripe_direct` pipe as the only pipe in use.

---

## 2. United States: why this funds flow, specifically

- **Money transmission.** FinCEN's rule (31 CFR 1010.100(ff)(5)) reaches anyone who accepts funds
  from A and transmits them to B. The payment-processor exemption needs an agreement with the
  seller/creditor and transmission only to them; FinCEN has held that "storing funds in an account
  the customer maintains at the Company" and transmitting on instruction is transmission
  (FIN-2013-R002). The agent-of-the-payee exemption exists in ~39 states and covers an agent of the
  *payee*; payroll processors are agents of the *payor* and only a handful of states (Iowa, Maryland
  from 2026-10-01, Nebraska partially) exempt them. Companies that touch payroll or contractor money
  hold licences; marketplaces that do not want licences route through licensed third parties.
- **Why `stripe_direct` first.** On the MVP pipe Ever never accepts funds from
  A: the charge is the payee's own charge on the payee's own Stripe account, under the payee's own
  Stripe agreement, and the only money Ever receives is its application fee — payment for Ever's own
  software service, the ordinary merchant position (the (ii)(F) carve-out applies to Ever's own fee
  because Ever provides that service). Ever acts under its agreement with the **payee** (the seller),
  which is the side the processor exemption wants; it stores no customer funds; it directs no
  release. The Standard accounts are configured `losses: stripe`, `fees: account`, **no platform
  controls**, so Stripe, not Ever, is the party that collects a payee's negative balance. What would
  change the answer: Ever ever holding payer money (routing refunds or adjustments through Ever's
  balance), Ever taking loss liability on the payee's account, or a state reading "control" of funds
  into instruction rights — no primary source read for this assessment does so for a merchant's billing
  agent. This is the shape of every billing tool on Stripe that invoices on a merchant's behalf.
- **Why the balance pipes carry a note, not a claim.** `stripe_cash_balance` puts the payer's
  prefund in a customer cash balance on Ever's platform account, draws it into Ever's platform
  balance once per window and transfers it out (separate charges and transfers); unreconciled funds
  auto-return after 75 days and are swept to Ever's balance at 90 (C41). Stripe
  documents the cash balance as "not a digital wallet or e-money", applicable only to that
  customer's payments or returned — but the account it sits on is Ever's, and the minutes of transit
  are possession in the EU sense (§5). Whether that stays inside the processor exemption and the
  state agent-of-payee exemptions is **C1**, assessed with the exact objects (a
  Customer on the platform, a `customer_balance` PaymentIntent, a transfer with `source_transaction`,
  the 90-day sweep, retained application fees, the payer-agent framing) and confirmed by a legal
  review before the `BALANCE_PIPES` flag is turned on. The assessment of C1 and C3 sets the gating: `stripe_cash_balance` and `arrears_destination_charge` need **Stripe's
  written approval and the agent-of-payee contract set** (the payee appointment, the payer discharge
  clause, the public holding-out), are **disabled for payers or payees in the ~13 non-exemption US
  jurisdictions** (a state table in configuration), and are **off in the EU/UK**; `moov_wallet` (the
  payer's own balance at Moov's partner institutions, no Ever transit) is gated on Moov's licensing
  letter; `stripe_connected_payer_debit` is not built for the MVP (Stripe approval of the use
  is doubtful — C1).
- **Why the card reserve is not float.** An authorization moves no money; capture takes only what
  was earned; the hold horizon is the network's. It is the hotel model, with blocks of hours.
- **Level 1** (`HOLDING=platform`) is exactly the activity that licensed companies resolve by
  taking licences, and turning it on is resolved the same deliberate way: (a)
  structure contractor flows so Ever is the **agent of the payee** where the state recognises it
  (payment to Ever discharges the payer; written agreement; Ever presented as accepting payment for
  the payee); (b) rely on Stripe's licence for the funds themselves; (c) obtain the state-by-state
  view on whether holding for the payee's chosen cadence stays inside those exemptions, and where it
  does not, plan the MTL programme (§9, P3).
- **Stripe Connect.** On **Standard** accounts the connected account is Stripe's direct customer,
  holds its own agreement, its own dashboard and its own negative-balance liability; the platform
  runs direct charges with an application fee. On **Express** accounts (balance pipes) the Connected
  Account Agreement still binds the payee to Stripe directly, but the platform collects KYC data for
  Stripe's verification (and may not rely on it for its own legal KYC), must monitor fraud, **is
  normally liable for negative balances** (stated once, in §1), and must file 1099s where it controls
  pricing (Stripe's 1099 product, $2.99 per form). **"Payment facilitation and aggregation" is a
  restricted business** — the balance pipes need Stripe's **written pre-approval** before their flag
  is turned on, with the funds flow, the reserve mechanics, the tolerated holding period and the
  stablecoin payout plan stated in writing; `stripe_direct` is expected not to need it (C1). Stripe keeps the float interest; Ever
  earns nothing on balances.
- **Card-to-card is a licensed program, not an API.** A pull-from-A-to-pay-B flow is
  network-approved *money transfer*: Visa reviews the originator's licences, KYC and sanctions
  programme; sponsor terms forbid pushing "to pay payees on behalf of third parties"; and an Account
  Funding Transaction is "not intended for paying goods and services". Ever's card pull is therefore a
  **purchase** (acceptance) and its push a **disbursement** from the payee's own account — Level 0 on
  Stripe Connect and Moov. The literal pull/push pair of a card-transfer processor rests in the
  platform's settlement account between the two legs — Level 1, behind the flag. The recipient always identifies
  themselves (name, address, DOB at minimum; OFAC on every push; W-9 at $2,000/year): the card
  replaces bank details, never identity.

---

## 3. Not earned-wage access, not credit — and the invariant that keeps it so

The CFPB's advisory opinion of 2025-12-23 defines **Covered EWA** (not credit under Regulation Z) as
a *provider* advance of already-earned wages recouped by payroll deduction, non-recourse, without a
credit check; it withdrew the July 2024 proposal that would have treated EWA as credit. Twelve or
so states regulate EWA *providers* (registration regimes in NV, MO, WI, SC, KS, UT, AR, LA, IN;
loan treatment with fee caps in CA, CT, MD). Every one of those regimes presupposes an advance and
a recoupment. Ever Pay has neither: **the employer pays its own earned wages with its own money as
they are earned.** That is wage *payment*, governed by wage-payment law, which sets pay-frequency
*minimums* only (paying more often is lawful everywhere; North Carolina lists "daily" explicitly).

What would instantly make Ever Pay a provider or a lender: letting a payee draw before the payer has
paid. The `owe` mode (doc 07 §1.3) does not do this — owed money is a memo, never `available`, and
Ever never fronts it. A tier release at Ever's risk (balance pipes, `released_at_risk`) is not an
advance either: the payer *has* paid; what is at risk is a later reversal, and Ever, not the payee,
bears it. The invariant is enforced in the ledger (doc 05 §4 property 1), stated in the
platform–payer and platform–payee contracts, and asserted by a standing test. The "provider"
definitions are checked state by state, Missouri and California in particular (C2).

---

## 4. Contractors versus employees

| | 1099 contractors (MVP) | W-2 employees (later, via a payroll partner) |
|---|---|---|
| Withholding | none by the payer | per payroll period; Treasury's current-law view is that on-demand access means a **daily or miscellaneous payroll period with daily deposits**; its weekly-deeming fix is an unenacted proposal |
| Reporting | On `stripe_direct` the payee is Stripe's merchant and Stripe's normal 1099-K treatment applies to them; on balance pipes 1099-NEC ≥ $2,000 from tax year 2026 with Ever as filer (§8); 1099-K $20,000 / 200 transactions; W-9 / W-8 at onboarding | W-2; deposits keyed to pay dates (Pub 15); $100k next-business-day rule |
| Payment method | contract law | FLSA "cash or negotiable instrument payable at par"; state direct-deposit / payroll-card consent rules; a balance is not a payment method unless it is the employee's own account with unconditional free access |
| Statements | receipts; an hours-by-rate statement per window | itemised wage statements per pay period (California LC 226 lists the items; some states require one with every payment) |
| Garnishment | — | Title III caps per pay period; wage assignments governed by state law |
| Consumer protection | commercial account | an Ever-provided employee balance would be a Reg E "payroll card account" |
| Provider role | Ever Pay is the payee's billing software (direct pipes) or, on balance pipes, acts under an agreement with the payee as the processor exemption requires | Ever Pay orchestrates; a partner holding MTLs and acting as IRS **Reporting Agent (Form 8655)** disburses net pay on Ever Pay's accrual schedule; Ever never becomes a §3504 agent (joint liability) |

Design consequence: Ever Pay pays **gross** to contractors and exports what payroll software needs
(doc 05 §8); a `pay_period` is a statement window, not an engine concept; the W-2 product is a
partner integration, not an Ever licence.

**The W-2 shape.** Embedded payroll providers file under the *employer's* EIN as
Reporting Agents (Form 8655): the employer stays liable, the partner files, Ever is outside the tax
chain and never appears on Forms 8655, 2678 or 8973. Providers differ on cadence — some stop at
weekly schedules and frame off-cycles as corrections; some have no frequency floor and document
off-cycle payroll for paying an employee before the regular payday, withheld as a slice of the
regular period; some offer a native daily period; daily W-2 payroll also runs at scale on pay cards. The binding
constraint is tax, not APIs: Pub 15 (2026) says the deposit schedule does not depend on pay frequency
but every payday is a deposit event, and Treasury's current-law view (Green Book FY2023–25, never
enacted; **no Green Book for FY2026 or FY2027**) is that an employee with unfettered access to earned
wages is in constructive receipt, so the employer must withhold and deposit daily. Hence:

- **Shape A — Ever is the accrual and hours source feeding the partner's pay runs** (the
  default, later): the stream *shows* accrual, the employee *takes* the weekly net; Ever emits
  `pay_period.closed` with hours by rate, date and work location and gross by earning type; the
  connector approves the partner's payroll only when **the partner reports the employer funded**
  (the partner's funding status, credit limit or funding-strike state — the partner debits the employer's
  own bank account about two business days before the check date; an Ever prefund pays nothing in the
  W-2 flow and is not the gate); Ever ingests paystub ids and payment status. A **weekly** schedule
  is the W-2 default; a daily cadence is a later pilot with a partner that supports it, where the
  pay card, not ACH, is the realistic rail.
- **Shape B — Ever disburses the net** is agent-of-the-payor transmission plus Reg E if any balance is
  Ever-held: deferred to a licensed Level 1, if ever.
- **Shape C — employer-funded early access over regular payroll** collapses into daily payroll under
  constructive receipt; intra-period access exists only through a **third-party-funded** EWA
  provider using Ever's accrual as the earnings oracle —
  never Ever's or the employer's money (doc 11 §3).
- **UK first outside the US**: RTI is per payment by design, UK payroll software offers a native
  daily period with an FPS API, and SI 2024/305 lets employer-funded salary advances be reported on the regular FPS
  — statutory recognition of the model. Australia second (STP per pay event); Canada feasible on
  cadence without a documented embedded payroll API.

Items C11–C17 (§11) carry the constructive-receipt, stub-per-payment, garnishment-cap and
data-minimisation questions; spec 012 outlines the integration.

---

## 5. EU and UK

- **The Level 0 legal basis in Europe is the technical-service-provider exclusion**: PSD2 Art. 3(j)
  and PSRs 2017 Sch. 1 Pt 2 para 2(j) exclude services that support payment services "without the
  provider entering at any time into possession of the funds to be transferred" (data processing,
  authentication, IT, networks) and expressly *not* payment initiation or account information. The
  direct pipes sit squarely inside it: the provider holds every balance under its licence, Ever
  issues charge instructions through the provider's API with the parties' consent, and Ever has no
  settlement account. A balance pipe's minutes of transit through Ever's platform balance are
  possession "at any time" on a plain reading — that is why `BALANCE_PIPES` in Europe waits for C7.
  Two edges: Ever must never *initiate* a payment from a payer's bank account itself (that is PIS —
  bought from a licensed PISP), and Ever's own fee collection is ordinary merchant activity.
- **No commercial-agent exclusion**: since 2018-01-13 para 2(b) covers a firm acting for the payer
  *or* the payee, not both (EBA Q&A 2020_5355; FCA PERG 15), so a marketplace that collects from
  buyers and pays sellers through its own account needs authorisation — that is Level 1 in Europe,
  and its lighter route is to become a **registered agent of an authorised PI/EMI** (PSD2 Art. 19 /
  PSRs reg. 34; the principal carries liability) or an **e-money distributor** (PSD3 regulates
  distributors like agents). Not required for the direct pipes.
- **E-money vs payment account**: a payee balance at an EMI is safeguarded e-money or
  payment-account funds; at a bank a deposit; at Stripe a payment-account balance of the connected account. Stripe states its cash balance "is not a digital
  wallet or e-money" and exists only as a reconciliation layer for future payments — right for
  funding windows, not a wallet. A payee balance withdrawable only to the payee's own destination is
  funds pending execution, which Ever Pay's design keeps it.
- **Instant Payments Regulation (EU) 2024/886**: euro-area banks receive SCT Inst since 2025-01-09
  and send it, at price parity with regular SCT and with **Verification of Payee**, since
  2025-10-09; PIs and EMIs (Stripe Payments Europe among them) are not
  obliged until **2027-04-09**, so a provider's "SEPA payout" may still be next-day SCT unless its
  docs say SCT Inst; sanctions screening moves to at-least-daily customer screening (Art. 5d).
  Non-bank PSPs may now access T2/TIPS directly. For Ever: funding is reconciled on arrival, never on
  instruction; VoP/CoP results are a destination state (doc 06 §1.1a); a corporate that authorises
  after a mismatch, or opts out for bulk files, carries the loss — Ever never opts out. VoP already
  covers every euro credit transfer, instant or not; the extension still to come under the PSR is to
  **non-euro** transfers.
- **Reversal windows**: SCT Inst and FPS are final on arrival (SEPA recall 10 banking days for
  DUPL/TECH, 13 months FRAD; RFRO 13 months, answered within 15 banking days; UK FPS has no scheme
  recall); SDD **Core** has an 8-week no-questions refund (13 months unauthorised); SDD **B2B** none
  for authorised debits; Bacs carries the open-ended **Direct Debit Guarantee**; cards 120 days.
  Hence the European pay-in order: push first, SDD B2B second, cVRP behind a flag, cards last
  (doc 07 §1.5).
- **UK**: FCA PS25/12 — the CASS 15 supplementary safeguarding regime is in force from 2026-05-07
  (monthly return, annual audit above ≈ £100k, reconciliations, resolution pack): a cost in every UK
  EMI's pricing and a reason to prefer already-audited providers (Stripe UK among them).
  APP-fraud reimbursement on FPS up to £85,000 since 2024-10-07 sits on the PSPs, who pass it on as
  tighter payee onboarding. **Commercial VRP** (UKPI Wave 1, 2026-06-02) covers payments to
  FCA-authorised e-money accounts among others; whether a payer topping up its *own* e-money balance
  at an EMI qualifies, and when Wave 2 (general e-commerce) opens, are unverified — the `vrp_mandate`
  funding kind stays flagged until a UKPI-certified PISP confirms the use case.
- **PSD3 / PSR**: provisional agreement 2025-11-27; final compromise texts 2026-04-23 (ST 8221/26,
  ST 8222/26); Official Journal publication expected Q4 2026; the PSR applies 18 months after entry
  into force (≈ mid-2028), payee-name verification on non-euro transfers at 24 months; EMIs become
  "PIs authorised to issue e-money"; delegated SCA is outsourcing with the PSP liable; nothing in the
  agreed text creates a registration duty for pure technical service providers.
- **MiCA**: let the licensed EMI/CASP own the digital-dollar order and wallet relationship; Ever
  passes fiat on the payee's instruction and never receives, transmits or executes a crypto order
  (otherwise it is "reception and transmission of orders" / "transfer services").

---

## 6. Digital dollars (stablecoins), United States

The GENIUS Act (P.L. 119-27, 2025-07-18; effective 2027-01-18; OCC final rule 2026-10-21) regulates
*issuers*; Ever never issues. From 2028-07-18 digital-asset service providers may offer only
permitted issuers' coins; the provider Ever routes to must be one (Stripe's Bridge holds 48 state
MTLs and a conditional OCC trust charter). Stripe Treasury stablecoin balances
(USDC/OUSD, custodied by Bridge) are in US public preview; **Treasury for platforms is US private
preview** — the payout-to-digital-dollars rail is therefore later, when that access opens. A stablecoin pay-in to Ever as an agent "deposit" is a PaymentIntent to Ever — prepaid
value held by Ever — and is therefore `PREPAY_TO_EVER` (§1.1), not a Level 0 funding. Ever passes no
yield to payees. W-2 wages are paid in USD (FLSA); contractors may choose a digital-dollar
destination owned by the licensed provider.

---

## 7. KYC, KYB, sanctions, privacy, PCI

- **Who the payers are.** Business payers (KYB) come to Ever Pay directly. **Consumers reach Ever
  Pay only through a platform's own checkout** (Ever Now buyers, a marketplace's clients) and are
  that platform's customers under its consumer terms; Ever Pay does not sign up consumer payers
  directly. The assessment of C34 (confidence *high*: the law is clear) fixes
  what a consumer payer brings, and the design carries it as a **`consumer_payer` capability**
  (spec 009) that is granted to a platform's checkout only when its disclosures are in place:
  Regulation E preauthorized-transfer rules for consumer bank debits (1005.10(b) written
  authorization with a copy to the consumer; 1005.10(d) written notice of amount and date at least
  10 days before a transfer whose amount varies, or an agreed range; 1005.10(c) stop-payment three
  business days before; 1005.11 error resolution), Regulation Z claims and defences on cards, ROSCA
  (15 U.S.C. 8403) for a consumer's recurring online charges (clear and conspicuous material terms
  before billing details, express informed consent, a simple way to stop), and the CFPB Prepaid Rule
  if a consumer ever holds a prefunded balance (balance pipes). The ACH mandate on `stripe_direct`
  is a business payer's. UDAAP exposure from the headline claim is C35.
- **Payers (KYB)** and **payees (KYC)** onboard through the rail's hosted flows; on `stripe_direct`
  the payee is Stripe's direct customer and Stripe's own onboarding applies. Ever Pay stores
  verification *status*, never documents. Ever Pay still runs its **own** written programme: an
  acceptable-use policy mirroring Stripe's restricted list; OFAC/sanctions screening of payers,
  payees, beneficial owners and payout destinations with re-screening on list updates (strict
  liability regardless of MSB status); velocity and fraud monitoring; escalation to the rail;
  records kept ≥ 5 years (7 for tax). A party with a sanctions hit puts its flows into the
  **`frozen`** state (doc 08 §2): no charge, refund or payout is instructed, accrual continues only
  as a memo, nothing moves, and the case log records the freeze; blocked property must be reported
  within 10 business days and anything Ever itself holds (balance pipes) sits in a segregated
  interest-bearing account (C37, confidence *high*); Stripe pauses the connected
  account's payouts and emails the platform.
- **Travel rule** data fields are captured so the holder can meet 31 CFR 1010.410; EU crypto travel
  rule is the licensed provider's.
- **Privacy**: GDPR processor for payers' payroll data with a DPA and SCCs; CCPA applies to
  contractor and employee data; a DPIA for payroll-scale processing; retention defaults.
- **PCI DSS v4.0.1**: SAQ A survives only through the January 2025 eligibility criterion
  ("the site is not susceptible to attacks from scripts that could affect the merchant's e-commerce
  system"); the Council removed 6.4.3, 11.6.1 and 12.3.1 from SAQ A and FAQ 1588 accepts either the
  merchant's own script controls or a PCI-compliant provider's written confirmation. Ever does **both**:
  CSP with nonces, SRI and a script inventory on every page that embeds Stripe Elements, Connect
  components or Moov Drops, a weekly header-and-content integrity job per hosted page, and Stripe's
  AOC and responsibility matrix on file. Stored card data is limited to `pm_` ids, brand, last4,
  expiry, `funding`, `country` and `regulated_status`; never a PAN or CVC. Quarterly ASV scans at every
  level; a QSA/ISA-signed SAQ above 1M transactions a year. The embeddable component is the hard case
  — Ever cannot control the host page's CSP — so the integrator docs state what *their* eligibility
  now requires (C26). A self-hosted card vault is never run in-house.
- **Fraud posture**: on `stripe_direct` the payee is merchant of record, Stripe's Radar
  runs on the payee's account, Ever supplies the evidence pack for disputes (segments, heartbeats,
  intervals, receipts) and carries no negative-balance liability; Ever's own controls in the MVP are
  velocity caps, Turnstile on card-save and a 3DS challenge on the first authorization of every new
  card. On balance pipes the dominant loss is **payout redirection after account takeover**
  (support-desk impersonation cases; BEC $2.77B in 2024), not card fraud; the controls are in
  doc 12 §3 and §8 and the tiered cooling periods in doc 07 §3.3. Card-funded value stays `pending`
  until finality or is released early **at Ever's risk** under the pipe's release policy, because
  Stripe makes a loss-liable platform pay for disputed instant payouts and cannot claw back from a
  debit card. Network monitoring binds at small volumes (Visa VAMP non-compliant at 5 events and 0.5%;
  Mastercard ECM at 100 and 1.5%; Stripe calls 0.75% excessive) — internal alarms at 0.5% and 0.75%.
  At Level 0 the licensed holder owns BSA/SAR reporting; Ever escalates with evidence and keeps its
  own case log (C28).

---

## 8. Tax and accounting

- **On `stripe_direct` the payee is Stripe's merchant** (C18–C19, confidence
  *medium-high*): Stripe files 1099-K for the payee's **card-settled** volume because the account pays
  Stripe's fees (`fees.payer = account`); whether that also covers ACH debits on the account is not
  confirmed **[unverified]**, so the **payer files 1099-NEC** for amounts not settled by
  card or a third-party network, and Ever gives every payer a per-payee annual statement split by
  instrument. Ever is neither a payment settlement entity nor a §1.6041-1(e) payor (it makes no
  payment). Backup withholding cannot be performed on this pipe — a payee's own merchant account
  cannot withhold from itself — so `on_missing_tin: pause` is the only mode on `stripe_direct`, and
  the payer, as the §3406 payor for non-card payments, carries any B-notice duty. Everything below
  applies to the **balance pipes** (later), where Ever times and splits the payment.
- **US information reporting, tax year 2026.** The One Big Beautiful Bill Act set 1099-NEC/MISC at
  **$2,000** (indexed from 2027) and 1099-K at **>$20,000 and >200 transactions**; stale "$600" copy is
  still live on vendor pages, so **thresholds live in a dated table per `(form, jurisdiction,
  tax_year)`, never in code** (31 states + DC in the Combined Federal/State programme, several with
  lower thresholds — $600 NEC in AR, CA, HI, ID, DE, DC, MA, MT, OR, PA; $1,000 NJ; $1,200 MO — and
  some demanding direct portal filing). E-file is mandatory at 10 returns aggregated across types.
- **Who files.** Stripe files 1099-K only where it controls the connected account's pricing; where the
  platform pays Stripe's fees "the platform is responsible for filing any relevant 1099 forms" — the
  balance pipes are in that bucket. Whether Ever is a **TPSO** filing 1099-K (which
  requires "the contractual obligation to make payments to participating payees" — exactly what Level
  0 does not do) or the **§1.6041-1(e) middleman payor** filing 1099-NEC ("management or oversight"
  plus a "significant economic interest", the person "closest in the chain to the payee") is C18.
  Default: **1099-NEC with Ever as filer on the payer's behalf at Level 0**, 1099-K plausible at Level
  1, the integrator files in direct mode, the operator self-hosted. The `tax-forms` plugin therefore
  supports both forms and both roles (filer; data export for another filer) and files through Stripe
  1099 ($2.99 e-file, $1.49 state, e-delivery free with Pub 1179 §4.6 consent) with adapters for
  third-party filing services for non-Stripe self-hosters.
- **Backup withholding is the one tax flow that touches "never hold".** 24% from the moment a payee
  refuses a TIN or a CP2100 "B" notice goes unanswered (first notice within 15 business days, withhold
  no later than 30 business days), remitted on Form 945. At Level 0 Ever has no balance to withhold
  into, so the `tax-withholding` policy has two lawful shapes: **`pause` (default)** — no settlement to
  that payee until a verified TIN, the accrual continues and the money stays in the payer's balance
  (Stripe itself disables payouts at **$600 of charges** when a 1099 capability is on and tax info is
  missing — Stripe's product rule as read for this assessment; re-verify against the TY2026 thresholds);
  **`withhold`** (flag `WITHHOLD_FILER`) — the settlement split sends 24% to a withholding account owned
  by the filer (`withholding:{jurisdiction}:{filer}`, doc 05 §3) and the deposit follows the Form 945
  calendar. TIN status comes from Stripe's `tax_reporting_us_1099_*` capability or a vendor check; a
  new filer cannot enrol in IRS TIN Matching before its first season.
- **Non-US payees.** Compensation is sourced where the work is performed: a contractor who never works
  in the US generates no 1042-S and no NRA withholding, but Ever still collects a **W-8BEN / W-8BEN-E**
  (valid to 31 December of the third following year) to document foreign status; `tax_residence_country`
  and `work_location_country` per flow.
- **DAC7 / UK MRDPP.** Software that "without any further intervention" exclusively processes payments is
  not a Platform; a payer who brings their own contractor and pays through Ever Pay uses a payment tool.
  An Ever-hosted directory, Ever Ops' marketplace or any matching feature makes a Platform Operator, who
  then owes per-seller, per-quarter consideration, fees, activity counts and the financial-account
  identifier by 31 January. `reporting-dac7` ships flagged: **data-provider mode** for integrators
  always, operator mode only if the assessment of C21 finds Ever is one. DAC8/CARF falls on the
  custodial CASP (Bridge), not Ever.
- **VAT/GST on Ever's fee.** A **standard-rated technical service**, not an exempt payment transaction
  (CJEU *Bookit*, *NEC*, *DPAS*; HMRC VATFIN2450): B2B reverse charge in the EU/UK; B2C via OSS; US state
  sales tax depends on characterisation (Texas taxes data processing but not "settling of electronic
  payment transactions"), so the platform fee and the pass-through rail cost are **separate line items**
  and the `fees-billing` provider (Polar or Stripe Tax; doc 13 §7) classifies them.
- **The payee artefact is a self-billing invoice per payout** on balance pipes (VAT Directive Art. 224;
  HMRC Notice 700/62): "SELF-BILLING" legend, sequential per payee, immutable
  once numbered, time × rate lines in the party's time zone, VAT mentions, FX fields, Ever's fee as a
  line where payee-borne; a structured **EN 16931** twin (UBL/CII; Peppol in BE, KSeF in PL, French
  platforms) where both parties sit in a mandate country (Belgium live 2026-01-01; Germany issue
  2027/28; France 2026-09-01; ViDA cross-border 2030-07-01). On `stripe_direct` Ever's statement is
  the hours-by-rate record; the payee's own invoices are theirs.
- **Accounting exports**: QuickBooks Online and Xero first (OAuth; idempotent by `statement_id`; one
  summarised journal per statement period per counterparty, never per second), generic CSV; a unified
  accounting API only when an ERP customer appears. Journal shapes are
  the ledger's own events; Ever's books carry a customer-funds liability only at Level 1/2 — and, on a
  Level 0 balance pipe, the window's transit as a clearing position, never revenue.
- **Retention**: information returns 3 years, 4 with backup withholding; BSA 5; UK VAT 6; many EU
  states 10 — **floor 7 years, configurable to 10, with legal hold**; store `fx_rate`, `fx_source`,
  `fx_at` on every settlement (IRS: amounts in USD at the prevailing rate).
- Customer funds are a **liability** with a matching restricted asset in every mode; never revenue.
- Disclosures to payees: balances are held by the licensed provider (or, on a direct pipe, are the
  payee's own at their provider), not Ever; not deposits or FDIC-insured unless in an eligible
  structure; payout timing and fees; dispute and complaint handling.

---

## 9. The ladder to "direct" money flow (shared with Ever Now)

| Rung | What Ever runs | Legal position | Trigger |
|---|---|---|---|
| **P1 — launch (MVP)** | The `stripe_direct` pipe: payees on their own Stripe Standard accounts, direct charges with application fees, payouts the payee's own; contractors; **every flag off**; `polar_usage` later | Stripe holds and is licensed; the payee is Stripe's merchant; Ever is software (a technical service provider) | "No restricted-business approval needed" checked against Stripe's terms (C1, C4); a legal review reads C1 |
| **P1.5 — balance pipes at Level 0** (`BALANCE_PIPES`; optionally `EVER_TRIGGERED_PAYOUTS`) | `stripe_cash_balance` prefund + runway, `stripe_card_reserve`, `arrears_destination_charge`, `moov_wallet`; Ever-created connected accounts; settlement windows; trust tiers with `released_at_risk` | Stripe for the funds; Ever's window transit and (if on) directing of release are C1's questions, state by state | A deliberate decision after C1 and Stripe's written pre-approval of the balance shapes |
| **P2 — Level 1 on** (`HOLDING=platform`, optionally `PREPAY_TO_EVER`) and rail plurality | Ever's platform balance at Stripe holds the buffer; payers may prepay Ever; licensed European and UK providers as **second Level 0 holders** (the payee's own account at that provider, never a buffer of Ever's); payer-owned FBO financial accounts (Stripe Treasury for platforms when GA in the US, or a sponsor bank); wallet and cross-border payout rails (platform-funded — Level 1) | Stripe for the funds; Ever directs and holds — agent-of-payee structuring; the state-by-state view; MTLs where required; partners licensed and holding for the Level 0 rows | A deliberate decision after C1; the product reasons would be float revenue, pooled treasury, paying payees from Ever's balance when a payer fails; corridor demand |
| **P3 — own licences and accounts** | FinCEN MSB + state MTLs (49 + DC; bonds, net worth, permissible investments, NMLS call reports; 12–24 months; $1–3M+ programme); one EU EMI (later PSD3 PI) passported; UK EMI under PS25/12; the buffer moves from Ever's balance at Stripe into Ever's own safeguarded accounts | Ever is a regulated financial institution | C1's answer requiring it for Level 1 in given states; or volume where the holder's fees exceed the programme cost; or a product that needs custody beyond a Connect balance (interest, pooled treasury) |
| **P4 — native streaming** | payer-owned digital-dollar balances streaming under the payer's signature; MPP sessions | rail-dependent; Ever stays outside CASP/DASP by letting the provider own the order | agent demand, sub-minute settlement economics |

P3 is a regulatory statement, not an engineering one: it is reached with legal advice, capital
and a compliance function. Nothing above P1 is needed for the `stripe_direct` pipe; the only claim
P1.5–P4 make on today's code is the shape of the rail contract,
the pipe object and the absence of holder assumptions in the ledger.

---

## 10. Self-hosters are the platform of record

They sign their provider's agreements, obtain any approval their provider requires, carry whatever
negative-balance liability their account type carries, do the KYC hand-off and monitoring, decide
their own money-transmission posture, are TPSO/1099 filers where their pipes make them one, are
OFAC-liable, and are controllers of payee data. Ever Pay ships to self-hosters with **the
`stripe_direct` pipe and every flag off**: payees on their own provider accounts, direct charges,
no operator-held balances — the configuration that needs no licence of the operator's own in most
places, stated as a design assessment, not as a warranty. Turning on `BALANCE_PIPES`, `EVER_TRIGGERED_PAYOUTS`, `HOLDING=platform`,
`PREPAY_TO_EVER`, `PAYEE_RESERVES`, `CLIFFS_PENDING`, `EVALUATOR_RELEASE`, `ESCROW`,
`WITHHOLD_FILER`, `W2_PAYROLL`, `OWN_ACCOUNTS` or `DIGITAL_DOLLAR_CUSTODY` prints a boot-time notice
that the operator is now holding, directing or transmitting other people's money (or paying wages)
and should hold a legal review's view for its jurisdictions. Plus a `COMPLIANCE.md`; in-product
jurisdiction warnings; a first-run compliance checklist; a DPA template.
Apache-2.0 disclaims warranties, and Ever never markets self-hosting as a way to skip licences.

**The software refuses by default**, and each refusal prints the override flag and
the obligation it creates: dev doors (fake rail, dev keys, dev mail) on a non-loopback bind; live
keys without TLS; a raw-card plugin (no PAN path exists; SAQ A is the only shipped posture); an Instant
Payout to a destination inside its cooling period; `prepaid` cards as a funding source; a pipe whose
`flags_required` are off; `HOLDING != party` without sanctions screening configured; a webhook
endpoint without signature verification; the admin UI on the public origin. To keep SAQ A a
self-hoster uses only the shipped hosted-field integrations and page template (or re-attests under
FAQ 1588 Option 1), keeps the rail's AOC on file and runs quarterly ASV scans; to screen sanctions it
runs Moov Watchman behind the network edge (its API is unauthenticated by design) with its own
screening log, or relies on the rail where the rail screens connected accounts (Stripe does).

---

## 11. The compliance questions

Each item below was assessed against primary sources read on 2026-10-31, with an answer, a
confidence level (*high / medium / low*), what would change the answer and the design consequence
taken; the conclusions are folded into this document and the pipe notes. An item marked *MVP*
applies to the `stripe_direct` pipe; the rest gate the pipe or flag they name.

**The five items a legal review checks first:**
1. **Shape (g), `stripe_direct`, as a whole** — against one hard state's statute (New York and
   California are the tests) and Stripe's platform review: that a billing agent instructing
   merchant-initiated charges on the payee's own Stripe account, holding nothing and taking an
   application fee, is outside "receiving money for transmission", and that the platform profile
   raises no "payment facilitation" or risk objection. Everything that can launch rests on this.
2. **The disclosures and the promise on (g)** — the card MIT terms (how the amount is determined,
   the cancellation path), the ACH mandate with the "extends to connected accounts" clause and the
   variable-amount disclosure, the Reg E and ROSCA gating for any consumer payer, and the wording
   *"every second is billed to the payer and lands in your own Stripe account"* so that payee-borne
   reversals are plain. This is the UDAAP surface.
3. **Polar's AUP for the payees Ever puts on (h)** — Polar's written position on time-metered
   software/API services and any human-service edge case before the `polar_usage` pipe is marketed.
4. **For the platform-charge pipes (a), (b), (e)** — the agent-of-payee contract set and the state
   table (the 13, or 12, non-exemption jurisdictions), whether FIN-2013-R002's "storing funds" fact
   is distinguished by Stripe's cash-balance characterisation, and whether these pipes can be offered
   in the EU/UK at all without authorisation or agent status.
5. **Ever-directed release (C31–C32) and the prompt-payment statutes (C40)** — whether delaying a
   payee's own balance under manual payouts is only a contract and consumer-protection matter in the
   US (Stripe caps US manual-payout holds at **2 years**) and only a "power of disposal" question in
   the EU/UK; and whether the tiers and reserves, as bounded today, survive New York, California and
   Illinois for individual freelancers.

Notes that cut across items: the **agent-of-payee clause** in the payee
terms is both the exemption footing for the balance pipes (C3) and the prompt-payment fix (C40:
NY, CA, IL and NYC require payment by the contract date or within 30 days of completion, and payment
to the payee's agent discharges the hiring party; a 7-day hold fits, 30/60-day reserves and cliffs do
not for individuals — hence `CLIFFS_PENDING` off for individuals); **cooling, reserves and
Ever-directed release exist only on `ever_triggered` pipes** (never on `stripe_direct`, where Stripe
has no platform controls), and US manual-payout holds are capped at 2 years (C31); a **dormancy /
escheat tracker** runs on `refunds:pending` and sweep balances on balance pipes (Delaware's five-year
dormancy and holder-domicile rule reach anything Ever actually holds; annual report by March 1 —
C36, C41); `owed` is a payer's debt, not property Ever holds.

| # | Question | Gates |
|---|---|---|
| C1 | **The pipe shapes, one by one.** *MVP:* confirm that `stripe_direct` (the payee as Stripe's merchant on a Standard account; direct charges; Ever's fee as an application fee; a saved payment method on Ever's platform customer; no money on Ever's account) is an ordinary Connect platform needing no restricted-business approval and keeps Ever outside the US transmission definition and inside PSD2's technical-service-provider exclusion. *Balance pipes:* the same questions for `stripe_cash_balance` with its exact objects — a Customer on the platform, a `customer_balance` PaymentIntent, the window's transit through Ever's platform balance, a transfer with `source_transaction`, the 90-day sweep (C41), retained application fees (C30) — and for `stripe_card_reserve`, `arrears_destination_charge` and `moov_wallet`. *Level 1:* Ever directing funds that rest in its Stripe platform balance for the payee's chosen cadence — which states' agent-of-payee exemptions cover the contractor flow, which do not, what Stripe's licence covers, and the MTL programme plan where needed | MVP; `BALANCE_PIPES`; `HOLDING=platform` |
| C2 | EWA "provider" definitions (MO, CA DFPI, NV, CT, MD…) against employer-funded streaming with the never-advance invariant; whether `owe` memo balances or `released_at_risk` change anything | MVP |
| C3 | Agent-of-payee reliance for the contractor flow per state; payroll/agent-of-payor exemptions (IA, MD, NE, MI pending) | `BALANCE_PIPES` |
| C4 | Stripe: whether `stripe_direct` needs any platform approval beyond the standard Connect agreement (expected not); payment-facilitation approval for the balance pipes; W-2 disbursement via Connect; tolerated holding period; 1099 filer allocation; Treasury-for-platforms timeline; instant-payout eligibility of cash-balance-funded transfers | MVP (first part); `BALANCE_PIPES` |
| C5 | Wage-payment survey for W-2 flows: statement timing, payment-method consent, garnishment handling, pay-period definition | `W2_PAYROLL` |
| C6 | Payroll tax: Reporting Agent posture with the partner; deposit scheduling; TPSO determination | `W2_PAYROLL` |
| C7 | EU/UK: confirm the direct pipes sit inside the technical-service-provider exclusion (PSD2 Art. 3(j) / PSRs Sch. 1 para 2(j)) and that none of Ever's actions is payment initiation; whether a balance pipe's window transit is "possession at any time"; PI vs EMI characterisation of the payee balance; whether a payer topping up its own e-money balance through a PISP is a UKPI Wave 1 cVRP use case; VoP opt-out liability and the name-check hold policy; partner due diligence for European providers; PSD3/PSR timing; UK PS25/12 / CASS 15 cost impact; the agent-of-an-EMI route if Level 1 is ever wanted in Europe | EU/UK launch (later) |
| C8 | Stablecoins: DASP/CASP status of the hand-off design; W-2 constraints; yield pass-through prohibition | digital dollars (later) |
| C9 | Privacy: controller/processor allocation; CCPA contractor notices; DPIA | MVP |
| C10 | Platform terms: who is merchant/employer of record in each pipe (on `stripe_direct` the payee is merchant of record); dispute and loss allocation; self-host disclaimers | MVP |
| C11 | **W-2:** does a stream that *displays* accrual but releases funds only on the weekly schedule create constructive receipt under Treasury's "unfettered control" test? (We believe not: the employee cannot draw) | `W2_PAYROLL` |
| C12 | W-2: which state wage-payment statutes treat a partner's off-cycle "early payment" of earned wages as compliant, and which require a wage statement with every payment (CA LC 226, NY LL 195(3))? | `W2_PAYROLL` |
| C13 | W-2: is Ever a "payroll service provider" or "third-party payer" under any state money-transmission or payroll-processor law when it issues the payroll instruction but never touches W-2 funds? | `W2_PAYROLL` |
| C14 | W-2: how is the CCPA / state garnishment cap applied to pay periods shorter than a workweek; confirm computing at the workweek close | `W2_PAYROLL` |
| C15 | W-2: does supplying accrual data to a third-party-funded EWA provider make Ever a "provider" or "service provider" under the CFPB 2025-12-23 advisory opinion or state EWA statutes? | `W2_PAYROLL` |
| C16 | UK: does Ever's role fit the employer's reporting obligation under SI 2024/305 for advances made "through a third party on the employer's behalf"? | UK W-2 pilot |
| C17 | W-2 data minimisation: Ever never needs SSNs or W-4s (the partner collects them); confirm the processor posture | `W2_PAYROLL` |
| C18 | **Tax:** TPSO determination for the balance pipes — does a platform that computes, times and splits payments but never guarantees them have "the contractual obligation to make payments to participating payees" (§1.6050W-1)? If not, is Ever the §1.6041-1(e) middleman payor, and should the payer agreement allocate 1099-NEC filing in writing? On `stripe_direct` confirm that Stripe's 1099-K treatment of the Standard account is the whole answer | MVP (last part); `BALANCE_PIPES` |
| C19 | Backup withholding at Level 0: is "pause settlement until a verified TIN" acceptable, and does it create constructive receipt for the payee? Who files Form 945 when the payer, not Ever, is the 1099 filer? | `BALANCE_PIPES` |
| C20 | Non-US payees: documentation standard for "services performed entirely outside the US" (W-8 self-certification vs work-location telemetry); 1042-S exposure for a US work trip | `BALANCE_PIPES` |
| C21 | DAC7/UK MRDPP: confirm the payments-only exclusion for hosted Ever Pay without a directory; the feature line (directory, matching, Ever Ops) that makes Ever an operator; Excluded Platform Operator filing if borderline | EU/UK launch |
| C22 | VAT: confirm Ever's fee is standard-rated (Bookit/NEC/DPAS); B2C OSS exposure for unregistered payees; whether Polar as merchant of record discharges Ever's EU/UK/US fee-billing obligations, and what Stripe Tax does in the `fees-stripe-billing` provider | MVP |
| C23 | Self-billing under e-invoicing mandates (DE/FR/BE/PL/ES): is a terms clause plus an objection window a valid Art. 224 acceptance procedure; which format and network applies to a self-billed statement | EU/UK launch |
| C24 | State 1099 nexus: which "if state withholding" and lower-threshold states bind a Delaware platform with payees everywhere; DE/PA registration ids before the first season | `BALANCE_PIPES` |
| C25 | Retention vs GDPR: reconcile 7–10-year tax retention with minimisation for EU payees' TINs and bank identifiers | EU/UK launch |
| C26 | **Security / QSA:** does Ever's embeddable component make the *host* site the SAQ A merchant for the script-attack criterion, and what written confirmation (FAQ 1588 Option 2 wording) must Ever give integrators? | MVP |
| C27 | Does connected-account volume count toward the platform's PCI level, and at what volume does Ever need an ISA/QSA signature? | MVP |
| C28 | When Ever takes negative-balance liability (balance pipes on Express accounts), what SAR/escalation duties attach to the platform versus Stripe; is a written escalation SLA available? | `BALANCE_PIPES` |
| C29 | Is a 72-hour cooling period on new payout destinations defensible against state wage-timing rules once W-2 flows exist (§4)? | `W2_PAYROLL` |
| C30 | **Application fees in Ever's balance.** On a balance pipe an integrator's application fee rests in Ever's platform balance until transferred; the design transfers it in the same window — confirm that leaves nothing of a third party's in Ever's balance beyond Ever's own fee | `BALANCE_PIPES` |
| C31 | **Ever-triggered payouts.** Ever putting a payee's connected account on manual payouts and triggering them (holds, cooling, reserves, cliffs left in place): is directing release of funds in the payee's own account transmission or agency, state by state? | `EVER_TRIGGERED_PAYOUTS` |
| C32 | **Payee reserves and evaluator-gated release.** Rolling reserves on demotion, and release gated on a third party's `attestation.accepted`: holding the payee's money against a future event | `PAYEE_RESERVES`, `EVALUATOR_RELEASE` |
| C33 | **Escrow.** The `auth-capture` escrow binding for one-off agent jobs: an escrow agent's obligations and licensing | `ESCROW` |
| C34 | **Consumer payers.** Before any direct consumer sign-up: Regulation E (consumer bank debits, preauthorized transfers, remittance transfers abroad), consumer card-chargeback rights, the CFPB Prepaid Rule for a consumer's prefunded balance; what a platform's own checkout must say when its consumers' cards fund flows | direct consumer sign-up (none planned) |
| C35 | **"What you see, you have" as an advertising claim.** UDAAP and state advertising exposure of the headline promise given display rounding (which rounds down), at-risk release on balance pipes, and disputes that change what was charged; the exact words each pipe may use (doc 10 §2) | MVP |
| C36 | **Unclaimed property.** Escheat of dormant `owed`, refunds pending, unspent prefund, Level 1 balances and unclaimed payouts; dormancy periods and the holder of record per state | `BALANCE_PIPES` |
| C37 | **Sanctions freezes.** When a party is frozen on a hit: does accrual stop or continue as a memo; what happens to held and in-transit amounts, to an authorized card block, and to money already in the payee's own account; blocking versus rejecting under OFAC rules | MVP (freeze path); `BALANCE_PIPES` (held amounts) |
| C38 | **Hourly merchant-initiated authorizations.** Stripe's and the networks' tolerance of a card authorized every hour per payer (720 a month): issuer velocity declines, Visa's misuse-of-authorization and Mastercard's processing-integrity fees for authorizations released without capture; whether a longer default block is required | MVP (`reserve` on `stripe_direct`) |
| C39 | **FX deferral as holding.** On a balance pipe, converting at the payout rather than at the window's transfer keeps the payee's money in Ever's balance until the payout — that is Level 1; confirm `fx_point: transfer` at Level 0 is the only Level 0 option | FX (later) |
| C40 | **Freelance prompt-payment laws.** New York's Freelance Isn't Free Act (payment within 30 days of completion unless the contract says otherwise), California SB 988 and their peers against cliffs (`nothing_until`), 30- and 60-day reserves and a 7-day card hold on individual freelancers; the design defaults cliffs and multi-week holds off for individuals — confirm and list the states | `CLIFFS_PENDING`, `PAYEE_RESERVES` |
| C41 | **The 90-day cash-balance sweep.** Unreconciled cash-balance funds auto-return at 75 days and are swept into Ever's platform balance at 90: what Ever must do with swept funds, how the runway must warn before 75 days, and whether reconciled balances expire at all | `BALANCE_PIPES` |
| C42 | **Withholding custody.** Ever as filer holding withheld tax between the settlement split and the Form 945 deposit: custody of government money, the deposit calendar, and the trust-fund character of withheld amounts | `WITHHOLD_FILER` |
