# 00 — Vision: Ever Pay, the streaming-money engine

---

## 1. The idea

Work billed at $120 an hour is worth $2 a minute, about $0.033 a second. Fourteen minutes and
thirty-two seconds of work are paid as exactly that; when the work pauses, the payment pauses; when
it resumes, the payment resumes.

**Ever Pay is open-source infrastructure that lets any product pay anyone continuously for time —
accruing to the second, charging the payer and paying the payee on independent cadences, with no
knowledge of blockchains required by anyone.** It is a framework (Rust crates) and a platform (API,
dashboards, SDKs, MCP, a hosted service at `pay-app.ever.co`), Apache-2.0, built so that Ever Now, Ever
Ops and Ever One run their money on it, and so that any marketplace or platform can use it.

---

## 2. The approach: accrue continuously, settle in batches

Two ideas sit under the engine: *balance is a function of time, computed on read*; and *when the
payer runs dry, record what is owed rather than liquidate anyone*. Everything around them is
fiat-first: a stable unit of account, no wallets, gas or wrapping, fees billed to the party with the
money, a fiat exit, a tax and payroll story, and employer accounting.

The money itself moves in batches, because card and bank rails carry fixed per-transaction fees,
because US payroll tax treats on-demand wages as constructively received (daily deposits under
current law), and because the regulatory safe harbour for earned wage access requires the real wage
payment to happen on the normal payday. Money does not need to move per second: *the stream is a
ledger feature; the money batches.*

**What Ever Pay is built to be**: a fiat-first, provider-neutral, open-source engine that makes
continuous accrual the primitive, exposes it through a complete developer API, keeps the payer and
payee cadences independent and rail-aware — the money between the two cadences resting in the
parties' own accounts at the holder by default (holding Level 0), in the operator's only behind a
flag (Level 1) — and treats digital dollars as one more rail.

**The first version, in one paragraph.** Ever Pay v1 connects parties who already pay each other
through Stripe (and, next, Polar — for software, API and agent payees only, since Polar's terms
exclude human services) and changes nothing about *how* the money moves — it only counts the seconds
and turns them into charges. The payee connects their own Stripe account (a Standard account,
through Stripe's hosted onboarding; they stay Stripe's direct customer with their own dashboard,
payout schedule, dispute handling and tax forms). The payer saves a card or a US bank account once.
For every flow, Ever creates ordinary charges on the payee's own Stripe account for the seconds that
ran — a card authorized for the next hour and billed for exactly what accrued, a bank account
debited once a day — with Ever's per-second fee riding on each charge as Stripe's application fee.
Every second is billed to the payer and lands in the payee's own Stripe balance, and Stripe pays it
out on the payee's own schedule; Ever never holds a cent, never touches a payout, and to Stripe
looks like a plain Connect platform with Standard accounts and direct charges. That is the
**`stripe_direct` pipe** (doc 02 §7.4). Every other shape in these documents — prefunded balances
with runway, Ever-triggered payouts, balances at a second processor, platform-held money, digital
dollars — stays in the design as a later pipe, documented and flagged.

---

## 3. What Ever Pay is, and is not

| Ever Pay is | Ever Pay is not |
|---|---|
| The **engine**: exact per-second accrual, checkpoints, runway, mandates (doc 04) | A wallet people spend from |
| The **ledger of record** for every flow, funding, payout and fee; the orchestrator of both cadences, with the money between them in the parties' own accounts by default and in Ever's only by flag (docs 02, 05) | A bank, an e-money issuer or a money transmitter; the flags that would make it one stay off until a legal review and the licences allow (doc 11) |
| A **rail-neutral orchestration layer**: Stripe today, other processors and digital dollars as plugins (doc 06) | A payroll provider that computes and deposits taxes |
| **Policies** for how payers fund and payees are paid (doc 07) | A lender: it never advances a cent |
| A **developer surface**: API, SDKs, webhooks, live stream, test clocks, MCP (doc 08) | A consumer app marketed as "get paid every second" |
| **Dashboards and embeddable widgets** for payers, payees and developers (doc 10) | A blockchain product; a token |
| Apache-2.0, self-hostable, embeddable | Something only Ever can run |

---

## 4. Who it is for, in order

1. **Ever products.** Ever Now (time slots settle through flows, built once instead of per
   product), Ever Ops (metered working hours of operated agents and humans), Ever One (compute billed
   per second). Ever Pay is the shared money layer of the Ever family: its *time rails*.
2. **Employers and clients paying contractors** — the simplest legal structure and the clearest
   value: "what you see, you have"; pay as the work happens; no weekly invoice cycle.
3. **Platforms and marketplaces** (freelance marketplaces, agencies, staffing, creator platforms)
   that want to offer their users live earnings and pick their own payout cadence — in "direct" mode
   on their own rails, with Ever Pay as the engine and ledger.
4. **AI agents and APIs** — paying for an API, a model or a machine by the second under a bounded
   mandate; receiving payment as a worker would.
5. **Employees (W-2)** — through a licensed payroll partner, once the contractor product is proven.

---

## 5. Positioning and the family

Ever Pay is the part of Ever that moves the
money the time is worth, continuously. Inside the family it is the **commerce substrate**: Ever Now
remains the market and the price-discovery layer (the thing that decides *the number*); Ever Ops and
Ever One meter and run the work; Ever Pay settles it. The planned **$EVER** currency ("a currency, not
a casino", Solana, buy-for-use and earn-by-contributing only) is, from Ever Pay's point of view, a
future **rail plugin** — a digital-dollar-class destination and funding source — not a dependency and
not a change to the engine (doc 13 §5).

---

## 6. Principles that do not move

1. **Accrue continuously, settle periodically; every interval is a parameter.**
2. **Never advance money.** A payee's available balance is the payer's money that has arrived in the
   payee's own account — final, or released early at Ever's or the platform's risk and never clawed
   back from the payee (doc 02 §5.1). In the first pipe it is simply the payee's own Stripe balance.
   This is the product and the regulatory posture in one sentence.
3. **Launch without licences; keep the licence-shaped features as flags.** At the default holding
   level every balance is a party's own account at the holder and Ever orchestrates both cadences
   while possessing nothing but its own fee — the design intent is no licence of Ever's own, and the
   first pipe (`stripe_direct`: the payee is the merchant, Ever charges on their account) is the
   lightest shape Stripe offers. Each later pipe names what its shape implies in a plain-English
   note; Stripe's approval of that funds flow and a legal review confirm the posture. Ever holding
   the money itself, payers prepaying Ever, W-2 payroll, Ever's own accounts and digital-dollar
   custody exist as flags, off until that review and the licences allow them.
4. **Plain English.** No crypto vocabulary on any surface. A rail is a rail.
5. **Everything a decision could change is a plugin**; the arithmetic and the ledger's guarantees
   are not decisions.
6. **Exact arithmetic**; `f64` never touches money; the ledger is append-only and hash-chained.
7. **A complete developer experience**, for people and for agents, from the first release.
8. **Honesty in the artefact**: documentation describes what exists; ambition is marked as future.
