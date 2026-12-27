# Research: 003 — Pipes and policies

*Research for [plan.md](plan.md). The evidence lives in docs 05, 06, 07, 08 and 11; each decision
points to it. No `NEEDS CLARIFICATION` remained.*

## R1. A pipe is a configuration row whose every setting carries its note

- **Decision**: `ever_pay_pipe` holds the settings of doc 08 §2; a versioned notes catalogue keyed by
  `(setting, value)` renders `compliance_notes[]` at write time and a job re-renders every pipe when
  the catalogue version changes; `flags_required[]` is derived from the settings; a flow copies its
  pipe's settings at open, so a `PATCH` changes only flows opened afterwards. Types, the catalogue and
  the flag enum live in `ever-pay-pipe-api`; the rows in the engine's store.
- **Rationale**: flow = the money, pipe = the path; every shape at once, each setting explains its
  legal consequence; flags off by default; doc 08 §2; doc 11 §1; doc 14 §2.
- **Alternatives considered**: notes rendered on read (rejected: doc 14 stores them as generated
  strings so the configuring party and the docs see the same text); a `plugins/pipes` crate (doc 03 §2;
  rejected — the root `Cargo.toml` already gives the catalogue a T1 home).

## R2. Note texts are fixed wording

- **Decision**: the `stripe_direct` payee and payer notes and `polar_usage`'s note (as quoted in spec
  013) are fixed texts from the design's compliance assessment; the balance shapes,
  `payout_control: ever_triggered` (*"Ever directs release from your account"*), `rail_cost_payer: payer` (surcharge rules) and the ACH
  60-day return note come from doc 11 §1. Spec 003 US1 AS-1's quoted sentence is a paraphrase; the test
  asserts the catalogue entry by key and its key phrase.
- **Rationale**: AGENTS.md §2.3 forbids stating "Ever never possesses funds and needs no licence" as a
  fact about the product.
- **Alternatives considered**: writing new note copy (rejected: the notes keep the assessed wording).

## R3. The rail contracts of doc 06 §1

- **Decision**: `RailEconomics` per method; `MerchantPayeeRail` (direct pipes), `FundingRail`
  (incl. `adopt_reservation`), `PayoutRail`, `PartyAccountRail`, `StreamingRail` (declared, default
  unsupported), `RailEvents`; opaque `RailRef`; `IdempotencyKey::scoped(rail, key)`; one
  `RailIntegration<Flow, Req, Resp>` per operation with an `Unsupported` default; secrets as
  `Secret<String>`; `RailCapabilities` rendered as a matrix. `MerchantPayeeRail` gains the methods the
  direct pipe's stories need and doc 06 omits — `release_on`, `refund_on`, `adopt_reservation_on`,
  `complete_connect`, `source_setup_session`, `complete_source_setup`.
- **Rationale**: doc 06 §1, §1.2 (flow-typed connector traits and a transformer boundary; a payout
  state machine, a webhook taxonomy with event-id idempotency, `recurring_details` variants, a per-flow
  capability matrix).
- **Alternatives considered**: an orchestrator as the contract (rejected).

## R4. The conformance suite ships with the contract

- **Decision**: `ever-pay-rail-api` exposes `conformance` behind a cargo feature, used as a
  dev-dependency by every rail plugin: idempotency, economics honesty, neutrality, finality reporting,
  event replay (doc 06 §7). `rail-fake` runs it on every PR; `rail-stripe` nightly against Stripe TEST
  (spec 005).
- **Rationale**: a T4 plugin cannot depend on the T6 integration-test crate, and `test-utils` (T0)
  cannot depend on the T1 contract. Doc 06 §7's `cargo xtask new-rail` scaffold has no FR; it
  is not built here.
- **Alternatives considered**: a separate `rail-conformance` crate (a T1 sibling — workable, but a
  second crate for one module).

## R5. `reserve`: one block, one authorization, one capture

- **Decision**: authorize the next block on the payee's account, capture exactly what accrued at the
  block's end with the fee legs as the application fee, release the remainder, authorize the next block
  only after the capture; re-authorize an expiring authorization before `expires_at` with a grace of
  `max(10 min, 5% of the horizon)`; lengthen the block after two declines in a day. Block bounds: at
  least 1 h, at least the fee-floor block, at most the authorization horizon (P7D refused against
  4 d 18 h). The fee-floor block is the time to accrue `A_floor = fixed_fee / 0.0025` — the capture at
  which the fixed fee adds at most 0.25 percentage points to the proportional fee — rounded up to whole
  hours: $0.30 → $120 → 1 h at $120/h, 4 h at $30/h.
- **Rationale**: doc 07 §1.1–§1.2; doc 06 §3 (the fee table: $120 is 3.15% against 2.9% + $0.30),
  §3.1 (scheme fees, issuer velocity, the four edge cases); spec 003 US2 AS-2, AS-4.
- **Alternatives considered**: a dollar floor per payer (rejected: doc 07 §1.2 says "there is no
  separate dollar floor"); stacked authorizations (rejected: never two open
  authorizations on one card).

## R6. `charge`: one direct charge per payer–payee pair per window

- **Decision**: default window `P1D` with `at`/`tz`; a window below the rail's minimum rolls to the
  next charge (shown as *next charge*); forced at flow close by bundling; a failed debit pauses every
  flow of the pair with the owed window visible; the 60-day return note sits on the pipe; the 7-day
  notice of a varying debit is Ever's job (spec 005).
- **Rationale**: doc 07 §1.1, §1.4; doc 06 §5.0 `charge_on`; the ACH clone and mandate text; spec 003
  US3.
- **Alternatives considered**: one debit per flow per window (rejected: one per pair keeps the fee cap
  of $5 working for the payer).

## R7. Balance-pipe policies run on the fake rail first

- **Decision**: `prefund` (`runway_min` PT8H, `runway_target` P2D, replenishment validated so that
  `runway_min ≥ 2 ×` the slowest replenishment rail's settlement time — a 4-business-day debit with a
  2 h minimum is refused with the arithmetic), `arrears` (accrual as `owed`; a card cadence below one
  hour block refused), `manual`; `on_underfunded` = `pause | owe (owed_limit, default one day of
  outflow) | close`.
- **Rationale**: doc 07 §1.1–§1.3; alerts at `runway_min` and half; both pipe classes run on the fake
  rail.
- **Alternatives considered**: deferring balance policies until the Stripe wiring of the balance shapes
  (rejected: the engine's guarantee and the never-advance guard need them tested on the fake rail).

## R8. Payout control is the pipe's: `rail_schedule` or `ever_triggered`

- **Decision**: `rail_schedule` creates no payout and mirrors the holder's; on direct pipes a payout
  request answers `409 payouts_are_the_payees_own` with the dashboard link;
  `ever_triggered` (flag `EVER_TRIGGERED_PAYOUTS`) runs `every`/`at`/`min_amount`/`manual`, refuses a
  request above `available` with the four numbers, quotes instant as an amount and the net. Defaults:
  free weekly, daily at the rail's cost shown per payout, instant 1%.
- **Rationale**: doc 07 §2, §2.1.
- **Alternatives considered**: Ever-created payouts on Standard accounts (impossible: a platform cannot
  create payouts on a Standard account, doc 08 §2).

## R9. Two release states, tiers as rows, a reserve on at-risk volume

- **Decision**: card-funded money releases at the later of the payer-tier and payee-tier instants
  (7 d / 2 d / on capture), marked `released_at_risk` when before finality, never clawed back; dispute
  recovery by funding reference `payer:provisional → payee:pending → reserve:losses → losses:disputes`,
  Ever's fee reversed on clawback; the loss reserve is a stated share of the volume released at risk per
  period, reviewed quarterly — default **1%**, the rate doc 05 §4.2's worked example uses.
- **Rationale**: doc 07 §3, §3.1, §3.3; doc 05 §4.2, §5.
- **Alternatives considered**: a reserve on fee revenue (rejected: the reserve covers the volume
  released at risk, not fee revenue).

## R10. Risk gates refuse or confirm, never move money

- **Decision**: `risk-basic` — daily charge cap, ≤ 3 cards per payer per day, ≤ 5 new payers per IP per
  day, new payer + new payee card funding capped at $2,000/day for 7 days, first flow must be attended,
  prepaid cards never fund, a 3DS challenge required on every new card's first authorization (the rail
  enforces it; the gate refuses a card without one), dispute-rate alarms at 0.5% and 0.75%; on balance
  pipes `on_missing_tin: pause` (`withhold` behind `WITHHOLD_FILER`). Gates have no ledger capability
  (compile-time).
- **Rationale**: doc 07 §3.2–§3.3; BIN fields, 3DS on the first charge, VAMP and Stripe's 0.75% line;
  $2,000/day, not $200; doc 07 §2.2 (tax-identity gate).
- **Alternatives considered**: gates that hold money (rejected: doc 05 §10).

## R11. Holding level and the licence-shaped flags

- **Decision**: `EVER_PAY_HOLDING=party|platform|own` (default `party`; `OWN_ACCOUNTS` is an alias of
  `own`), per-account narrowing only; `EVER_PAY_BALANCE_PIPES`, `…_EVER_TRIGGERED_PAYOUTS`,
  `…_PREPAY_TO_EVER`, `…_PAYEE_RESERVES`, `…_CLIFFS_PENDING`, `…_EVALUATOR_RELEASE`, `…_ESCROW`,
  `…_WITHHOLD_FILER`, `…_W2_PAYROLL`, `…_DIGITAL_DOLLAR_CUSTODY`, all off; each flag that is on prints
  its holder at boot; no `ADVANCE` flag; an entitlement can never turn one on.
- **Rationale**: doc 11 §1.1; doc 03 §6; constitution III and X.
- **Alternatives considered**: a "custodial mode" switch (rejected: each licence-shaped behaviour is
  its own flag, off by default).

## R12. A failed direct-pipe charge pauses with `charge_failed`

- **Decision**: on a direct pipe any rail refusal — a declined block authorization, a failed capture, a
  failed or returned window debit — pauses the flow at the block or window end with
  `paused_reason: charge_failed` and fires `charge.failed` with the payer's next-action url;
  `underfunded` is the balance pipes' exhaustion reason. The `attended` gate holds the flow in
  both cases.
- **Rationale**: spec 003 US2 AS-3 and US3, spec 004 US1 AS-3 (`409 flow_paused_charge_failed`), doc 08
  §1 and the pinned `mvp-surface.md` reasons; spec 002 US3 AS-5 and doc 04 §4/§6.8 say `underfunded` —
  the timing rule (pause at the block end) is kept from them.
- **Alternatives considered**: `underfunded` everywhere (rejected: the API's refusal slug and the
  payer's next action are about a failed charge, not an empty balance).
