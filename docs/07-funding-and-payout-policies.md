# 07 — Funding and payout policies: the two cadences, trust tiers and risk

> The engine (doc 04) decides **how much** was earned. Policies decide **when, and how much to
> request** — a block size, a replenish amount, a `min_amount` — and only the engine and the rail
> event handlers ever **book**: a buggy or hostile policy can ask at the wrong moment or for the wrong
> sum, and the ledger still records only what the boundary computed and the rail confirmed. That
> inversion follows Ever Now's metering design and is what makes policies safe to ship as plugins.

---

## 0. The pipe comes first

Before any cadence: **which pipe** the flow runs through (doc 02 §7.4), because the pipe decides where
the money sits between the payer's funding cadence and the payee's payout cadence and which of the
policies below even apply.

**The MVP pipe, `stripe_direct` — the payee is the merchant.** The payee connects their own Stripe
Standard account; the payer saves a card or US bank account once; every settlement window Ever
creates one ordinary charge **on the payee's own Stripe account** for the seconds that ran, with
Ever's per-second fee as the application fee. Its funding modes are **`reserve` for cards** (authorize
the next block, default one hour, bill exactly what accrued at the block's end, authorize the next —
one authorization per block, never stacked) and **`charge` per window for bank debits** (default
daily, with the 60-day ACH return note). There is no payer balance and no runway: the payer-facing
number is **"next charge: $X at hh:mm"**, and the payer's "funding policy" is the block length, the
debit window and the daily cap. The money lands in the payee's own Stripe balance, and **payouts are
the payee's own Stripe schedule** (daily, weekly, monthly, or Stripe's Instant Payouts the payee
triggers) — Ever mirrors them and creates none, so a "free payout" is Stripe's to give in this pipe,
not Ever's. Ever never holds the money; to Stripe it is an ordinary Connect platform with Standard
accounts, direct charges and application fees, which is expected to need no restricted-business
approval. The promise to the payee is **"every second is billed to the payer and
lands in your own Stripe account"**: a card block is authorized before it runs; if a charge fails the
flow pauses at once; the payee carries disputes like any Stripe merchant, with the evidence Ever
supplies.

**Balance pipes (later)** are every pipe in which the payer prefunds a balance Ever books against
— `stripe_cash_balance`, `stripe_connected_payer_debit`, `moov_wallet`, `arrears_destination_charge`
at Level 0 (party-held), `platform_prepay` at Level 1 (a flag). **`prefund`**, **runway**, **`owe`**,
the **trust tiers and release states of §3**, Ever-triggered payouts and the free weekly payout all
belong to these pipes. At Level 0 the payer's prefund is their own balance at the holder (a customer
cash balance in their name on Ever's Stripe account, drawn once per window with minutes of transit
through Ever's platform balance; their own connected account; their own Moov wallet) and each window
lands the money in the payee's **own** account; at Level 1 fundings rest in Ever's balance and Ever
pays payees from it. The design intent at Level 0 is no licence of Ever's own; each pipe prints what
its shape implies, and Stripe's approval of the funds flow and a legal review confirm it
(doc 06 §5.2). The policies below are the same in every pipe that uses them; what
changes is where a prefund can live and when the payee credit happens.

## 1. Funding policies (payer side)

A payer has exactly one funding policy per currency per pipe. It names a **mode**, the rails it may
use, the numbers it watches, and what happens when the money runs out. Runway is computed on the payer's **total outflow** — the flow rates plus any platform surcharge legs (doc 04 §3.4) — so an Ever Now buyer's fee shortens the runway exactly as it spends the money.

```json
// stripe_direct — a card payer (MVP)
{
  "pipe": "pipe_stripe_direct",
  "mode": "reserve",
  "rails": ["stripe:card"],
  "block": "PT1H",
  "max_per_day": "2000.00",
  "on_underfunded": "pause",
  "alerts": ["reserve.declined", "reserve.expiring"]
}

// stripe_direct — a bank-debit payer (MVP)
{
  "pipe": "pipe_stripe_direct",
  "mode": "charge",
  "rails": ["stripe:us_bank_account"],
  "every": "P1D",
  "at": "02:00", "tz": "America/New_York",
  "on_underfunded": "pause"
}

// a balance pipe (later)
{
  "pipe": "pipe_hosted_prefund_usd",
  "mode": "prefund",
  "rails": ["stripe:bank_transfer", "stripe:card"],
  "runway_min": "PT8H",
  "runway_target": "P2D",
  "replenish": { "method": "charge", "source": "fs_…", "max_per_day": "5000.00" },
  "on_underfunded": "pause",
  "alerts": ["PT24H", "PT4H", "PT1H"]
}
```

### 1.1 The modes

| Mode | What keeps the money real | Guarantee to the payee | Cost profile (the rail's, at cost; Ever's fee is a separate per-second line and never changes with cadence) | Who it suits |
|---|---|---|---|---|
| **`reserve`** (the `stripe_direct` default for cards) | Ever Pay authorizes the next **block** of runway on the saved card (default `PT1H`; **never shorter than one hour**; bounded by the rail's authorization horizon), captures exactly what accrued at the block's end, authorizes the next block. **One authorization per block, one capture, the remainder reversed at once, never two open authorizations on one card** (Visa misuse-of-authorization and Mastercard integrity fees). The telecom prepaid-quota loop (reserve → use → report). | **Strong**: an authorization is the issuer's promise; captures of an authorized amount fail very rarely (doc 06 §3.1 specifies the four edge cases) | Card economics per captured block: at $120/h hourly blocks cost 3.15%; the block floor is derived from `RailEconomics` so a **$30/h payer gets a 4-hour block ($120)**, never a $0.50 capture | Anyone who wants to start in sixty seconds with a card; the MVP default |
| **`charge`** (the `stripe_direct` default for bank debits) | Ever Pay debits the payer's saved bank account once per window (default `P1D`) for the seconds that ran. The ACH mandate states that the authorization **extends to charges by connected accounts**, discloses **variable amounts**, and Ever sends the **7-day advance notice** of a varying debit that NACHA and Reg E require; the 60-day consumer return window is shown to both parties | **Window-bounded**: the payee's exposure is one window; a returned debit pauses the flow and is shown as owed | 0.8% capped $5 per debit; cheaper than cards above $10 a window | Employers paying by bank; the hourly-employer example of §4 with a bank account on file |
| **`prefund`** (balance pipes; the default there) | The payer pushes money ahead (bank transfer, instant rail, digital dollars) into their **own** balance at the holder (Level 0) — or, with the `prepay_to_ever` flag at Level 1, into **Ever's** balance ("my Ever balance"). Ever Pay watches `runway` and asks for (or automatically pulls) a top-up when it falls below `runway_min`. | **Full**: accrual never exceeds money already there; released to the payee as `final` or `released_at_risk` (§3) | Cheapest: 0.5% capped $5 per draw on Stripe — percent-only below a $1,000 draw, then the cap makes daily cheaper than hourly (doc 06 §3); instant rails ~free | Employers, platforms, anyone paying more than a few hundred dollars a week — later |
| **`arrears`** (balance pipes; explicit, never a default) | Nothing ahead. Ever Pay charges the payer *after* the work, every `every` (`P1D`, `P1W`) or at `threshold`, for what accrued. On a card the charge is a capture of one block of at least an hour, so **`PT10M` on a card is refused at validation**; a 10-minute cadence exists only as a settlement window on a bank-prefunded balance | **None from Ever Pay**: unpaid accrual is shown to the payee as **owed**, never as `available`; a failed charge pauses the flow and leaves the owed amount visible | Card daily 2.9% + $0.30 on the day's total; bank debit 0.8% capped $5 | Trusted relationships migrating from weekly invoicing; marketplace platforms that carry the credit risk themselves under their own payment-protection terms |
| **`manual`** (balance pipes) | The payer tops up by hand | Full, while money lasts | — | Testing; tiny payers |

`reserve`, `charge` (within its window) and `prefund` are the modes under which the **guarantee of
doc 02 §5.1 holds in full** for their pipe class. The payee's app always states the mode of each flow
in words: *"Billed to Acme's card hour by hour"*, *"Billed to Acme's bank account daily"*, *"Funded
ahead by Acme"*, *"Acme pays after the fact — $42.10 owed"*. A mandate's `max_per_interval` is a
**calendar-free, consecutive fixed span from the mandate's anchor** (`P1D`, `P1W`); `P1M` is refused
like `per: month` (doc 04).

### 1.2 Replenishment (balance pipes)
In `prefund`, when runway falls below `runway_min`:
1. `payer.runway_low` fires; the dashboard and e-mail show the bank-transfer instructions and the
   amount that restores `runway_target`.
2. If a `replenish` source is set, Ever Pay pulls it: a bank debit (0.8% capped $5, lands in days —
   so `runway_min` must be **at least twice the debit's settlement time**, enforced at policy
   validation: a bank-debit replenishment implies `runway_min ≥ P2D`) or a card charge in blocks of
   at least the rail-derived floor (the block that produces $120 at the payer's rate — 1 h at $120/h,
   4 h at $30/h; there is no separate dollar floor).
3. If runway still reaches zero, `on_underfunded` applies.

The policy refuses at validation any combination whose arithmetic cannot work: a 4-day bank debit
with a 2-hour `runway_min`, a card block below the rail's fee floor or shorter than an hour, a
reserve block longer than the rail's authorization horizon. On the `stripe_cash_balance` pipe the
policy also watches the **age** of a prefund: a top-up older than 60 days raises `payer.runway_low`
with *"top-up ageing"*, at 75 days the engine treats it as returned unless Stripe's documentation is
confirmed to say otherwise (the two readings of the 75-day rule are unverified — doc 06 §5.3),
and anything Stripe sweeps into Ever's balance at 90 days is booked as a refund owed to the payer
and tracked for unclaimed-property purposes.

### 1.3 `on_underfunded`
| Value | Behaviour at `t_exhaust` |
|---|---|
| **`pause`** (default for `reserve`, `charge` and `prefund`) | Every flow of the payer pauses at the exhaustion instant — in `stripe_direct`, at the end of the last authorized block when a re-authorization is declined, or at once when a charge fails; resumes when funds land or a new authorization succeeds (`requested == Running`; `clock` flows wait for an explicit resume, doc 04) |
| **`owe`** (default for `arrears`; allowed in other modes only under a platform's explicit risk acceptance) | Flows keep accruing into the payee's **owed** column up to `owed_limit` per payer (default one day of outflow), then pause |
| `close` | Flows close at exhaustion; a new flow must be opened |

Nothing ever accrues into `available` beyond funded money. `owe` is the "debt, not liquidation"
convention of money streaming made explicit and bounded, with the alerts and the payer-side stop
that Ever Pay makes the default.

In the terms of doc 18 (primitive 11) these are the three sound ways to handle running out: `pause`
suspends, `owe` records a bounded debt, `close` ends. The other strategies libraries offer — *drop*,
*latest*, *missing* — are rejected: dropping accrual forfeits earned work, "latest" means nothing for
a sum, and "missing" leaves an unmarked gap in the balance. Exhaustion is a **shared kill switch**: every
flow of the payer pauses at one computed instant.

**Triggers.** Checkpoint and settlement cadences are expressed as *whichever first* of **time** (the
window), **amount** (the rail's `min_draw` or a threshold) and **transition** (pause, rate change,
close, payout request). A policy that cannot be written as such a trigger is not a policy.

### 1.4 Alerts and the dashboard number
In `stripe_direct` the payer's number is **"next charge: $X at hh:mm"** — the block or window that is
running and what it will bill — with `reserve.declined` and `reserve.expiring` as the alerts and the
daily cap as the only limit. In balance pipes payers watch **runway**, not a ticking drain (the
taxi-meter effect). Alerts fire at the configured runway marks and at
`funding.failed`, `reserve.declined`, `reserve.expiring`. A payer's dashboard leads with *"Runway:
1 d 14 h · next top-up Thursday · $3,840 across 6 flows this week"*.

The lead time is fixed: `payer.runway_low` fires when runway crosses `runway_min` **and
again at half of it**, each with `lead_seconds` and `exhausts_at`, so a payer (or an agent) learns
*before* a flow pauses and knows how long it has. **The default `runway_min` is `PT8H`, and the rule
is that it is at least twice the slowest replenishment rail's settlement time** — so a payer who
replenishes by bank debit is moved to `P2D` or more at validation, and a bank transfer started at the
alert still lands first. Alerts notify; only exhaustion interrupts: "alerts notify, hard limits
interrupt".

### 1.5 The European funding order
In the EU and UK the cheapest and safest payer rail is the one that costs nothing per window and
cannot be reversed: a **push** from the payer's bank into the payer's own balance (SCT Inst or FPS,
at price parity with a regular transfer, final on arrival). The policy editor offers rails in this
order and says why in words:

1. **Push** (`bank_transfer`): the payer schedules a standing instant transfer at the funding cadence
   to the unique IBAN or sort code shown, typing the beneficiary name exactly as displayed (VoP/CoP).
   Default for every European payer.
2. **SEPA Direct Debit B2B** (`sdd_mandate: b2b`, €0.35) for business payers who insist on being
   debited: no refund right once authorised; the mandate is registered at the debtor's bank.
   **SDD Core** and **Bacs** are offered only with the reversal-window hold of §3 (8 weeks Core;
   unbounded Bacs Guarantee), never as the runway itself.
3. **Commercial VRP** (`vrp_mandate`, UK, behind a flag): one consent, pulls of the exact window
   amount at the funding cadence, instant and irrevocable, pence per pull — enabled for UK payers the
   day a UKPI-certified PISP confirms the use case (doc 11 §5).
4. **Cards** (`reserve`) as the fast start for payers without a bank integration, at 1.5% + €0.25
   per capture; open-banking single payments and Wero for consumer payers later.

Payouts in Europe default to the payee's **bank account** (`payout_method: bank_account`, standard
SEPA or FPS, the free rail) with Instant Payouts (1%, min €0.50 / 40p) as the payee's opt-in; there
is no card-payout path for EU/UK because the instant rails already reach every account in seconds.
A payout destination with a `name_check` other than `match` does not receive money until the payee
confirms the suggested name (`close_match`) or re-enters the credential (`no_match`, `not_possible`).

---

## 2. Payout policies (payee side)

What a payout policy *is* depends on the pipe's `payout_control` (doc 02 §7.5):

- **`rail_schedule`** — the `stripe_direct` default and the only option on a Standard account: the
  payee's payouts are **their own Stripe payout schedule**, set in their Stripe dashboard (daily,
  weekly or monthly; Stripe's Instant Payouts on request, at Stripe's own price and eligibility).
  Nothing is held back, Ever never touches release, and Ever creates no payout: it mirrors the
  holder's balance and payout events and links to the dashboard. A **free payout is Stripe's to give
  in this pipe, not Ever's**, and so is the first-payout timing for a new account (7 days). The
  payee's view is *earned (ticking) · billed so far · in your Stripe balance · next charge at …*.
- **`ever_triggered`** — balance pipes on Express / Accounts v2 accounts (later): the connected
  account runs on manual payouts and Ever's `payout-schedule` plugin creates each payout from the
  policy below, under the note *"Ever directs release from your account"*. This is
  what a 12-hour cadence, a time of day, `min_amount`, `hold_back`, holds, cooling, reserves and
  cliffs require. US manual-payout holds are capped by Stripe at **2 years**.

A payee on a `ever_triggered` pipe has one payout policy per currency:

```json
{
  "schedule": { "every": "P1W", "at": "18:00", "tz": "America/New_York", "weekday": "friday" },
  "min_amount": "20.00",
  "destination": "pd_…",
  "instant": { "allowed": true, "fee_payer": "payee" },
  "hold_back": "0.00"
}
```

| Field | Meaning |
|---|---|
| `schedule` | `every: PT12H / P1D / P1W / P1M` with `at` and `tz` · `manual` ("Withdraw" button) · `instant_on_checkpoint` (every settlement window; allowed only where the rail's instant speed is free or platform-paid; on a streaming rail, literally continuous). "Instant" is a **speed** a payee asks for on one payout, not a schedule |
| `min_amount` | Do not pay out below this (avoids paying a fixed fee on cents) |
| `destination` | Default destination; a payout request may name another |
| `instant` | Whether the payee may use the rail's instant speed and who pays its fee (`payee` default; a platform may absorb it) |
| `hold_back` | Keep this much in `available` (payees who use the balance to pay others later) |

**Defaults, and why:** `schedule` = **weekly (`P1W`), the
free rail** on hosted Ever rails, in the payee's local evening; `min_amount` ≈ $20; **daily** standard
payouts are allowed and carry the rail's own cost — Stripe's $0.25 + 0.25% per payout, shown per
payout as an absolute amount and the net, never as a percentage alone; **instant** is a paid option at
1% (min $0.50, max $9,999, ~30 minutes) quoted before the click. Platforms may make daily free on
their own pipes by absorbing the rail cost. The payee always has a **free rail** — an industry norm
and a statutory requirement in most US earned-wage-access regimes, which Ever Pay honours even though
it is not an EWA provider (doc 11 §3). 68–73% of gig and hourly workers prefer same-day pay, and the
CFPB's arithmetic turns a $3 fee on a $50 four-day draw into a 580% APR — so a fee-bearing speed is
**never** the default and small draws are discouraged by `min_amount` rather than by a fee.
`hold_back` is presented as *"set aside"*; a fixed weekly amount with the rest kept available (*"pay me
the same amount every Friday"*) is a smoothing option for later. Freelancers rank
certainty — no holds, no clawbacks, no late payment — above speed (marketplace holds of 10–17 days
before money is available, 85% paid late at least sometimes), which is what the guarantee answers
before any instant rail does.

### 2.0 Payouts in another currency
A flow has one currency — the payer's. Where the conversion happens is the pipe's `fx_point`:
- **`transfer` — every Level 0 balance pipe.** The conversion happens **once per settlement window
  per payee, on the settlement transfer**, through the rail's own locked quote (Stripe: `fx_quotes`
  on the transfer, five-minute lock, 0.07% premium on major pairs; other FX providers slot into the
  same seam), with the quote stored on the transfer. Stripe does not convert on a payout leg, and holding
  USD in Ever's balance until the payout would be Level 1 — so "convert once, at payout" is impossible
  at Level 0.
- **`payout` — Level 1 pipes only**, where Ever's balance holds the money until the payout and one
  conversion per payout is possible.
- In `stripe_direct` FX is the payee's own Stripe matter: the charge is in the flow's currency on the
  payee's account and Stripe converts on the payee's payout under Stripe's own disclosure.

Never per checkpoint — every rail prices FX as a percentage of the amount plus a per-lock premium, so
many small conversions cost at least what one large one costs and add quote-expiry races and
residues. The payee sees exact earnings in the flow currency plus an **indicative** converted figure
labelled as such, with the reference rate (ECB), its timestamp and the mark-up percentage; the quote
shown before a `ever_triggered` "Withdraw" is guaranteed for its lifetime; an expired quote is
re-quoted and, if the destination amount moved more than the payee's tolerance (default 0.5%),
confirmed again rather than executed. A payee with a destination in the flow's currency is never
converted. Payee-currency flows funded by converted top-ups (the payer bears FX; the payee's pay is
fixed) are an opt-in flag, later. Disclosure follows the EU shape everywhere: the rate, its mark-up
over the ECB reference as a percentage, the payout fee, and never the words "free FX".

### 2.1 Payouts only ever draw settled `available`
`unsettled` ("arriving", doc 05 §4.2) is money the window has not yet moved into the payee's own
account; `pending` (doc 05 §5) waits for the funding behind it to become final or to be released;
`owed` is not money. A `ever_triggered` payout draws `available` only — `final` first, then
`released_at_risk` — and a request larger than it is refused with the four numbers. A failed draw
after a checkpoint leaves `unsettled` in place: the payer's balance is retried next window, the
payee's "arriving" waits, and after three retries the payer's flows pause.

### 2.2 Tax identity gates
A payee's **tax identity** (W-9 with a verified TIN; W-8BEN / W-8BEN-E for non-US payees, renewed by
31 December of the third following year) is collected at onboarding as structured data and gates
settlement, not accrual. Who files depends on the pipe. Under **`stripe_direct`** the payee is a
Stripe merchant: **Stripe files the 1099-K** for the payee's card volume, the **payer files the
1099-NEC** for anything not card-settled, and Ever is neither a payment-settlement entity nor the
payor; `withhold` is therefore **impossible** in this pipe (the payee's own account cannot withhold
from itself) and the only option is `on_missing_tin: pause`. Under a balance pipe where Ever is the
payor, the `tax-withholding` policy decides what happens without a TIN: `pause` (default) holds
settlement to that payee — the number keeps ticking, the money stays in the payer's balance, and the
payee sees *"Add your tax details to be paid"*; `withhold` lets the settlement proceed with 24%
routed by the rail's split to the filer's withholding account. A "B" notice runs the same machine
(`cp2100_received → first_notice_sent ≤ 15 business days → withhold ≤ 30 business days →
w9_received → stop ≤ 30 calendar days`). Stripe's own rule — payouts disabled when a 1099 capability
is on and tax info is missing past a charge-volume threshold — is the floor this policy sits on; the
threshold Stripe applies today is to be re-verified ($600 has been cited, while TY2026 reporting
thresholds are $2,000) and is dated data in configuration, never code.

---

## 3. Trust tiers, release states and the loss reserve (balance pipes, later)

**Who is liable, stated once.** Where a funding is reversible (cards, bank debits), *someone* carries
the gap between "captured" and "final". In **`stripe_direct`** that is the **payee**, as the Stripe
merchant of record on a Standard account (`losses: stripe` — Stripe debits the payee's own account for
a dispute, and the payee answers it with the evidence Ever supplies); Ever carries no negative-balance
liability, so none of the tiers below apply in the MVP pipe, where fraud controls reduce to velocity
caps, Radar on the payee's own account, and the payout-takeover controls that still matter even
though destination changes happen in Stripe's dashboard rather than Ever's. In a **balance pipe on
Express or Accounts v2 accounts** the **platform is normally liable** for negative balances — Ever in
hosted Ever Pay, the operator in bring-your-own-rails and self-hosted modes. The tiers below are how that liability is bounded.

**Two release states (doc 02 §5.1, doc 05 §3).** Money reaches a payee's
`available` either as **`final`** — the rail can no longer reverse it — or as **`released_at_risk`** —
released before finality under the pipe's `release_policy`. The default policy is `tiered_at_risk`:
Ever (or the platform that owns the pipe) underwrites released money from a **loss reserve sized on the
volume released at risk** (not on fee revenue), and **it is never clawed back from the payee**. A pipe
may choose `finality_wait` and release nothing early; a platform may be stricter per pipe. The hold
is a **payer-side** trust ladder, mirroring Ever Now's payee-side ladder, combined with
the payee-side ladder of §3.3 by one rule: **money releases at the later of the payer-tier and the
payee-tier instants.**

| Payer tier | Requirement | Card-funded money becomes `available` to payees after |
|---|---|---|
| 0 — New | Business verification (KYB) via the rail; card on file | 7 days, as `released_at_risk` (the card dispute window is ~120 days) |
| 1 — Established | ≥ 30 days of history, ≥ **$2,000** settled, zero disputes | 2 days, as `released_at_risk` |
| 2 — Trusted | ≥ 90 days, ≥ **$10,000** settled, zero disputes, optional reserve deposit | on capture, as `released_at_risk` |
| Any tier, **bank-transfer prefund** by US ACH credit | — | **`pending` for 5 banking days** (the remitting bank's reversal window), unless the payer's tier releases it earlier at risk; then `final` |
| Any tier, **bank-transfer prefund** on an instant rail (RTP, FedNow, SCT / SCT Inst, FPS push) | — | at settlement, as `final` (irreversible on arrival) |
| Any tier, **bank debit** to replenish | — | when the rail reports it settled **plus the scheme's reversal window**: US ACH 60 days (consumer) / 2 banking days (business), SDD Core 8 weeks, Bacs open-ended (Guarantee) — so Core and Bacs money sits in `payer:provisional` and funds payees only when the payer's prefund has nothing final left; SDD B2B has no window |

Tiers are configuration rows, not code (the thresholds above are the defaults). A platform
account sets its own tiers for its own payers. Payees see the consequence honestly: *"$212.40
available · $48.00 pending until Fri"*.

### 3.1 Disputes and chargebacks
A dispute on a card funding pulls money back from the platform's position. Recovery order:
`payer:provisional` (unspent) → `payee:pending` (not yet released, by funding reference; Ever's fee on
it reverses too) → the platform's **loss reserve** (`reserve:losses`, sized on the volume released at
risk) → `losses:disputes`. A payer with a dispute drops to tier 0 and may be restricted. A payee's
`available` — `final` or `released_at_risk` — is **never** clawed back for a payer's dispute: that is
the whole point of the tiers. **The one exception is fraud by the payee themselves**: collusion with
the payer, a stolen card the payee knowingly ran, or account takeover the payee staged. The payee
terms state that exception and its basis (the holder's own reversal and negative-balance rights, which
the payee accepts at onboarding), and doc 12's compromise runbook acts under it — reversing payouts,
debiting the account and placing a reserve — only with the two-person rule and a logged finding.

### 3.2 Platform-level risk gates (plugins)
`risk-basic` ships rules a platform can enable: per-payer daily funding caps, velocity limits on new
payers, mandate caps, geo and sanctions screening results from the rail, and "first flow of a new
payer must be `prefund`". Gates run before a flow opens or a funding is created and can only refuse
or require confirmation — never move money (doc 05 §10). On `stripe_direct` these gates are the whole
fraud toolkit on Ever's side.

### 3.3 Payee tiers for Ever-triggered payouts — a reversible pull against an irreversible push
When the payer funds by card and the payee is paid by an Ever-triggered instant push (doc 06 §2.3) on a
`ever_triggered` pipe, the pull can be charged back for ~120 days and the push is final in seconds;
the platform or its sponsor carries the gap. Cooling periods, reserves and Ever-directed release
exist **only** in pipes with `payout_control: ever_triggered` — on a Standard account they are
Stripe's, and Stripe caps a US manual-payout hold at 2 years. The tiers follow
Stripe's own prescription for instant payouts and the networks' velocity controls:

| Payee tier | Entry | New-destination cooling before instant | Instant cap per day | Card-funded money reaches `available` | Reserve |
|---|---|---|---|---|---|
| **T0 — new** | rail KYC passed; destination verified (instant or micro-deposit; $0 auth on a debit card) | **72 h**, and no instant until one standard payout has settled | $0 (standard only) | 7 days after capture (`released_at_risk`), and never before the payer's tier allows | **none** — no rolling reserve at T0; a reserve appears only on demotion after a dispute |
| **T1** | ≥ 14 active days, ≥ $500 settled, no disputes, identity check or bank-ownership name match | **48 h** | $1,000 | 2 days after capture | none unless disputed |
| **T2** | ≥ 60 days, ≥ $5,000 settled, disputes < 0.5%, payer tenure ≥ 30 days | **24 h** | $5,000 | on capture | none |
| **T3** | ≥ 180 days, ≥ $25,000 settled, zero fraud disputes | 24 h; same-day with step-up and old-contact confirmation | $9,999 (Stripe's per-payout maximum) | on capture | none |
| **Demotion** | a dispute, Radar `elevated`/`highest`, a destination change from a new device, a sanctions hit | instant frozen; re-cool 72 h | $0 | T0 rule | rolling 30% for 60 days |

Anchors: Stripe's per-payout maximum is $9,999 and its reserve example is "30% for 60
days rolling"; card disputes run ~120 days and consumer ACH returns 60. Untiered rules: a **3DS
challenge on the first authorization of every new card** (the only point where liability shifts;
merchant-initiated captures carry none) and the card marked for merchant-initiated transactions under
the mandate record, whose terms state how the amount is determined and how to cancel; BIN
classification with `regulated_status` (regulated debit is an order of magnitude cheaper to pull and
sizes the reserve); `prepaid` never funds; **new payer + new payee pairs capped at $2,000/day of card
funding for 7 days**; AVS/CVV2 and duplicate-card checks on card link; sanctions screening of both parties
before the first movement, with a `frozen` flow state on a hit (doc 02 §4); Mastercard's 30-minute
funding reversal when a push fails; the loss reserve sized to the volume released at risk; the 1%
Instant Payout fee passed to the payee as a rail cost so instant has a visible price. Pushes never
happen more often than the payee's payout cadence; **pulls never more often than one block of at
least an hour**. Cliffs (`nothing_until`) and holds longer than a week are **off by default for
individual freelancers** and allowed for business-to-business and agent pipes, because New York,
California, Illinois and New York City require payment within 30 days of completion. The tiers are configuration rows; this table is the default set.

---

## 4. Worked configurations

| Who | Pipe · funding | Payout | What they see |
|---|---|---|---|
| **Hourly employer** — employer charged every 10 min, employee paid every 12 h | `stripe_direct` (MVP): `reserve`, card, block `PT1H` — the employer's card is authorized for $120 each hour and billed for exactly the minutes that ran (3.15% card cost, borne by the employee as merchant unless `rail_cost_payer: payer`); Ever's fee $0.60/h as the application fee. A card is never pulled every 10 minutes (one block of at least an hour, §1.1); a 10-minute *settlement window* exists only on a bank-prefunded balance pipe, later | the employee's **own Stripe payout schedule** — daily is the closest Stripe offers on a Standard account; a true `every: PT12H` needs a `ever_triggered` balance pipe (later) | Employee: *"Billed to Acme hour by hour · $29.06 earned · $119.40 in your Stripe balance · next charge 15:00"*. Employer: *"Next charge: $120.00 at 15:00 · $2,000/day cap"* |
| **Employer with 40 contractors** | `stripe_direct`: `charge`, US bank account, `every: P1D` — one ACH debit per contractor per day on each contractor's own account (0.8% capped $5) · **Later**: a `stripe_cash_balance` pipe with `prefund`, bank transfer, `runway_min: P2D` (bank-debit replenishment ⇒ twice its settlement time), `runway_target: P7D`, one draw per window for all 40 | MVP: each contractor's own Stripe schedule · later: `ever_triggered`, `P1W` free or daily at the rail's $0.25 + 0.25%, instant at 1% | Employer, MVP: *"Tomorrow's debits: $38,400 across 40 flows"* · later: *"Runway 6 d 2 h"* |
| **Marketplace platform, direct mode** | `arrears` on an `arrears_destination_charge` pipe under the platform's mandate, charged to the client weekly; the platform runs its own payment-protection terms; Ever Pay in bring-your-own-rails mode (later) | freelancer-chosen, instant fee shown | Freelancer: live earned/owed per contract; the platform's own guarantee text |
| **Ever Now slot** | `stripe_direct`: the seller connects their Stripe Standard account through Ever Pay; the buyer's card saved once at checkout; the slot is a flow whose `reserve` **adopts** the checkout authorization (`adopt_reservation`, re-authorized before it expires); Ever Now's own fee is an application fee | the seller's own Stripe schedule | seller: ticking meter; buyer: a summary |
| **AI agent paying for an API by the second** | MVP: `stripe_direct`, `reserve` on the operator's card under a mandate with `max_rate` and `max_total_per_interval` (a fixed span from the mandate's anchor, `P1D` or `P1W`) · later: a `digital_dollar` pipe, `prefund` | MVP: the API operator's own Stripe schedule · later: `instant_on_checkpoint` on a streaming rail | the resource stays open while the flow is active |

---

## 5. Why Ever Pay never advances money, and why that matters legally
Every policy above shares one property: **the payee's `available` is the payer's own money that has
already reached the payee's account at the holder** — in `stripe_direct` as the payee's own merchant
proceeds, billed second by second; in a balance pipe at Level 0 settled into the payee's own account
and released as `final` or, at Ever's or the platform's risk and never clawed back from the payee, as
`released_at_risk`; at Level 1 held by Ever and paid out; in every case it was the payer's money
first. Ever Pay is never the lender of the gap.
The design assessment draws the consequence: employer-funded payment of wages already earned is wage
*payment*, governed by wage-payment law, and sits outside the "earned wage access" and consumer-
credit regimes whose defining feature is a *provider advance recouped on payday*. The `owe` mode does
not change this — owed money is a memo of what the payer has not paid, shown to both parties, and
Ever Pay does not front it. The invariant is enforced in the ledger (doc 05 §4 property 1), stated in
the contracts, and is the first thing a regulator or a Stripe risk reviewer is shown.
