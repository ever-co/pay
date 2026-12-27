# Feature Specification: 013 — The `polar_usage` pipe

**Feature Branch**: `013-polar-usage-pipe` · **Status**: built

**Input**: `docs/08` §2 and §12 (the pipe), `docs/13` §7 (shape E), `docs/11` §0–§1; Polar's Terms
(2026-03-25) and Acceptable Use Policy (2026-10-01).

## Scope
The second direct pipe. The **payee is a Polar seller**: Polar is the merchant of record for the
payee's software or digital service; Ever Pay feeds Polar's usage meter with the seconds each flow
accrues; Polar bills the payer on **Polar's** billing cycle, handles sales tax, refunds and
chargebacks as the seller of record, and pays the seller when the seller withdraws. Ever holds nothing
and takes no fee from the money that moves through Polar; its regulatory role is nil (usage events
are data processing — PSRs 2(j)).

**Software and digital services only.** Polar's AUP prohibits "Human services" and selling others'
services against upfront payment, and its Terms define the Product as software or digital content.
The pipe is therefore for **Ever One compute, Ever Ops agents,
APIs and hosted services billed by the second — never Ever Now's human time or a freelancer's
hours** — and is enabled per payee only when the payee's Polar product type is software/digital
(`payee.kind != human`), unless Polar approves a services category in writing.

## Stories
1. **A payee connects their Polar organisation** (OAuth; the organisation id is all Ever stores) and
   maps a flow's rate to a Polar metered price on a subscription product.
2. **A payer subscribes through Polar's checkout**; the pipe records the Polar customer id; the flow
   opens; Ever sends usage events (seconds, with the flow and checkpoint ids as the event's idempotent
   key) at every checkpoint.
3. **Polar bills at cycle end**; `order.paid` and the usage-billed webhooks are mirrored read-only as
   *charged so far*; the payee's Polar balance is mirrored as *in your Polar balance*; payouts are the
   payee's own at Polar (manual withdrawal, a 7-day settlement delay for organisations created on or
   after 2026-05-12, reserves of up to 120 days in high-risk cases, $10 minimum, $2 per active month
   plus 0.25% + $0.25 per payout — Polar's published terms).
4. **The pipe's note** on every surface: *"Your client buys from Polar, which resells your software or
   digital service and handles taxes, refunds and chargebacks. Ever Pay only measures usage and reports
   it to Polar; it never holds money. Polar bills your client on its billing cycle and pays you when you
   withdraw, after Polar's settlement delay and any reserve. This pipe is for software and digital
   services; Polar does not allow human services."*

## Functional Requirements
- FR-130 `rail-polar` implementing `MerchantPayeeRail` (connect/OAuth, balance mirror) with the
  usage-meter extension in place of direct charges (product/price mapping, usage event ingestion with
  idempotent keys, order and payout webhooks) — the extension is `UsageMeterRail`.
- FR-131 The `polar_usage` funding shape registered in the pipe registry with its notes
  (`holding_level: party`, `funding_rail: polar`, `payout_rail: polar`, `funding_modes: [charge]`
  — Polar's cycle is the window —, `payout_control: rail_schedule`, `flags_required: []`); enabled per
  payee only for software/digital products; blocked for `payee.kind = human`.
- FR-132 Payee connect (`POST /v1/payees/{id}/connect/sessions {provider: "polar"}`), standing from
  Polar's organisation status, the Polar balance mirror.
- FR-133 The payer side: Polar checkout hand-off and customer id mapping; Ever never stores a payment
  method for this pipe.
- FR-134 Usage events per checkpoint (seconds; the metered price in Polar; the flow's rate shown per
  second and per hour in Ever, Polar's price shown as Polar's); `external_id` dedup.
- FR-135 Mirroring `order.paid` / usage-billed into *charged so far* and `payee.balance_updated`; the
  cycle-end lag shown honestly in the payee's view (*"billed by Polar at the end of each cycle"*).
- FR-136 The compliance note catalogue entries for every `polar_usage` setting (spec 003 FR-029).
- FR-137 Conformance: `rail-polar` passes the usage-meter half of the rail conformance suite against
  Polar's sandbox; neutrality grep (no Polar type outside `rail-polar`).
- FR-138 Dashboard and widget support: `<ever-pay-connect>` with `provider="polar"`, the payee view's
  *in your Polar balance* and the Polar-cycle sentence; the payer view's *billed by Polar* card.
- FR-139 Reserved.

## Standing tests
Neutrality (no Ever balance; no fee from the flow of funds); a human-services payee is refused on the
pipe (known-dirty control); usage events are idempotent across replays; the mirror never credits
anything Polar did not report.
