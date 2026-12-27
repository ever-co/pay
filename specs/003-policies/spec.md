# Feature Specification: 003 — Pipes and policies: charge cadences, funding, payout, trust tiers, risk gates

**Feature Branch**: `003-policies` · **Status**: built (direct pipes; balance pipes later, behind flags)

**Input**: `docs/07-funding-and-payout-policies.md`, `docs/06-rails-and-connectors.md` §1–3,
`docs/08` §2 (the Pipe object), `docs/11` §1 and §3.

## User Scenarios & Testing

### User Story 1 — A pipe is configured and every setting shows its note (P1)
**Acceptance**:
1. Given an account with no pipe, when it is created, then it has a default pipe
   `stripe_direct` = `{holding_level: party, funding_rail: stripe, payout_rail: stripe,
   funding_modes: [reserve, charge], rail_cost_payer: payee, payout_control: rail_schedule,
   fx_point: transfer, flags_required: []}`, USD, and `GET /v1/pipes/{id}/compliance_notes` returns
   one note per setting, including *"the payee is the merchant on their own Stripe account; Ever
   holds no money"*.
2. Given a pipe with `funding_shape: stripe_cash_balance`, when it is read, then its notes include
   the cash-balance-on-Ever's-account note and `flags_required` includes `BALANCE_PIPES`; when a
   flow names it while the flag is off, then the open is refused `409 pipe_requires_flag`.
3. Given `payout_control: ever_triggered`, then the note *"Ever directs release from your account"*
   is present and `flags_required` includes `EVER_TRIGGERED_PAYOUTS`.
4. Given a `PATCH` to a pipe, then running flows keep the settings they opened with and flows opened
   afterwards get the new ones (asserted on the flow's copied columns).

### User Story 2 — A card payer is charged block by block on a direct pipe (P1)
**Acceptance**:
1. Given `stripe_direct` with funding mode `reserve` (block `PT1H`) at $120/h, when the flow opens, then a $120
   authorization exists on the payee's provider account; at the block's end exactly the accrued
   amount is captured with Ever's fee as the application fee (`per_second × seconds`) and the next
   block authorized; the capture's idempotency key is `blk:{flow}:{block}`.
2. Given the rail's authorization horizon is 4 d 18 h, when a block of `P7D` is configured, then it
   is refused at validation.
3. Given a declined authorization, then `charge.failed` fires with the payer's next-action url, the
   flow pauses at once with `paused_reason: charge_failed`, and the `attended` gate holds it until an
   explicit resume (`clock`) or the next heartbeat (`heartbeat`); nothing auto-resumes.
4. Given a $30/h payer, then the default block is 4 h (derived from the rail's fee floor), never a
   sub-dollar capture.
5. Given `rail_cost_payer: payer`, then the charge is grossed up by the provider's quoted cost and
   the pipe's surcharge-rules note is present; given `payee` (default), the capture is the accrued
   amount and the provider's fee is the payee's.

### User Story 3 — A bank-debit payer is charged per window on a direct pipe (P1)
**Acceptance**: with funding mode `charge` (window `P1D`), accrual appears to the payer as *next charge: $X at
hh:mm* and to the payee as *earned* and *charged so far*; at the window's close one ACH debit for the
window's accrual is created on the payee's account with the application fee; a failed debit pauses
every flow of that payer–payee pair with the owed window visible to both; the 60-day return note is
on the pipe.

### User Story 4 — Arrears shows owed, never available (P1; balance pipes, later)
**Acceptance**: with `arrears, every: PT10M` on a balance pipe, accrual appears as `owed` until the
charge succeeds; a failed charge pauses the flow with the owed amount visible to both parties;
`available` never includes owed money (asserted by the never-advance test).

### User Story 5 — A payer prefunds and is told when to top up (P1; balance pipes, later)
**Acceptance**:
1. Given `prefund` with `runway_min: PT8H`, `runway_target: P2D`, when runway falls under 8 h, then
   `payer.runway_low` fires once with the amount that restores 2 days and the funding instructions.
2. Given a `replenish` bank-debit source and a 4-business-day rail, when `runway_min` is 2 h, then
   the policy is **refused at validation** with the arithmetic shown.
3. Given a deposit lands, then `available` rises at the rail's finality, exhausted flows become
   resumable (the `attended` gate: a `clock` flow waits for an explicit resume, a `heartbeat` flow
   resumes at its next heartbeat), and `payer.funded` fires.

### User Story 6 — Payouts (P1)
**Acceptance**:
1. On `stripe_direct` (`payout_control: rail_schedule`) Ever creates no payout: the payee's own
   provider schedule, including the provider's instant payouts, runs from the payee's dashboard; Ever
   mirrors payouts read-only and `POST /v1/payees/{id}/payouts` answers `409 payouts_are_the_payees_own`
   with the dashboard link.
2. Balance pipes, `payout_control: rail_schedule` (later): the connected account keeps the
   provider's own schedule (`P1D`, `P1W`, `P1M`); nothing is held back; `every: PT12H`, `at`,
   `min_amount`, holds and cliffs are **refused at validation** with the reason "needs
   `ever_triggered`".
3. Balance pipes, `payout_control: ever_triggered` (later, flag `EVER_TRIGGERED_PAYOUTS`): the
   account is on manual payouts; `every: P1D at 18:00 tz` creates one payout for `available ≥
   min_amount`; `manual` creates none; a request above `available` is refused with
   available/unsettled/pending/owed; an instant payout quotes the rail's fee first (as an amount and
   the net, never a percentage) and debits it from the payee when `fee_payer: payee`; the free
   schedule on hosted rails is weekly, a daily standard payout carries the rail's own cost shown per
   payout, instant 1%.

### User Story 7 — Trust tiers release at risk, marked (P1; balance pipes, later)
**Acceptance**: a tier-0 payer's card-funded money reaches payees as `pending` and is released to
`available` after 7 days (tier 1: 2 days; tier 2: on capture); a release before the rail's finality
is booked with `released_at_risk = true` and fires `payee.released_at_risk`; money released at risk
is **never clawed back** from the payee — a dispute inside the window recovers from
`payer:provisional`, then `payee:pending`, then `losses:disputes` by funding reference and never from
`available`; the loss reserve is sized on the volume released at risk, not on fee revenue;
bank-transfer money is `available` at the rail's finality (US ACH credit: after the 5-banking-day
remitting window, or earlier as `released_at_risk` by tier); money releases at the **later** of the
payer-tier and payee-tier instants.

### User Story 8 — Risk gates refuse or require confirmation, never move money (P2)
**Acceptance**: a daily charge cap, a new-payer velocity rule (≤ 3 cards per payer per day, ≤ 5 new
payers per IP per day), the new-pair card cap ($2,000/day for 7 days) and "first flow must be
attended" each refuse with a reason; no gate has a ledger capability (compile-time).

### Edge cases
Policy or pipe change while flows run (applies from the next evaluation; the flow keeps its opened
pipe settings); switching cadence with a live reserve (release on switch); payee with two payers at
different tiers; refund of unspent prefund with pending clawback exposure (refund limited to `final
− exposure`); a payee disconnecting their provider account mid-block (capture what accrued, pause
with `payee_unavailable`); a window below the rail's minimum charge (direct pipes: roll forward to
the next window, shown as *next charge*; balance pipes: `settlement.deferred`, shown as `unsettled`;
forced at flow close by bundling across the payer's flows, residual below the minimum absorbed by
Ever, bounded and logged).

## Functional Requirements
- FR-020 `ever-pay-policy-api`: `FundingPolicy` (validate against `RailEconomics`; `next_due`;
  `decide` → Wait | RequestFunding | Reserve | Capture | Charge | Alert), `PayoutPolicy`
  (`next_due`; `decide` → Wait | Payout{amount, speed}), `RiskGate` (Allow | Refuse | Confirm). A
  pipe's `funding_modes[]` says which funding policies may run on it; on a direct pipe `reserve`
  authorizes blocks and captures on the payee's own account and `charge` makes one direct charge per
  window, both through `MerchantPayeeRail`.
- FR-021 Plugins `funding-reserve`, `funding-charge` (one direct charge per window — the direct
  pipes' second mode), `funding-prefund`, `funding-arrears`, `funding-manual`, `payout-schedule`,
  `risk-basic`; JSON schemas for the dashboard forms; every fee a plugin shows is a rate
  (`per_second`, `per_hour`), never a percentage; rail costs a separate line with `paid_by`.
- FR-022 Trust tiers as configuration rows (`ever_pay_trust_tier`, payer and payee sides) with
  per-account overrides; `release_at` computation from rail finality and tier; the later-of rule;
  `released_at_risk` marking; release and dispute-recovery jobs (balance pipes).
- FR-023 `on_underfunded` semantics (`pause`, `owe` with `owed_limit`, `close`) and `on_charge_failed:
  pause` (direct pipes); the `attended` gate on every resume after a funds or charge pause.
- FR-024 Loss reserve accounting (`reserve:losses`, in the chart of accounts) sized on the volume
  released at risk per period, reviewed quarterly; a stated percentage of at-risk volume, never of
  fee revenue (balance pipes).
- FR-025 Every policy and cadence decision is an audit row with the view it decided on.
- FR-026 **Holding level** per deployment (`EVER_PAY_HOLDING=party|platform|own`, default `party`)
  with per-account narrowing. On a **direct pipe** nothing is held by Ever at any level: charges run
  on the payee's own account and Ever collects its fee as the application fee. On a **balance pipe**
  at `party` the payee credit happens in the settlement window into the payee's own connected
  account; the payer's prefund is a cash balance on Ever's provider account that transits Ever's
  platform balance once per window (the pipe's note says so — doc 11 §1); at `platform` (flag)
  credits happen at the payout clock from Ever's balance and `EVER_PAY_PREPAY_TO_EVER` may be
  enabled. The ledger backing of each liability follows doc 05 §1.1. Every flag that is on prints the
  holder at boot. The flags of doc 11 §1.1 (`BALANCE_PIPES`, `EVER_TRIGGERED_PAYOUTS`,
  `PREPAY_TO_EVER`, `PAYEE_RESERVES`, `CLIFFS_PENDING`, `EVALUATOR_RELEASE`, `ESCROW`,
  `WITHHOLD_FILER`, `W2_PAYROLL`, `OWN_ACCOUNTS` = `HOLDING=own`, `DIGITAL_DOLLAR_CUSTODY`) are
  declared here, default off, and gate their features in later specs. There is no advance flag.
- FR-027 **Payee trust tiers for card-connect** (doc 07 §3.3; balance pipes, later):
  T0–T3 and demotion as configuration rows with the default set (new-destination cooling 72 h · 48 h
  · 24 h; instant caps $0 / $1,000 / $5,000 / $9,999 per day; card-funded release 7 days / 2 days /
  on capture, marked `released_at_risk` when before finality; **no rolling reserve at T0** — 30%/60 d
  only on demotion after a dispute, flag `PAYEE_RESERVES`); `usable_for_instant_after` derived from
  the tier; standard payouts to the old destination unaffected by a cooling window; cliffs and
  multi-week holds default off for individual freelancers (flag `CLIFFS_PENDING`; B2B and agent
  pipes may enable them) — the design assessment: NY, CA, IL and NYC require payment by the contract date
  or within 30 days of completion; a 7-day hold fits, 30/60-day reserves and cliffs do not for
  individuals, and the agent-of-payee clause in the payee terms is what makes payment to Ever's
  rail discharge the hiring party; cooling, reserves and Ever-directed release exist only on
  `ever_triggered` pipes and never on `stripe_direct`.
- FR-028 **Payer-side fraud rows** as policy: `prepaid` cards never fund; new payer + new payee pairs
  capped at **$2,000/day** of card funding for 7 days; a 3DS challenge required on the first
  authorization of every card (the rail enforces; the policy refuses a card without one); ≤ 3 cards
  per payer per day and ≤ 5 new payers per IP per day; dispute-rate alarms at 0.5% and 0.75% per
  payer and platform-wide; balance pipes: `on_missing_tin: pause | withhold` as the
  tax-identity gate on settlement (`withhold` behind `WITHHOLD_FILER`).
- FR-029 **Pipes as configuration rows** (`ever_pay_pipe`, doc 14 §2; the Pipe object of doc 08 §2):
  `name`, `holding_level`, `funding_shape` (every shape of doc 08 §2 registered at once by its rail
  plugin, plus plugin-registered shapes), `funding_rail`, `payout_rail`, `funding_modes[]`,
  `rail_cost_payer`, `payout_control`, `fx_point`, `release_policy`, `cooling_hours`,
  `free_payout_schedule`, `flags_required[]`; the **compliance-notes generator** (a catalogue of notes
  keyed by setting value, versioned, rendered into `compliance_notes[]` at write time and
  re-rendered when the catalogue changes); the default pipe per account (**the hosted default is
  `stripe_direct`**; `stripe_cash_balance` + `rail_schedule` + `tiered_at_risk` + weekly
  free payouts is the default *balance* pipe when `BALANCE_PIPES` is on); a flow copies its pipe's
  settings at open; `pipe.created` / `pipe.updated` events; a pipe is refused while any of its
  `flags_required` is off.

## Plugin surface
T1 `ever-pay-policy-api`; T4 the seven plugins; `engine` consumes decisions via the host; the pipe
registry and notes catalogue live in `core` (configuration rows; a pipe's *shapes* are registered by
rail plugins — `rail-stripe` registers `stripe_direct` through `MerchantPayeeRail` and the balance
shapes through `FundingRail`/`PayoutRail`/`PartyAccountRail`).

## Out of scope
Rail implementations (005, 010, 013); dashboards (006).
