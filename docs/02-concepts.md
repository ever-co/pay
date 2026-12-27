# 02 — Concepts: the primitives of Ever Pay, in plain English

> This document defines the words. Every other document, the API, the SDKs, the dashboard and the
> MCP tools use exactly these words with exactly these meanings. If a later document needs a word
> that is not here, it is added here first. **No crypto vocabulary appears anywhere in the public <!-- vocab-ok: the rule names the words it bans -->
> surface** — a stablecoin is "a digital dollar on a fast rail", a wallet address is a "payout <!-- vocab-ok: the rule names the words it bans -->
> destination", a blockchain is a "rail". The rule is not cosmetic: the product's one promise is <!-- vocab-ok: the rule names the words it bans -->
> that a developer or an AI agent integrates streaming money with the payment vocabulary they
> already know.

---

## 0. The one-paragraph model

A **payer** saves a way to pay once — a card or a bank account. A **payee** connects their own
Stripe account. A **flow** is opened from that payer to that payee at a **rate** — money per unit of
time — through a **pipe**, the configured path the money takes (§7.4). While the flow is active,
money **accrues** to the payee continuously, exactly, at that rate; the payee watches it tick up by
the second. Ever Pay periodically **checkpoints** each flow, booking what has accrued in a
double-entry **ledger**. On the first pipe Ever ships, **`stripe_direct` — the payee is the
merchant**, each settlement window turns the seconds that ran into one ordinary Stripe charge from
the payer to the payee's own Stripe account (a card is authorized for the next block *before* it
runs and billed for exactly what accrued; a bank account is debited once a day), and the payee's
own Stripe payout schedule sends it to their bank. Nothing rests anywhere Ever controls; to Stripe
it is periodic payments from one party to another, and Ever's fee rides on each charge as an
application fee. Later pipes add a prefunded **balance** with **runway** on the payer side (their
own money, resting where the pipe puts it) and an Ever-run **payout policy** on the payee side (weekly
for free, daily at the rail's cost, on demand). The two cadences are independent in every pipe.
**A payee is never shown as earned anything the payer has not already paid or committed**: when a
charge fails, or a prefunded balance runs out, every flow from that payer pauses at the exact instant
the money did — that is the guarantee, and it is the reason this is not a loan product.

```
          funding (payer's cadence)                                      payout (payee's cadence)
Payer ──[saved card · saved bank account]──▶ one Stripe charge per window ──▶ ┌──────────────────────┐
                                             on the payee's own Stripe        │ Payee's own Stripe   │ ──▶ Payee's bank,
                 flow @ rate (continuous) ──▶ account, for the seconds         │ balance              │     on the payee's own
                 checkpoints: ledger entries, that ran; Ever's fee rides       │ (Ever mirrors it)    │     Stripe payout schedule
                 free, as often as needed     on it as an application fee      └──────────────────────┘
                                                                                the regulated holder
                                                                                (Stripe today — doc 11)
```

That is the **`stripe_direct`** pipe, the first one Ever ships. In the sentence *"Employer →
every 10 min charged → Ever → every 12 hours paid → Employee"*, "Ever" is the ledger and the two
clocks, not a place money stops: Ever Pay keeps the **ledger of record**, counts the seconds and
tells Stripe what to charge. The money between the two cadences rests in one of three places, and
that choice is the **holding level** (§7.3); the exact path it takes is
the flow's **pipe** (§7.4):

- **Level 0 — party-held (the default).** The money between the cadences sits in the parties'
  **own** accounts at the holder, never in Ever's. On the payee side that is their own Stripe
  account; on the payer side it depends on the pipe's funding shape. In `stripe_direct` nothing is
  stored anywhere: a card is authorized for the next block and charged for what accrued, a bank
  account is debited for the window; the payee's own Stripe payout schedule releases the money.
  Later Level 0 pipes let a payer prefund — into a customer balance in the payer's name on Ever's
  Stripe account (drawn once per window and in transit through Ever's platform balance for minutes),
  into their own connected account, or into their own account at Moov — and let Ever trigger the
  payee's payouts (§7.5). The design intent is **no licence of Ever's own**: each pipe uses the
  lightest shape its rail offers and prints a plain-English note on what that shape implies.
  `stripe_direct` is the lowest-scrutiny Connect pattern there is (Standard accounts, direct charges,
  application fees: no custody, no payout control) and is expected to need no restricted-business
  approval; a legal review confirms it (doc 11 §1). Pipes that hold a prefund carry their own note
  and are confirmed by Stripe's approval of that funds flow.
- **Level 1 — platform-held (a flag, off by default).** The money sits in **Ever's** balance at the
  holder and Ever pays the employee from it. This is "Ever holds", the activity state
  money-transmitter licences cover; it is enabled when a legal review and, where needed, the
  licences say so.
- **Level 2 — own accounts.** Ever's own safeguarded bank accounts (doc 11 §9).

All three share one ledger and one engine; the level is a setting, per deployment and per account,
and **every shape is supported in the design: each customer and each flow chooses its pipe.** The
first version ships `stripe_direct` only; every other pipe is documented, flagged and built later.

---

## 1. Parties

### Account
Your Ever Pay account: a business, a platform (a freelance marketplace), a product (Ever Now), or a developer
hacking on a weekend. It owns API keys, webhook endpoints, settings and everything below. It exists
in two **modes**, *test* and *live*, with separate keys and separate data.
An account that integrates Ever Pay for its own users is called a **platform account** and may take
an **application fee** on every flow it opens.

### Payer
The party money comes from: an employer, a client, a platform's customer, the operator of an AI
agent. A payer owns one or more **funding sources** (a saved card, a bank debit mandate, bank-transfer
instructions, a digital-dollar account), a **funding policy**, zero or more **mandates** and — in
pipes that prefund — a **balance**. In `stripe_direct` a payer saves a card or bank account once, as
a customer on Ever's Stripe account holding the saved method and no money; Ever shares that method
with each payee's Stripe account the payer opens a pipe to. A payer is identified by `pyr_…`.

### Payee
The party money goes to: an employee, a contractor, a freelancer, a seller on Ever Now, an AI agent's
operator. A payee owns their **own account at the holder** (in `stripe_direct` a Stripe Standard
account they connect or create through Stripe's hosted onboarding; Ever stores its id, never their
documents), one or more **payout destinations** held at that account, a **balance** that Ever
mirrors from the holder, and — in pipes where Ever triggers payouts — a **payout policy**. Before a
payee can be paid they complete **onboarding** (identity verification run by the rail, never by Ever
Pay itself). A payee is identified by `pye_…`.

One human being can be both a payer and a payee, under the same or different accounts. They are
separate resources because they have separate obligations, separate verification and separate
balances.

**Onboarding in the first pipe** (`stripe_direct`): a payer connects a card or a US bank account in
Stripe's hosted field and accepts the charging terms; a payee connects their existing Stripe account
or creates one through Stripe's hosted onboarding — Stripe runs the identity check and holds the
documents. **The lightest onboarding** a payee can have (the card-connect option of doc
06 §2.3, on `ever_triggered` pipes later): connect a **debit card** in the hosted field and confirm
**name, address and date of birth** (the sanctions-screening minimum), with a tax form only at the <!-- vocab-ok: postal address -->
reporting threshold — *"connect a debit card, confirm your name and address, get paid in minutes; no <!-- vocab-ok: postal address -->
app, no bank login."* The card replaces bank-account details; it never replaces identity, and the
account behind it at the holder is what makes Level 0 work.

---

## 2. The money objects

### Rate
Money per unit of time, written the way people say it:

```json
{ "amount": "120.00", "currency": "USD", "per": "hour" }
```

`per` is one of `second`, `minute`, `hour`, `day`, `week`, or an ISO-8601 duration such as
`PT15M`. Internally a rate is an exact rational number of **nanominor units per nanosecond**
(a nanominor is 10⁻⁹ of a cent), so `$120/hour` is exactly `3⅓` nanominor per nanosecond and
*never* `0.0333…` of anything in floating point. Doc 04 carries the arithmetic. **No `month` or
`year` rate exists**: a month is not a fixed amount of time (doc 04 §2.4); a monthly salary is
expressed as a rate per hour, day or week against a schedule, or as a fixed cap on a flow.

### Flow
**The central object.** A stream of money from one payer to one payee at one rate, identified by
`flow_…`. A flow has:

| Field | Meaning |
|---|---|
| `payer`, `payee` | Who pays, who earns |
| `pipe` | The configured path the money takes (§7.4); defaults to the account's default pipe |
| `rate` | The current rate (changes are recorded as **segments**, never overwritten) |
| `status` | `scheduled` → `active` ⇄ `paused` → `closed`; see §4 |
| `underfunded` | A flag, not a status: the payer's balance hit zero; what happens next is the funding policy's `on_underfunded` rule (§5) |
| `time_source` | Who says when work is happening: `clock`, `heartbeat` or `reported` (§3) |
| `starts_at`, `ends_at` | Optional schedule; a flow with `ends_at` closes itself |
| `cap` | Optional maximum total; the flow closes itself at the instant accrual reaches it |
| `accrued` | Money earned so far, exact, computed on read, with the instant it was computed at |
| `settled` | Money already checkpointed (booked in the ledger); see §5.4 for the three words around it |
| `fees` | Ever Pay's fee (a per-second amount on this flow) and the platform's application fee (a per-second amount or a rate) |
| `reference`, `metadata` | Your own identifiers; an Ever Now slot id, a marketplace contract id |

Operations: **open**, **pause**, **resume**, **set rate**, **close**, plus `heartbeat` and
`report intervals` for the matching time sources. Each is one idempotent HTTPS call. Nothing about
a flow is ever edited in place: a pause ends a segment, a resume starts one, a rate change does
both at the same instant.

### Accrual
What a flow has earned so far. It is **computed, not stored**: `accrued(t)` is the sum over the
flow's segments of `rate × elapsed` through `t`, in exact integer arithmetic. The dashboard and the
SDK tick it locally from `(settled, rate, since, server_now)` with zero network traffic. Accrual is
exact to the nanominor; it becomes cents only at a checkpoint, and the sub-cent remainder is carried
forward so that no rounding is ever applied twice (doc 04 §3).

### Checkpoint
The moment accrual becomes a **ledger fact**: a checkpoint freezes the interval since the previous
one, posts one balanced ledger entry (payer → payee, fee legs included) and advances the flow's
`settled_through`. Checkpoints are **internal and free**; they move no money at any rail. They
happen on every state change (pause, rate change, close), whenever a settlement, payout or statement
needs the number, and otherwise once every `checkpoint_interval` (default one hour) — that is the one
statement of the checkpoint cadence. **The ledger records checkpoints, not ticks.** Identified by
`chk_…`. The three words around it — *settlement*, *finality*, *settled* — are defined in §5.4.

### Balance
The ledger is the record; where the money rests depends on the flow's **pipe** (§7.4) and its
**holding level** (§7.3). Pipes come in two classes:

- **Direct pipes** (`stripe_direct`, `polar_usage`): there is no payer balance. Each window is one
  charge from the payer's saved method straight to the payee's own account at the holder, and the
  payee's balance *is* their Stripe (or Polar) balance — Ever **mirrors** it from the holder's
  balance API and never holds a cent of it. The payee sees **earned** (ticking), **charged so far**,
  **in your Stripe balance** (the mirror) and **next charge at …**; the payer sees **next charge: $X
  at hh:mm**. Ever's own ledger accounts in these pipes are the accrual record and Ever's fee revenue.
- **Balance pipes** (every prefunding or platform-held pipe; later): the payer has a **balance**
  — their own money, resting where the pipe puts it (their own cash balance on Ever's Stripe account,
  their own connected account or account at Moov; at Level 1, Ever's balance) — and the payee's balance is
  booked by Ever in the states below. Ever keeps the books and gives the instructions; at Level 0 it
  possesses nothing beyond its fee and minutes of transit, at Level 1 it holds.

In balance pipes:

- **Payer balance** — `available`: funded (or reserved, §6) money not yet drawn by flows. Derived
  from it: **runway**, the time until `available` reaches zero at the sum of the payer's active
  rates. `runway = available / Σ(active rates)`. Runway is the number payers watch.
- **Payee balance** — `available`: checkpointed money that is in the payee's own account and can be
  paid out now; `unsettled` ("arriving"): checkpointed money the settlement window has not yet moved
  from the payer's balance into the payee's account; `pending`: settled money the holder has not yet
  made final (a card-funded payment inside its hold, a bank debit still clearing — §6). Money enters
  `available` in one of two ledger states, **`final`** (the rail can no longer reverse it) or
  **`released_at_risk`** (released early under a trust tier; §5.1). Payees watch `available`, and the
  live accrual that is about to join it. Payouts draw settled money only.

A balance is a ledger account. Reading it is a sum; every cache of it is verified by `verify-ledger`.

### Currency
A `Currency` is an ISO 4217 code with an exponent table (`USD` 2, `JPY` 0, `KWD` 3) and an
**allow-list**: `USD` only; `EUR` and `GBP` are not accepted yet. A code
outside the allow-list is refused at the API; a stored code the build does not know is a row it
refuses to interpret, never a default (doc 05 §2).

### Funding
Money coming **from** a payer, `fnd_…`. Two kinds: a **charge** (Ever Pay pulls from a saved
funding source — card, bank debit) and a **deposit** (the payer pushes — bank transfer to the
instructions Ever Pay gives them, digital dollars sent to the destination shown). In a direct pipe a
funding is the window's charge on the payee's own account (a card **reserve** captured for what
accrued, or a bank debit); in a balance pipe it tops up the payer's balance. Fundings are created by
the **funding policy** or on demand. A funding has a `status` (`pending`, `succeeded`, `failed`,
`disputed`, `reversed`) and a **finality**: the instant after which the rail cannot take it back.

### Payout
Money leaving a payee's own account to a payout destination, `po_…`. In `stripe_direct` payouts are
the payee's own Stripe payout schedule (daily, weekly, monthly, or Stripe's Instant Payouts they
trigger themselves): Ever mirrors them and links to the payee's Stripe dashboard; it creates none, and
free payouts are Stripe's to give, not Ever's. In pipes with `payout_control: ever_triggered` (§7.5)
payouts are created by the **payout policy** or on demand ("Withdraw now"); a payout carries the
rail's cost when there is one (weekly standard payouts are free on hosted Ever rails; a daily
standard payout carries the rail's $0.25 + 0.25%; an instant payout 1%), always shown before it is
taken.

### Refund
Unspent payer balance returned to the payer, `rf_…` — on request, when a payer closes their account,
or automatically under a policy ("refund anything unspent at month end"). Goes back to the original
funding source wherever the rail requires it. Never touches a payee.

### Pool, relay, one-off payment, reversal — the composable primitives (doc 18)
Flows compose, because every account has a **net rate** (inflows minus outflows) and a balance that is
a function of time. A **pool** is a payee-side account whose members hold **shares**; a flow into it
is split among them at each checkpoint with the remainder on a designated member, so the legs always
sum exactly. A **relay** is an account that is payee and payer at once (an agency): its outflow is
funded by its inflow, the engine refuses an outflow that would exceed the inflow unless the relay has
its own funding, and the downstream booking never runs ahead of the upstream. A **one-off payment**
(bonus, expense, refund, adjustment) is a single entry at an instant, with no rate. A **reversal** is a
signed late entry for a dispute or return, dated when the money originally moved and recorded when it
came back; a balance's **final after** is the instant before which reversals are no longer expected.
A **schedule** declares segments in advance — starts at, steps, a rate change on a date, and *nothing
until* (a cliff: accrual books into `pending` and is released at the cliff). All of these are ledger
facts and free; a rail hop may become several transfers under one group.

### Mandate
A payer's standing permission, `mnd_…`: *who* may open flows against this payer without the payer
present, at *what maximum rate*, up to *how much per day or week*, *until when*. A platform opens
flows for its clients under a mandate; an AI agent's operator grants its agent a mandate. A flow that
would exceed its mandate is refused before it opens. Mandates are how "charge the payer every ten
minutes without asking" is lawful and bounded.

### Fee
Two kinds, both booked as their own ledger legs at every checkpoint:
- **Ever Pay's fee** — the price of the service: a **per-second amount on each flow**, by default
  0.5% of the rate, computed once when the flow opens and shown everywhere as an absolute figure —
  *"$0.000167 per second · $0.60 per hour on this flow"* for a $120/h flow — and **never as a
  percentage on any surface** (the Ever-wide rule: show value per second). In
  `stripe_direct` it rides on each charge as Stripe's application fee: per-second fee × seconds in
  the window. A platform may set a lower per-second fee for its users; the fee leg absorbs rounding
  dust so the payee never loses a cent to rounding (doc 05 §9).
- **Application fee** — what a platform account keeps on flows it opens for its users (a
  marketplace's cut, Ever Now's fee). Expressed as a per-second amount or a rate; shown the same way.

Rail costs (a card's `2.9% + $0.30`, a daily standard payout's `$0.25 + 0.25%`, an instant payout's
`1%`) are **not** fees in this sense: they are costs of the chosen funding or payout method, a
separate line at cost, paid by the party that chose the method (a platform may absorb them), and
booked as rail expenses. In `stripe_direct` Stripe's processing fee falls on the payee as the
merchant, as it does for any Stripe merchant; the pipe option `rail_cost_payer: payer` grosses the
charge up instead, with a note about card-surcharge rules.

---

## 3. Time sources — who says the clock is running

A flow is a statement that work is happening. Three ways to make that statement:

| `time_source` | How the flow runs | Who it suits |
|---|---|---|
| **`clock`** | Runs from `resume` until `pause` or `close`. Your app owns the timer. | Ever Now slots; a time tracker that calls `resume`/`pause` |
| **`heartbeat`** | Runs only while heartbeats arrive. Each heartbeat renews a **lease** (default 60 s). A missed lease pauses the flow *at the instant the lease expired*, not when Ever Pay noticed. | Anything that can crash: a desktop tracker, an agent, a browser tab. "I pause, the flow pauses" with no runaway meter. |
| **`reported`** | Does not run live. Your app posts worked intervals after the fact, within a reporting window. Accrual is applied retroactively. | Work-diary imports; employers paying from approved timesheets; migrating a marketplace's weekly timesheet cycle onto Ever Pay one step at a time |

`clock` and `heartbeat` flows carry the **guarantee** of §5 in full. `reported` flows cannot stop
work that already happened, so they run in **arrears**: a reported interval the payer has not funded
is booked as **owed**, visible to both parties, and becomes `available` to the payee only when
funding arrives (§5.3).

Every flow also has a **maximum continuous session** (default 24 hours): a `clock` flow nobody
paused is paused by Ever Pay at that mark and both parties are told. A forgotten timer is a product
bug every tracker has shipped; Ever Pay bounds the damage.

---

## 4. The flow lifecycle

```
                     starts_at reached
   open ──▶ scheduled ──────────────────▶ active ◀──────────────────┐
     │                                      │  ▲                    │
     │ (no starts_at)                 pause │  │ resume      heartbeat renews
     └──────────────────────────────────────┤  │
                                            ▼  │
                                          paused ─────────────────────────▶ closed
                                                   close · ends_at · cap · policy
```

- `scheduled` — exists, accrues nothing, waits for `starts_at`.
- `active` — accruing.
- `paused` — not accruing; keeps its history; may resume. The reason is recorded:
  `by_payer`, `by_payee`, `by_platform`, `lease_expired`, `underfunded`, `charge_failed`,
  `max_session`, `mandate_exceeded`, `scheduled`, `payee_unavailable`.
- `frozen` — a sanctions hit on either party: accrual continues as a memo so the
  record is complete, but **no money moves** — no charge, no settlement, no payout, no refund to the
  remitter — until the case is closed; both parties are told, and the case is logged for the holder's
  report.
- `closed` — final. The last checkpoint has been posted. A closed flow is never reopened; open a
  new one.

Every transition is one segment boundary, recorded with the **instant it took effect**, which can
be earlier than the instant Ever Pay processed it (a lease that expired at 10:00:00 while the worker
was down until 10:00:04 ends the segment at 10:00:00). That rule — *the ledger records when money
stopped, not when we found out* — is what keeps every number exact and every retry harmless.

---

## 5. The guarantee — and the five clocks

### 5.1 The guarantee, stated as an invariant
> For every payer, at every instant, the sum of all **prepaid-mode** accrual not yet funded is
> **zero**. Accrual a payer owes under an arrears or `reported` flow is booked as **owed**, never as
> anything the payee can spend (§5.3).

Ever Pay never advances money, never extends credit, never shows a payee a spendable number that a
declined card could take away. What that means depends on the pipe class:

- **In a direct pipe** (`stripe_direct`): ***every second is billed to the payer and lands in your
  own Stripe account***; a card block is authorized before it runs; if a charge fails the flow pauses
  at once. The payee's exposure is at most the current window — and nothing at all inside an
  authorized card block. From there the money is the payee's own Stripe balance under Stripe's
  ordinary rules for a merchant: the payee, not Ever, is the merchant of record, handles any dispute
  with the evidence Ever supplies (segments, heartbeats), and Ever carries no negative-balance
  liability. The words are "billed" and "lands", not "paid" or "have": a merchant's proceeds are
  subject to the merchant's own disputes, and the copy says so.
- **In a balance pipe** (later): a payee's `available` consists only of money the payer has
  already put in and the rail has delivered to the payee's account. When a payer's balance reaches
  zero, **every flow from that payer pauses at the exhaustion instant**, `t_exhaust = now + available
  / Σ rates`, which Ever Pay computes ahead of time and books exactly. The payee's app shows *"paused
  — payer out of funds"* the same second. The payer is warned long before, by their funding policy's
  `runway_min`. Money enters `available` in one of **two ledger states**:
  - **`final`** — the rail can no longer reverse it, or the scheme's reversal window has passed.
  - **`released_at_risk`** — released before finality under the pipe's `release_policy`
    (`tiered_at_risk`, the default: card-funded money after 7 days for a new payer, 2 days for an
    established one, on capture for a trusted one — doc 07 §3). Ever, or the platform that owns the
    pipe, underwrites it from a **loss reserve** sized on the volume released at risk, and **it is
    never clawed back from the payee**. Money releases at the *later* of the payer-tier and
    payee-tier instants. A bank-transfer prefund (US ACH credit) is `pending` for 5 banking days
    unless the payer's tier releases it earlier at risk; a bank debit becomes final when the rail
    reports it settled plus the scheme's reversal window. A pipe may choose `finality_wait` instead
    and release nothing early. The one exception to "never clawed back" is fraud by the payee
    themselves, under the payee terms (doc 07 §3.1).

In plain English it is the only thing an employee needs to trust: *what I see, I have.*

### 5.2 The five clocks
Five cadences, deliberately independent, each a parameter and none an assumption:

| Clock | What it does | Who sets it | Typical value |
|---|---|---|---|
| **Accrual** | Payee earns | Physics | Continuous; displayed per second |
| **Checkpoint** | Ever Pay's ledger books payer → payee | Ever Pay | On every state change; on demand; otherwise every `checkpoint_interval` (default one hour) |
| **Settlement** | The rail calls that move a window's checkpointed money: **1 + k calls per window** for a payer with k payees — one draw, capture or charge on the payer's side and one credit per payee. In `stripe_direct` the two collapse into one direct charge per payee on the payee's own account. In a balance pipe at **Level 0** the window's money lands in each payee's **own** account in the same window; at **Level 1** (flag) it rests in Ever's balance until the payout clock | Ever Pay, bounded by the rail's economics and request budget | Hourly card blocks; daily bank debits; hourly draws on a prefunded balance; see doc 06 §3 |
| **Funding** | The payer's card is authorized, or their balance is topped up | Payer's **funding policy**, bounded by the rail | Card: reserve the next hour; bank prefund: keep ≥ `runway_min` (default 8 h, and at least twice the slowest replenishment rail's settlement time); see doc 07 |
| **Payout** | The payee's money leaves their own account | The holder's own schedule (`rail_schedule`, the `stripe_direct` default) or the payee's **payout policy** run by Ever (`ever_triggered`), bounded by the rail | Daily · weekly (free on hosted Ever rails) · monthly; "instant" is a speed the payee asks for, not a schedule |

Users see three of them (accrual, funding, payout). Checkpoint and settlement are Ever Pay's
business, visible in statements and reconciliation and otherwise silent.

The example *charged every 10 minutes, paid every 12 hours* runs on `stripe_direct` as
a card **reserve** in hourly blocks (a card is never pulled more often than one block of at least an
hour, doc 07 §3) with the employee's own Stripe payout schedule, or, on a bank-prefunded balance
pipe, as a 10-minute settlement window with a `ever_triggered` payout `every: PT12H`. A freelance
marketplace might run `funding: daily bank transfer, runway_min: PT8H` and let each freelancer choose a
weekly payout or an instant one at 1%. On a rail that can itself stream (doc 06 §6), checkpoint,
settlement and payout collapse into the accrual clock and the pipe's rails carry the money
continuously.

### 5.3 Prepaid versus arrears
The guarantee holds when the payer funds **ahead** of the work — an authorized card block or
*prepaid runway*. Ever Pay also supports **arrears** funding ("charge once a day for yesterday"),
because trusted employers and migrating platforms want it, and `reported` flows always run that way.
In arrears, accrual the payer has not yet paid is shown to the payee as **owed**, in its own column,
never as `available`; a failed charge leaves it owed and pauses the flow. Arrears is a policy a payer
chooses and a payee can see; it is never the default, and the payee's app always states which mode a
flow is in.

### 5.4 Three words that are not the same
- **Settlement** — the rail calls for one payer and one window (§5.2): the money moves. In
  `stripe_direct`, the window's direct charge.
- **Finality** — the instant after which the rail can no longer reverse a funding: a card's dispute
  window closing, a bank debit's return window passing, an instant transfer's arrival.
- **Settled** (a balance or a flow field) — checkpointed: booked in Ever's ledger. A flow's
  `settled` is money the ledger has booked, whether or not the window that moves it has run.

---

## 6. Funding methods, reserves and finality — when money is really there

Money arrives on rails with different promises. A bank transfer the payer pushed cannot be recalled;
a card payment can be disputed for months; a bank debit can bounce for days. Ever Pay records each
funding's **finality** as the rail declares it. In `stripe_direct` the money lands in the payee's own
Stripe account and Stripe's ordinary merchant rules decide when the payee may pay it out; the last
column below applies to **balance pipes**, where Ever books the payee's `available`:

| Funding method | How runway is made real | Reversible? | Balance pipes: payee `available` after |
|---|---|---|---|
| **Bank transfer** pushed by the payer into their own balance at the holder (`prefund`) | The money is there before the work; the cheapest and strongest form | US ACH credit: the remitting bank may reverse within 5 banking days; instant rails (RTP, FedNow, SCT Inst, FPS): final on arrival | `pending` for 5 banking days on ACH credit, unless the payer's tier releases it earlier `released_at_risk`; at settlement on an instant rail |
| **Digital dollars** received | Same as a bank transfer | No | At settlement |
| **Card reserve** (`reserve`): Ever Pay *authorizes* the next block of runway (default one hour) on the saved card, captures exactly what accrued at the block's end, and authorizes the next block — the prepaid-telecom quota model | An authorization is the issuer's promise; it very rarely fails at capture | Yes, for months (disputes) | A **hold** set by the payer's trust tier (doc 07 §3): new payers 7 days, established payers 2 days, trusted payers on capture — released `released_at_risk`, underwritten from the loss reserve |
| **Bank debit** pulled from the payer (`charge`) | Slow (days) and reversible; in balance pipes used to *replenish* a prefunded balance, never as the runway itself; in `stripe_direct` the daily charge for yesterday's seconds | Yes: US ACH 60 days (consumer) / 2 banking days (business), SDD Core 8 weeks | When the rail reports it settled **plus** the scheme's reversal window |

Until then the money sits in the payee's `pending` balance — earned, visible, booked, not yet
withdrawable. This is the same ladder Ever Now uses for seller payouts, applied to the
payer side where the risk actually originates. Platforms that bring their own rails or own a pipe set
their own hold rules; they are carrying the risk.

---

## 7. Rails, holders and modes

### 7.1 Rail
A connector to the outside world: Stripe, Polar, a bank through a banking partner, a
digital-dollar network. A rail is a **plugin**. It declares its **economics per method** — minimum
amount and minimum draw, fixed and proportional cost, how fast it reaches finality, how many requests
per second it accepts, whether it can stream natively — and Ever Pay's policies read those numbers
instead of hard-coding any provider. There are **funding rails** (money in), **payout rails** (money
out), **party-account rails** (a provider that keeps an account per party, which every Level 0 pipe
needs) and the rare **streaming rails** that do both continuously.

### 7.2 Holder
The licensed institution at which money physically sits while a flow runs. Today that is
**Stripe**: Ever Pay is a Stripe Connect platform; a payee's own position is their Stripe account; in
`stripe_direct` the payer's money goes straight there and nothing sits at Stripe in Ever's name but
Ever's fee; in a prefunding pipe the payer's balance is their own cash balance on Ever's Stripe
account or their own connected account. Later rungs add a licensed partner or Ever's own
authorisation and accounts (doc 11 §9). The ledger is the same at every rung; only the institution
behind the rail accounts changes.

### 7.3 Holding level — where the money between the cadences rests
| Level | Who holds the money between the payer's and the payee's cadences | Licences | Default? |
|---|---|---|---|
| **0 — party-held** | **The parties, at the holder.** The payee's money is always in the payee's **own** account at the holder, released by the holder's own payout schedule or by an Ever-triggered payout (§7.5). The payer's side depends on the pipe's funding shape (§7.4): nothing stored (`stripe_direct`, a card reserve, arrears), the payer's own cash balance on Ever's Stripe account (drawn once per window, minutes of transit through Ever's platform balance), or the payer's own connected account or account at Moov. Ever's balance holds only its own fee and, in prefunding pipes, those minutes of transit. The example *"every 10 min → every 12 h"* works unchanged | **Designed to need none of Ever's own** — Stripe's licence covers the funds; Ever is a Connect platform. `stripe_direct` is the lowest-scrutiny pattern (Standard accounts, direct charges, application fees) and is expected to need no restricted-business approval; prefunding and Ever-triggered-payout pipes each print their own note and are confirmed by Stripe's approval of that funds flow and a legal review | **Yes** — hosted launch and self-host |
| **1 — platform-held** (`holding=platform`) | **Ever**, in its own balance at the holder; payees are paid from what Ever holds; payers may prepay Ever ("my Ever balance") | The activity state money-transmitter licences cover; enabled when a legal review and, where needed, the licences say so (doc 11 §1) | No — flag, off |
| **2 — own accounts** (`holding=own`) | Ever, in its own safeguarded bank accounts (interest, pooled treasury, Global Payouts) | FinCEN MSB + state MTLs; EU/UK EMI (doc 11 §9) | No — a later rung |

The level is set per deployment (`EVER_PAY_HOLDING=party|platform|own`) and may be narrowed per
account and per pipe; Level 1 and 2 print who the holder is at boot. All levels run on the same
ledger, engine and rails; the difference is which asset backs each liability and when the payee
credit happens (doc 05 §1.1, doc 06 §5.1). Beside the level, a few **feature flags** gate the other
licence-shaped behaviours (doc 11 §1.1): prepaying Ever, W-2 payroll, digital-dollar custody. A pipe
lists the flags it needs in `flags_required[]`.

### 7.4 Pipe — the configured path a flow runs through
A **flow** is the money: rate × time, payer → payee. A **pipe** (`pipe_…`) is the configured path
that money takes: how the payer's side is funded and where it rests, which rails carry it, at which
holding level, who releases the payee's payouts, and what each of those settings implies legally.
Pipes are **configuration rows registered by plugins**; every account has a **default pipe**, a flow
may name its own, and many flows share one pipe. **Every shape below is supported in the design, and
each customer and each flow chooses**; the first version ships `stripe_direct`, and every other pipe
is documented, flagged and built later.

| Field | Values | Meaning |
|---|---|---|
| `name` | text | e.g. `stripe_direct`, `hosted-prefund-usd` |
| `holding_level` | `party` · `platform` · `own` | Level 0 / 1 / 2 (§7.3) |
| `funding_shape` | `stripe_direct` · `polar_usage` · `stripe_cash_balance` · `stripe_card_reserve` · `stripe_connected_payer_debit` · `moov_wallet` · `arrears_destination_charge` · `platform_prepay` · `own_account` · `digital_dollar` · others a plugin registers | How the payer's money is made real and where it rests before each settlement (table below) |
| `funding_rail`, `payout_rail` | rail ids | e.g. `stripe`, `polar`, `moov`, `usdc` |
| `funding_modes` | `reserve` · `charge` · `prefund` · `arrears` · `manual` | Which funding-policy modes (doc 07 §1) the pipe allows; `stripe_direct`: `reserve` for cards, `charge` per window for bank debits |
| `rail_cost_payer` | `payee` (default in `stripe_direct`) · `payer` · `platform` | Who bears the rail's processing cost; `payer` grosses the charge up, with a note about card-surcharge rules |
| `payout_control` | `rail_schedule` · `ever_triggered` | Who releases the payee's money from their own account (§7.5) |
| `fx_point` | `transfer` · `payout` | Where a currency conversion happens: once per settlement window on the transfer, with the rail's locked quote (Level 0), or at payout (Level 1 only) |
| `release_policy` | `tiered_at_risk` (default) · `finality_wait` | In balance pipes, when card-funded money becomes `available` (§5.1); not used by direct pipes, where the holder's merchant rules apply |
| `cooling_hours` | 72 · 48 · 24 by payee tier | New-destination cooling before an instant payout, in `ever_triggered` pipes |
| `free_payout_schedule` | `P1W` on hosted Ever rails | In `ever_triggered` pipes, the free standard-payout cadence; daily carries the rail's $0.25 + 0.25%, shown per payout; instant 1%. In `rail_schedule` pipes payouts are the holder's and so is their price |
| `compliance_notes[]` | generated from the settings | A plain-English note for every setting that implies possession, direction of funds, a licence, tax or consumer-law exposure; shown to the account owner when the pipe is chosen and printed at boot |
| `flags_required[]` | deployment flags | Flags that must be on for the pipe to activate (`EVER_PAY_HOLDING=platform`, `EVER_PAY_PREPAY_TO_EVER`, `EVER_PAY_DIGITAL_DOLLAR_CUSTODY`, …); none for `stripe_direct` |

**Funding shapes**, with where the payer's money rests and the note each prints:

| `funding_shape` | Where the payer's money rests before settlement | Level · when | Compliance note (plain English) |
|---|---|---|---|
| **`stripe_direct`** — *the MVP pipe: the payee is the merchant* | Nowhere. The payee connects a Stripe **Standard** account (their own Stripe customer relationship, dashboard, payout schedule, Instant Payouts, dispute handling and 1099-K treatment); the payer saves a card or US bank account once as a customer on Ever's Stripe account; Ever shares the method with the payee's account and creates **direct charges on the payee's account** — a card authorized per block and captured for what accrued, a bank debit per window. Ever's fee is the application fee on each charge | 0 · **built first** | *"You are paid as a Stripe merchant: each charge lands in your own Stripe account and Stripe's normal rules on payouts, disputes and tax forms apply. Ever counts the seconds and takes its fee from each charge; it never holds your money."* Payer: *"Your card is authorized for the next block before it runs and charged for exactly the seconds that ran; a bank account is debited once a day and may be returned within 60 days."* |
| **`polar_usage`** — software, API and agent payees only | Nowhere. The payee is a Polar seller (an organization selling software or digital content); Ever feeds Polar's usage meter with the seconds per window; Polar, as merchant of record, bills the payer on Polar's billing cycle and pays the seller on Polar's terms. Polar's acceptable-use policy (effective 2026-10-01) prohibits "Human services", so human contractor time — Ever Now included — stays on `stripe_direct` | 0 · next | *"Polar is the merchant of record: it bills the payer on its own billing cycle and pays you on its own terms — you withdraw manually, settlement is delayed 7 days and Polar may hold a reserve for up to 120 days — so the money moves on Polar's cycle, not Ever's. This pipe is for software and digital products, not for human services."* |
| `stripe_cash_balance` | A customer cash balance in the payer's name on Ever's Stripe account; the payer prepays by bank transfer; Ever draws once per window and transfers to each payee; applied only to future payments; auto-returned if unused | 0 · later | *"Between your top-up and each settlement your money rests in a customer balance on Ever's Stripe account. It is applied only to future payments and returned if unused. In some places this is treated as money transmission; Stripe's approval of this funds flow and a legal review cover it."* |
| `stripe_card_reserve` | Nowhere: the next block is authorized on the payer's card and captured for what accrued; used by balance pipes that want a card start without a Standard account on the payee side | 0 · later | *"Nothing is stored anywhere; your card is authorized for the next block and charged for what ran."* |
| `stripe_connected_payer_debit` | The payer's own connected account; Ever debits it each window with an account debit (~1.4%) and transfers to the payee | 0 · later | *"Your money stays in your own account at Stripe; each settlement Ever instructs a debit from it to the payee."* |
| `moov_wallet` | The payer's own account at Moov; an account-to-account transfer at Moov to the payee's account, no platform transit | 0 · later | *"Your money sits in your own account at Moov, which is pooled at Moov's partner banks and not FDIC-insured to you; Ever moves it to the payee's account at Moov each settlement."* |
| `arrears_destination_charge` | Nowhere: a destination charge on behalf of the payee, charged after the work | 0 · later | *"Nothing is paid ahead; the payee sees what you owe until each charge lands."* |
| `platform_prepay` | Ever's own balance at the holder ("my Ever balance") | 1 · flag | *"Ever holds your prepayment. In most places that is money transmission and needs Ever to be licensed; this pipe is off until it is."* |
| `own_account` | Ever's own safeguarded bank account | 2 · flag | *"Ever holds your money in its own safeguarded account under its own licence."* |
| `digital_dollar` | The payer's own digital-dollar balance, streaming out under the payer's own signature | 0 (Tier 5) · later | *"Your digital dollars stay under your own control until each payment; converting them to bank money is a licensed activity wherever it happens."* |

The default hosted pipe is `stripe_direct`: `holding_level: party`, `funding_rail:
stripe`, `funding_modes: [reserve, charge]`, `rail_cost_payer: payee`, `payout_control:
rail_schedule`, `fx_point: transfer`, USD only, `flags_required: []`.

### 7.5 Payout control — who releases the payee's money
| `payout_control` | What happens | What it enables | Note shown |
|---|---|---|---|
| **`rail_schedule`** (default; the only option on Standard accounts) | The payee's own account runs the holder's own payout schedule — daily, weekly or monthly — and the payee may ask the holder for an instant payout themselves. Nothing is held back; Ever never touches release and only mirrors what the holder reports | Nothing of Ever's: the holder's cadences and the holder's prices | *"Your payouts are run by Stripe on the schedule you set in your Stripe dashboard."* |
| **`ever_triggered`** (balance pipes, later) | The payee's connected account is set to manual payouts and Ever's `payout-schedule` plugin creates each payout | A 12-hour cadence, a time of day, `min_amount`, `hold_back`, pending holds, new-destination cooling, reserves and cliffs — every control that needs money to stay in the account until Ever says so | *"Ever directs release from your account."* |

### 7.6 Modes of running Ever Pay
| Mode | Who runs the software | Whose rail accounts | Holding levels available |
|---|---|---|---|
| **Hosted, Ever rails** — `pay-app.ever.co` | Ever | Ever's (Stripe Connect platform) | Level 0 (default, `stripe_direct`); Level 1 when flagged on |
| **Hosted, bring-your-own rails** | Ever | Yours (your Stripe or other processor keys) | Level 0 on your rails; Level 1 in *your* balance if you flag it (you are the holder) |
| **Self-hosted** | You, `docker compose up` | Yours | Level 0 default; Level 1/2 by flag — the operator is the one holding |
| **Embedded** | Your Rust service, as a library | Yours | all, your choice |

"**Direct**" — *money flies from one party to the other* — is what `stripe_direct` does
on Ever's own Connect platform and what Level 0 does on an integrator's own rails: Ever Pay
orchestrates and keeps the books, and funds move inside the provider from the payer straight into
the payee's own account at each settlement, with no Ever balance in between.

---

## 8. Events, live data and the developer surface

- **Events** — every fact Ever Pay records is an event (`flow.opened`, `flow.paused`,
  `flow.checkpointed`, `funding.succeeded`, `payout.paid`, `payer.runway_low`, …), published from
  a transactional outbox *after* it is committed, never before.
- **Webhooks** — events delivered to your endpoint, signed, retried for days, replayable.
- **Live stream** — Server-Sent Events carrying state changes for a flow, payer or payee; the
  client ticks accrual locally between messages. **Money never moves over the live stream**; every
  money action is an idempotent HTTPS request.
- **Test mode and test clocks** — a test account whose time you can **advance**: open a flow,
  advance eight hours, watch the checkpoints, the funding and the payout happen. Streams are about
  time, so the sandbox must be able to fast-forward it.
- **SDKs, CLI, MCP** — one OpenAPI contract generates the TypeScript, Python, Go and Rust clients;
  the CLI tails events and triggers them; the MCP server exposes the same actions as tools so an AI
  agent opens, pauses and funds flows with the same vocabulary a developer uses.

---

## 9. Glossary (alphabetical, one line each)

| Term | One line |
|---|---|
| Account | Your Ever Pay tenancy; test and live modes |
| Accrual | Money a flow has earned so far; computed, exact, never stored |
| Agent (sub-payee) | An operator-owned AI agent registered under a payee with its own key, caps and flows; its money accrues to the operator's balance and it never has a payout destination — the agent is never the payee (doc 13 §3) |
| Application fee | A platform account's cut of flows it opens; in `stripe_direct`, Stripe's application fee on each charge carries Ever's fee and the platform's |
| Arrears | Funding mode where the payer pays after the work; unpaid accrual is *owed*, never *available* |
| Available | Balance that can be spent (payer) or paid out (payee) now; in a direct pipe, the mirror of the payee's own balance at the holder |
| Balance | A ledger account's sum, per party per currency |
| Balance pipe | A pipe in which the payer prefunds a balance Ever books against (their own cash balance, connected account or account at Moov; Ever's balance at Level 1); later |
| Cap | A flow's maximum total; the flow closes itself at that instant |
| Charge | A funding Ever Pay pulled from a saved source (card, bank debit) |
| Checkpoint | A ledger entry booking accrued money from payer to payee; free, internal |
| Compliance note | The plain-English sentence a pipe prints for every setting that implies possession, direction of funds, a licence, tax or consumer-law exposure |
| Deposit | A funding the payer pushed (bank transfer, digital dollars) |
| Digital dollar | A dollar-denominated stablecoin on a fast rail; a rail plugin, never a product concept |
| Direct pipe | A pipe with no payer balance: each window is one charge from the payer's saved method straight to the payee's own account at the holder (`stripe_direct`, `polar_usage`) |
| Earned | What a payee's screen calls accrual: everything the flow has produced so far, booked or not |
| Final | A ledger state of payee money: the rail can no longer reverse it, or its reversal window has passed |
| Final after | The instant before which reversals are no longer expected on a balance |
| Finality | The instant after which a rail cannot reverse a funding |
| Flag | A deployment setting that turns on a licence-shaped behaviour (platform holding, prepaying Ever, W-2 payroll, own accounts, digital-dollar custody); all off by default; a pipe lists the flags it needs |
| Flow | A stream of money from a payer to a payee at a rate, through a pipe |
| Funding | Money from a payer: in a direct pipe the window's charge, in a balance pipe a top-up of the payer's balance |
| Funding policy | The rule that keeps a payer funded (card reserve, charge per window, prepaid runway, arrears, manual) |
| Funding shape | A pipe's answer to where the payer's money rests before each settlement (`stripe_direct`, `stripe_cash_balance`, `moov_wallet`, …) |
| Funding source | A payer's saved means of paying (card, debit mandate, transfer instructions) |
| Heartbeat | A lease renewal; a flow with `time_source: heartbeat` pauses when the lease expires |
| Holder | The licensed institution at which funds physically sit (Stripe today) |
| Holding level | Where the money between the two cadences rests: **0 party-held** (the parties' own accounts at the holder; default; designed to need no Ever licence), **1 platform-held** (Ever's balance at the holder; flag), **2 own accounts** (Ever's bank accounts; later rung) |
| Ledger | Append-only, double-entry, hash-chained record of every checkpoint, funding, payout, fee |
| Mandate | A payer's bounded standing permission for flows to be opened without them present |
| Mode | Test or live |
| Name check | The provider's Verification of Payee (EU) or Confirmation of Payee (UK) result for a payout destination — `match`, `close_match`, `no_match`, `not_possible` — stored on the destination and gating payouts; the account-holder name is part of the payee credential in Europe (doc 06 §1.1a) |
| Net rate | An account's inflows minus outflows; a balance changes at the net rate between checkpoints |
| Nothing until | A schedule's cliff: accrual books into `pending` and is released at the instant named |
| Onboarding | The payee's identity verification, run by the rail (in `stripe_direct`, Stripe's hosted onboarding of a Standard account) |
| One-off payment | A single entry at an instant with no rate: bonus, expense, refund, adjustment |
| Owed | Accrual in arrears mode not yet funded by the payer |
| Payee | The party that earns |
| Payer | The party that pays |
| Payout | Money out of a payee's own account to a destination; the holder's own payout in a `rail_schedule` pipe, Ever-created in a `ever_triggered` one |
| Payout control | A pipe's answer to who releases the payee's money: `rail_schedule` (the holder's own schedule; nothing held back) or `ever_triggered` (manual payouts the `payout-schedule` plugin creates; "Ever directs release from your account") |
| Payout destination | A payee's bank account, card, account at another payment provider, or digital-dollar account |
| Payout policy | The rule for when and how a payee is paid out, in `ever_triggered` pipes |
| Pending | Earned, booked and settled, but not yet final |
| Pipe | The configured path a flow's money runs through: funding shape, rails, holding level, payout control, FX point, release policy and the compliance notes those settings imply; `pipe_…`; registered by plugins, chosen per account and per flow |
| Platform account | An account integrating Ever Pay for its own users |
| Pool | A payee-side account whose members hold shares; inflows are split exactly with a remaining member |
| Rail | A plugin connecting Ever Pay to a payment provider or network |
| Rate | Money per unit of time |
| Receipt | An Ever-signed statement per checkpoint (flow, through, gross, net, attestation hash) in the MPP `Payment-Receipt` shape; verifiable offline against Ever's JWKS (doc 08 §2) |
| Refund | Unspent payer balance returned to the payer |
| Relay | An account that is payee and payer at once; its outflow is funded by its inflow |
| Released at risk | A ledger state of payee money released to `available` before finality under a trust tier; underwritten by Ever or the platform from the loss reserve; never clawed back from the payee |
| Reserve | A card authorization for the next block of runway; captured for what actually accrued |
| Reversal | A signed late entry for a dispute or return, dated when the money moved, recorded when it came back |
| Runway | How long a payer's available balance lasts at their current total rate (balance pipes) |
| Schedule | Segments declared in advance: starts at, steps, rate changes on dates, nothing until |
| Segment | A span of a flow at one rate in one state; the unit of accrual |
| Self-billing invoice | The payee statement issued per payout under a self-billing clause, numbered sequentially and immutable once numbered — the payee's invoice to the payer without the payee writing one (doc 05 §8) |
| Settled | Checkpointed: booked in Ever's ledger (a flow field and a balance) |
| Settlement | The rail calls that move one payer's window of checkpointed money (1 + k per window; one direct charge per payee in `stripe_direct`); a rail event, not a user one |
| Shares | A pool member's weight in the split |
| Statement | A periodic report of a party's flows, checkpoints, fundings and payouts |
| Streaming rail | A rail that can move money continuously by itself |
| Test clock | A sandbox control that advances time |
| Time source | `clock`, `heartbeat` or `reported` — who says the flow is running |
| Underfunded | The payer's balance reached zero (or a charge failed); what follows is the funding policy's `on_underfunded` rule: `pause` (default), `owe` or `close` |
| Unsettled | Checkpointed money the settlement window has not yet moved into the payee's own account; shown as "arriving" |
| Withholding | Tax held back from a payee's share on a filer's behalf (US backup withholding 24%) by the rail's settlement split into the filer's withholding account; by default Ever *pauses* settlement instead (doc 07 §2.2) |
