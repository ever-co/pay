# Feature Specification: 012 — W-2 wages through a payroll partner, Shape A (outline)

**Feature Branch**: `012-w2-payroll-partner` · **Status**: outline, not built (weekly first, a daily pilot later)

**Input**: `docs/11` §4, §11 (C5–C6, C11–C17); `docs/05` §8; `docs/08` §2 (`PayPeriod`), §4.

## Scope
- **Shape A only**: Ever Pay is the accrual and hours source; a licensed payroll partner acting as
  IRS Reporting Agent (Form 8655) under the *employer's* EIN computes gross-to-net, withholds, files,
  deposits and pays. Ever never computes withholding, files nothing, holds no employee funds, and never
  appears on Forms 8655, 2678 or 8973. Behind the `W2_PAYROLL` flag (doc 11 §1.1).
- **What the partners must offer**: the primary US partner has no pay-frequency floor, documents
  off-cycle payroll for early pay with a stub period on every payment, has funding-failure,
  credit-limit and retry primitives, and bills by monthly usage. The daily-cadence pilot needs a
  native daily period or daily payroll with a pay card; a weekly-only partner is the fallback; a
  read-side payroll API reconciles; the UK pilot needs a native daily period, an FPS API and SI
  2024/305 salary-advance aggregation.
- **Default schedule weekly**: the stream shows accrual; the employee takes the weekly net; no
  withdrawal between paydays. Daily cadence is a later partner choice with the pay card as rail.
- **The funding gate measures the partner's pool, not Ever's.** The partner debits the *employer's own
  bank account* when payroll is approved, so approval fixes the employer debit; an Ever prefund pays
  nothing in the W-2 flow. The connector therefore approves a payroll only on **the partner's
  funding status, credit limit or funding-strike state** for that employer, never on a Stripe prefund;
  `pay_period.funding_gate{partner_funding_status, credit_limit, covered, shortfall}`.
- **Intra-period access** only through a third-party-funded EWA provider using
  Ever's accrual as the earnings oracle; its deductions are reported back so the
  "already paid" view is honest. Never Ever's or the employer's money (never-advance, doc 11 §3).
- **Outbound API** (`export-payroll` plugin): `pay_period` objects with `pay_period.closed`;
  `accrual_by_period(employee)` — gross by earning type (regular, overtime-eligible flag, PTO,
  bonus/commission) and rate, hours by date and work location; `employer_funding_status` mirrored
  from the partner with the gate boolean (ahead of the partner's cutoff, which
  ranges from about 1 pm ET the day before to four business days) and `pay_period.funding_short` events that pause
  the stream before the cutoff; `employment_events` (hire, rate change, termination with
  `final_pay_due_at`, leave); `adjustments` tied to their period for a `Correction` off-cycle. Inbound:
  paystub ids, gross/taxes/deductions/net per run, payment and tax-deposit status, EWA deductions.
- **Statements**: a wage statement per payment where state law requires one (CA LC 226, NY LL 195(3))
  is the partner's; Ever supplies hours by rate by day. Garnishments computed at the workweek close.
- **Out of scope**: Shape B (Ever disburses net — needs Ever's own licences, Level 1); Shape C
  (employer-funded early access — collapses into daily payroll under constructive receipt); any Ever-
  held employee balance (a Reg E payroll-card account).

## Functional Requirements
- FR-120 `W2_PAYROLL` flag gating every item below; boot-time notice; the employer is the only payer
  kind on a W-2 flow.
- FR-121 `pay_period` objects and the `pay_period.closed` payload (hours by rate, date and work
  location; gross by earning type), reproducing the ledger's checkpoints for the period to the cent.
- FR-122 **The funding gate on the partner's status**: `employer_funding_status` ingested from the
  partner (its funding status, credit limit, funding-strike state); approval refused when the
  partner reports the employer unfunded or over its limit; `pay_period.funding_short` pauses the
  stream before the partner's cutoff; a Stripe prefund is never consulted.
- FR-123 The primary-partner connector: pay schedule, off-cycle for early pay / final pay / corrections,
  Company Filing Authorization (Form 8655 under the employer's EIN), payroll approval, paystub and
  payment/deposit status ingestion, EWA deductions reported back.
- FR-124 `employment_events` and `adjustments` tied to their period for `Correction` off-cycles;
  `final_pay_due_at` per state.
- FR-125 Garnishment inputs computed at the workweek close; per-payment wage-statement data for
  CA/NY delivered to the partner.
- FR-126 The daily-cadence pilot (later): a partner with a native daily period, or daily payroll with
  the pay card as the rail; the primary partner's off-cycle-per-day as fallback; intra-period access via a third-party-funded EWA provider
  on Ever's accrual.
- FR-127 The UK pilot on a UK payroll partner (weekly FPS; SI 2024/305 salary-advance aggregation).
- FR-128 Data minimisation: Ever never stores SSNs or W-4s (the partner collects them); the processor
  posture of doc 11 C17.
- FR-129 Reserved.

## Standing tests
A `pay_period.closed` payload reproduces the ledger's checkpoints for the period to the cent; the
funding gate refuses approval when **the partner reports the employer unfunded or over its credit
limit** (known-dirty control), and a Stripe prefund balance has no effect on the gate (second
known-dirty control); never-advance mutation test extended to W-2 flows; the partner connector passes a
replay of the partner's sandbox payroll lifecycle including a funding failure and a `Correction` off-cycle.
