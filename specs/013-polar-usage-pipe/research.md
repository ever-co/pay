# Research: 013 — The `polar_usage` pipe

*Research for [plan.md](plan.md). Evidence: Polar's API documentation, Polar's Terms (2026-03-25) and
Acceptable Use Policy (2026-10-01), `docs/13` §7 shape E, `docs/06` §1.1, `docs/08` §12. Items marked
`[unverified]` are assumptions not confirmed against Polar.*

## R1. Polar as the payee's merchant of record: the second direct pipe

- **Decision**: a direct pipe on `MerchantPayeeRail`'s connect and mirror methods, with a usage-meter
  extension in place of `reserve_on`/`capture_on`/`charge_on`; `holding_level: party`,
  `funding_rail: polar`, `payout_rail: polar`, `funding_modes: [charge]`, `payout_control:
  rail_schedule`, `flags_required: []` (FR-131).
- **Rationale**: doc 06 §1.1 ("Polar fits the same shape as a merchant of record: Ever feeds the usage
  meter, Polar bills and pays"); Ever's role is data processing under PSRs 2(j), and it holds
  nothing; doc 13 §7 shape E.
- **Alternatives considered**: Polar as payer funding (rejected: Ever would hold payer
  money, and it breaks Polar's AUP); Polar as a payout rail (not possible: Polar has no payout API).

## R2. Software and digital services only; refuse human services

- **Decision**: a payee carries `kind ∈ {human, software}`, default `human`; `polar_usage` is
  usable for a payee only when `kind = software` and the payee's mapped Polar product is a subscription
  product with a metered price; a flow naming the pipe for a `human` payee is refused `409
  pipe_not_allowed_for_payee_kind`, with a known-dirty control test.
- **Rationale**: Polar's AUP prohibits "Human services" and selling others' services against upfront
  payment; its Terms define the Product as software or digital content.
- **Alternatives considered**: trusting the integrator's description (rejected: a refusal must be a
  stored fact, constitution IX); a per-deployment flag (rejected: the rule is per payee).

## R3. Usage events: one per checkpoint, idempotent by `external_id`

- **Decision**: at every checkpoint of a `polar_usage` flow a job after commit sends Polar one event
  through `POST /v1/events/ingest` — `name: "ever_pay.seconds"`, `external_customer_id` = the payer
  (`pyr_…`), `external_id` = `{flow}:{checkpoint}`, `timestamp` = the checkpoint's `through`,
  `metadata: {seconds, flow, checkpoint}` — batched per organisation; the response's
  `{inserted, duplicates}` is stored; a replay is a counted duplicate, never a second bill.
- **Rationale**: Polar's events API (the event fields, an `external_id` for deduplication, the
  `{inserted, duplicates}` response, events immutable once ingested); doc 08 §12 (event dedup by
  `external_id`); the checkpoint is Ever's unit of booking (doc 04 §3.3), so one event per checkpoint
  makes the report equal to the ledger.
- **Alternatives considered**: one event per second (rejected: Polar meters aggregate anyway and the
  request budget is 100/min in the sandbox, 500/min in production); one event per cycle (rejected:
  a crash would lose a cycle's seconds, and late seconds would be unattributable).

## R4. Price: Polar's metered price, and the flow's rate must equal it

- **Decision**: the payee maps a flow's rate to one Polar metered price on a subscription product; the
  meter sums `metadata.seconds`; Ever refuses to open a `polar_usage` flow whose rate differs from the
  mapped price's per-second amount (`409 rate_differs_from_provider_price`) and shows Polar's price as
  Polar's; Polar's own rounding on its invoice is Polar's, and a difference above one minor unit per
  cycle between Ever's exact accrual and Polar's billed amount opens a reconciliation case.
- **Rationale**: spec FR-134 ("the flow's rate shown per second and per hour in Ever, Polar's price
  shown as Polar's"); Polar's metered prices apply only to subscription products, and units
  and multipliers are presentational; doc 05 §9 ("rail reports an amount that differs … never adjusted silently:
  a reconciliation case").
- **Alternatives considered**: Ever computing money and sending amounts (rejected: Polar's meters
  aggregate quantities; the payer's contract is with Polar at Polar's price).

## R5. Polar bills on its cycle, in the period it receives the event

- **Decision**: *charged so far* steps only on Polar's `order.paid`; the payee view says *"billed by
  Polar at the end of each cycle"*; `rail-polar` schedules a checkpoint of every running flow of the
  subscription at Polar's period end minus 10 minutes so the cycle's seconds reach Polar inside it;
  seconds that arrive later are billed in the next cycle and labelled so.
- **Rationale**: Polar bills an event in the period it *receives* it, not by its `timestamp`, and
  nothing is sub-daily; sub-cycle billing is `[unverified; assume cycle-end]`; spec FR-135 (the lag
  shown honestly).
- **Alternatives considered**: back-dating events with `timestamp` (rejected: Polar ignores it for
  billing; the statement would lie).

## R6. Connect by OAuth; the core stores only the organisation id

- **Decision**: `POST /v1/payees/{id}/connect/sessions {provider: "polar"}` returns Polar's OAuth
  authorization url; the callback stores `polar_organization_id` on the payee (core) and the OAuth
  grant encrypted (OpenBao transit or the deployment key, as webhook secrets — doc 14 §7) in
  `p_rail_polar.connection`; usage is ingested and orders read under that grant; webhook delivery is
  registered under the grant where Polar's API allows it, otherwise orders are polled.
- **Rationale**: Polar's API takes Organisation Access Tokens and OAuth2; spec
  US1 ("the organisation id is all Ever stores") read as the core's record — ingesting into another
  organisation is impossible without a grant.
- **Alternatives considered**: asking the payee to paste an Organisation Access Token (rejected: a
  long-lived secret typed into a form; OAuth can be revoked by the payee).

## R7. Mirror only what Polar reports

- **Decision**: `order.paid` (Standard Webhooks at `POST /hooks/polar`) → a mirrored order and
  `payee.balance_updated`; the Polar balance is mirrored from Polar's API when it exposes the
  organisation's balance under the grant, otherwise *in your Polar balance* is omitted and the payee
  view links to Polar's dashboard; payouts are the payee's own manual withdrawals at Polar
  (minimum $10, 7-day settlement delay for organisations created on or after 2026-05-12, reserves up to
  120 days in high-risk cases, $2 per active month plus 0.25% + $0.25 per payout; shown as Polar's terms,
  never as Ever's fee).
- **Rationale**: spec standing test "the mirror never credits anything Polar did not report";
  Polar's payouts are manual, batched and take 4–7 business days; constitution XI.
- **Alternatives considered**: estimating the payee's Polar balance from orders minus Polar's fees
  (rejected: that is a computed number shown as Polar's).

## R8. Scope: metered prices and the payee's own organisation

- **Decision**: metered prices on subscription products only; the payee's own Polar organisation;
  Ever's own plans (`fees-polar`, doc 13 §7 shape A) run in a separate Polar organisation owned by Ever.
- **Rationale**: Polar's metered prices apply only to subscription products;
  keeping Ever's revenue organisation apart from any payee's keeps "Ever takes no fee from the money
  that moves through Polar" checkable.
- **Alternatives considered**: one Ever organisation selling payees' products (rejected: Polar's AUP
  prohibits selling others' products or services).
