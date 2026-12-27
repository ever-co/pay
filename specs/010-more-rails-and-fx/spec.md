# Feature Specification: 010 — Balance pipes, Tier 2 and Tier 4 rails, multi-currency (outline)

**Feature Branch**: `010-more-rails-and-fx` · **Status**: outline, not built

**Input**: `docs/06` §2–§5, `docs/07`, `docs/08` §2 (the balance-pipe shapes), `docs/11` §1–§2, §5,
§8, §11.

## Scope
Everything the MVP deliberately left out of the money path: the **balance pipes** (a prefunded
runway, settlement windows, Ever-created connected accounts, Ever-triggered payouts, trust tiers with
release at risk, card-connect payouts, tax forms and withholding), the Tier 2 and Tier 4 rails, the
European deltas, and multi-currency with FX. Every item below is behind a flag of doc 11 §1.1 and
carries its pipe note. The US platform-charge shapes are gated on Stripe's written approval, the
agent-of-payee contract set and the state table, and stay off in the EU/UK (doc 11 §2, §11).

- **Balance pipes on `rail-stripe`**: `stripe_cash_balance` (funding instructions with the beneficiary
  name verbatim; the payer's cash balance on Ever's platform account; one `customer_balance` draw per
  payer per window and one transfer per payee with `transfer_group`; `on_behalf_of` unsupported, so
  separate charges and transfers; the 75-day auto-return warning at 60 days and the 90-day sweep's
  return job), `stripe_card_reserve` as a platform charge, `arrears_destination_charge`
  (`on_behalf_of` the payee, in arrears), Ever-created **Express** accounts for payees without a
  Stripe account (hosted onboarding; the platform carries the negative-balance liability — doc 11
  §1), standard and instant payouts with quotes, refunds of unspent prefund, disputes with the
  recovery chain; the `payout_control` choice per pipe (`rail_schedule` or `ever_triggered`); the
  weekly free payout, daily at the rail's cost shown per payout, instant 1%; Stripe's **written
  pre-approval** of each shape.
- **Trust tiers and release at risk** (spec 003 US7, FR-022, FR-027): payer and payee tiers,
  `released_at_risk` marking, the loss reserve on at-risk volume, card-connect payouts (debit-card
  destination, instant eligibility, cooling, caps; no reserve at T0).
- **Platform-funded payout rails** (flat-fee US payouts; FX payouts by quote), paid from a provider
  balance that is Ever's — **Level 1, flagged on `HOLDING=platform`**, each with its pipe note.
- **EU and UK open on `rail-stripe` first** and **only on `stripe_direct`** until doc 11 C7 is
  answered: unique IBAN / GB sort code funding instructions for balance
  pipes stay off in the EU/UK; SDD B2B and Bacs mandates (`scheme`) for direct charges; standard
  SEPA/FPS payouts are the payee's own; `PayoutDestination.name_check` consumed from the provider's
  VoP/CoP result where Ever creates accounts; no card-payout path for EU/UK.
- A second Level 0 holder per corridor **only on a quote that beats Stripe at the integrator's
  volume**: a licensed bank, EMI or payment institution with an account per party, one for the EU
  (with branded local IBANs where they matter) and one for the UK, chosen once doc 11 C7 is
  answered. These are the payee's own account at that provider, never a buffer of Ever's.
- `vrp_mandate` funding through a UKPI-certified PISP behind a flag until the own-balance top-up is
  confirmed as a cVRP Wave 1 use case.
- A bank-debit replenishment rail (US/UK/EU caps).
- Payer-owned FBO prefunding via Stripe Treasury for platforms when it is GA in the US.
- `rail-moov` (`moov_wallet`): the payer's and payee's own balances at the provider's partner
  institutions, an immediate transfer between them, no Ever transit; gated on the provider's licensing
  letter and the contractor cash-out confirmation (doc 06 §4).
- **Multi-currency**: EUR and GBP flows; **FX at the pipe's `fx_point`** — `transfer` at Level 0
  (once per settlement window per payee, through the rail's locked quote stored on the transfer; Stripe
  converts on transfers, never on payouts — doc 06 §1.1b, doc 11 C39) and `payout`
  only at Level 1 (where the money is already Ever's to hold); two single-currency ledger entries per
  conversion with a `conversion_id`; `Decimal`, half-even once, residue to `fx:{pair}:rounding`,
  rail-reported variance within one minor unit to `fx:{pair}:variance`; indicative converted balances;
  EU-shape disclosure with the ECB reference and the mark-up shown as an amount; payee-currency flows
  (payer bears FX at top-up) behind a flag; consumer-payer international flows flagged until doc 11 C34 is answered.
  On `stripe_direct` FX is the payee's own Stripe matter.
- **Tax forms and withholding for balance pipes** (doc 11 §8): `tax-forms` (W-9 / W-8,
  thresholds table, 1099-NEC with Ever as filer by default, Stripe 1099 filing, e-delivery consent),
  `tax-withholding` (`pause` default; `withhold` behind `WITHHOLD_FILER`), statements as self-billing
  invoices, `reporting-dac7` in data-provider mode.
- Rate models `overtime`, `tiered`, `minimum`; `export-accounting`, `export-csv`.
- **Not a human-services rail**: the `polar_usage` pipe (spec 013) serves software, API and agent
  payees only — Polar's AUP prohibits human services; contractors' time stays on
  `stripe_direct` or a balance pipe.

## Functional Requirements
- FR-100 **Balance pipes on `rail-stripe`**: the shapes `stripe_cash_balance`, `stripe_card_reserve`
  (platform charge), `arrears_destination_charge`; Ever-created Express accounts with hosted
  onboarding; funding instructions; fundings, refunds of unspent prefund, standard and instant
  payouts with quotes; the state table of non-exemption jurisdictions (AL, AK, DE, DC, FL, MS, NJ, NM,
  OK, OR, RI, UT, WY; MA exempt from 2026-01-01) in configuration, refusing payers and payees there;
  off in the EU/UK; the agent-of-payee contract set in the payee terms; the Stripe pre-approval request
  listing each pipe separately; flag `BALANCE_PIPES`.
- FR-101 **The settlement window job**: per payer one draw/capture/charge; then per payee one credit
  **in the same window** into the payee's own connected account (`transfer_group`; destination
  charges where the rail allows one call); integrators' application fees transferred to their own
  accounts in the same window; `unsettled` between checkpoint and transfer; sub-minimum windows
  deferred (`settlement.deferred`) and forced at close by bundling, residual absorbed by Ever; ledger
  mirroring; reconciliation cases on mismatch; `payout_control` per pipe — `rail_schedule` keeps the
  provider's schedule and refuses holds; `ever_triggered` (flag) puts the account on manual payouts
  the `payout-schedule` plugin triggers, with cadence, time of day, `min_amount`, cooling, reserves and
  cliffs, holds never beyond Stripe's 2-year US cap, and the note "Ever directs release from your
  account".
- FR-102 **EU/UK deltas on `rail-stripe`**: SDD B2B / Bacs mandates for direct
  charges; VoP/CoP `name_check`; EU/UK disclosure strings; balance pipes off in the EU/UK until doc 11 C7 is answered.
- FR-103 **European and replenishment rails**: a second Level 0 holder per corridor on a winning
  quote (`PartyAccountRail` implementations, conformance suite); `vrp_mandate` through a
  UKPI-certified PISP behind a flag; a bank-debit replenishment rail.
- FR-104 **Platform-funded payout rails**: **Level 1, flagged on `HOLDING=platform`**, each with its
  note and its own payout destination kind.
- FR-105 **Multi-currency and FX**: per-currency party balances; `FxQuoteSource` (Stripe `fx_quotes` +
  transfers, five-minute lock; a second FX provider) at the pipe's `fx_point` (`transfer` at Level 0; `payout` at
  Level 1 only); `FxReferenceSource` with `ref-ecb` mandatory; the `fx:*` accounts; two-entry
  conversion with `conversion_id`; half-even rounding across exponents (0, 2, 3) with property tests;
  variance reconciliation; indicative balances; disclosure templates; expired-quote re-confirmation;
  payee-currency flows behind a flag.
- FR-106 **`tax-forms` and `tax-withholding`** for balance pipes (doc 11 §8): W-9 /
  W-8BEN / W-8BEN-E as structured data; TIN status from Stripe's `tax_reporting_us_1099_*`
  capability; the `ever_pay_threshold` table seeded for TY2026; filer role and form type per tenant;
  filing through Stripe 1099; e-delivery consent; `on_missing_tin: pause` default, `withhold` behind
  `WITHHOLD_FILER` with the B-notice state machine and Form 945 deposit schedule; statements as
  self-billing invoices; `reporting-dac7` data-provider mode (operator mode behind doc 11 C21).
- FR-107 Payer-owned FBO prefunding via Stripe Treasury for platforms, when GA.
- FR-108 Rate models `overtime`, `tiered`, `minimum`; `export-accounting` (QuickBooks Online, Xero;
  idempotent by `statement_id`; one summarised journal per statement period per counterparty) and
  `export-csv`; the exporter interface ledger-shaped.
- FR-109 **Dormancy, sweep return and the loss reserve** (doc 11 C36, C41): the
  `ever_pay_dormancy` tracker on `refunds:pending` and sweep balances with the annual report; the
  90-day sweep's return job and the 60-day warning; `ever_pay_loss_reserve` sized on the volume
  released at risk, reviewed quarterly.

## Standing tests
Every new rail passes the conformance suite against its sandbox; FX rounding property test;
neutrality grep; the settlement window never credits `available` from anything but a rail report or
a marked at-risk release; a non-exemption-state payer is refused on a platform-charge pipe
(known-dirty control).
