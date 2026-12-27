---
title: Concepts
description: Payers, payees, flows and pipes; accrual, checkpoints and charges; the five clocks; and the guarantee.
---

# Concepts

## The model in one paragraph

A **payer** saves a way to pay once — a card or a US bank account. A **payee** connects their own
Stripe account. A **flow** is opened from that payer to that payee at a **rate** — money per unit of
time — through a **pipe**, the configured path the money takes. While the flow is active, money
**accrues** to the payee continuously and exactly; the payee watches it tick up by the second. Ever
Pay **checkpoints** each flow, booking what accrued in a double-entry ledger, and turns the seconds
that ran into ordinary **charges** on the payee's own account: a card is authorized for the next
block of time *before* it runs and captured for exactly what accrued; a bank account is debited once
per window. The payee's own Stripe payout schedule sends the money to their bank.

## Flow and pipe

| | Flow | Pipe |
|---|---|---|
| What it is | The money: a rate times time, payer → payee | The plumbing: the path a flow's money takes |
| Lives | From open to close; can pause and resume | A configuration row; many flows share one |
| You choose | Payer, payee, rate, cap, start and end, time source | Funding shape, rails, holding level, who pays the provider's fee, who releases payouts |
| Changes | Pause, resume, rate, heartbeat, close | Apply to flows opened afterwards |

Every pipe prints a plain-English **compliance note** for each of its settings, and a pipe whose
settings need a deployment flag that is off is refused. The default pipe is **`stripe_direct`**: the
payee is the merchant on their own Stripe account. See [Pipes](./pipes.md) for every setting.

## The objects

- **Payer** (`pyr_`): who pays. Saves payment methods (`pm_`) through a hosted page; Ever never sees
  a card number.
- **Payee** (`pye_`): who is paid. `standing` says whether they can receive (`can_receive`,
  `needs_connect`, `needs_attention`, `restricted`).
- **Flow** (`flow_`): `scheduled` → `active` ⇄ `paused` → `closed` (and `frozen` on a compliance
  hold). A paused flow carries `paused_reason` (`requested`, `charge_failed`, `lease_expired`,
  `cap_reached`, `payee_unavailable`, …).
- **Segment**: a stretch of a flow at one rate. Changing the rate or pausing starts a new one.
- **Checkpoint** (`chk_`): what a flow accrued between two instants, booked to the ledger with its
  gross, each fee leg and the net.
- **Charge** (`chg_`): every `authorize`, `capture`, `charge` and `refund` Ever instructed, with the
  application fee it carried.
- **Reservation** (`rsv_`): an authorization of a block of time on a card.
- **Mandate** (`mnd_`) and **approval** (`apr_`): bounded standing permission over a payer's money,
  for platforms and agents ([Mandates and agents](./mandates-and-agents.md)).
- **Event** (`evt_`): a fact that already happened (`flow.paused`, `charge.captured`).

## Time sources

`time_source` says who decides the clock is running:

- `{"kind":"clock"}` — wall-clock time (the default): a contract, a subscription, a booked slot.
- `{"kind":"heartbeat","lease":"PT60S"}` — the flow runs while your app keeps sending heartbeats; if
  they stop for longer than the lease (15 seconds to one hour), the flow pauses by itself at the
  lease's end. A desktop timer, a live session, a running job.

## The five clocks

Five cadences, independent, each a parameter:

| Clock | What it does | Who sets it | On `stripe_direct` |
|---|---|---|---|
| **Accrual** | The payee earns | Physics | Continuous; shown per second |
| **Checkpoint** | The ledger books payer → payee | Ever Pay | On every state change, and on demand |
| **Settlement** | The rail calls that move a window's money | Ever Pay, bounded by the rail | One capture per card block; one debit per bank window |
| **Funding** | The payer's card is authorized for what comes next | The payer's funding policy, bounded by the rail | A card block is authorized before it runs (at least one hour, sized so a capture is worth its fee) |
| **Payout** | The payee's money leaves their own account | The payee's own provider schedule | Daily, weekly or monthly, as the payee set it at Stripe |

Payers and payees see three of them (accrual, funding, payout). Checkpoints and settlement are Ever
Pay's business, visible in statements and receipts.

## The guarantee

> **Nobody is paid before a payer has paid, and nobody is shown money a payer has not paid or
> committed.**

On `stripe_direct`, **every second is billed to the payer and lands in your own Stripe account**. A
card block is authorized before it runs; if a charge fails, every flow it funds pauses at once and
the payer is told what fixes it. The payee's exposure is at most the current bank window, and
nothing inside an authorized card block. From there the money is the payee's own Stripe balance
under Stripe's ordinary rules for a merchant: the payee is the merchant of record and handles any
dispute, with the evidence Ever supplies.

Ever Pay **never advances money**: there is no setting, flag or plan that pays a payee before the
payer's money arrived.

## Fees

Ever's fee is an amount **per second** of a flow, shown as `per_second` and `per_hour` — never a
percentage. On a direct pipe it is collected as the provider's application fee on each charge. A
platform's own fee is a second rate (`fees.application`), and a fee the payer pays on top is a third
(`fees.surcharge`). The provider's processing fee is a separate line (`fees.rail`) quoted per event
with who pays it. `POST /v1/flows/quote` shows all of it before anything opens.

## Exact arithmetic

Money is integers: minor units in storage, **nanominor** (a billionth of a cent) in the engine,
rates as exact fractions (`rate_exact: {num, den}`, nanominor per nanosecond). The ticker in your
browser runs the same formula on the same integers, so the number a payee watches and the number
the ledger books never disagree beyond the displayed rounding — which is always **down**.
