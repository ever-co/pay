# Research: 005 — Stripe rail — the `stripe_direct` pipe (MVP)

*Research for [plan.md](plan.md). Each decision points to its source in the design docs (chiefly
`docs/06` §5) or states the design's own reading of Stripe's documentation. No `NEEDS CLARIFICATION`
remained.*

## R1. Standard accounts, direct charges, application fees

- **Decision**: payees connect their own Stripe **Standard** account through Connect OAuth
  (`read_write`); every charge is a **direct charge** on that account (`Stripe-Account` header) with
  Ever's per-second fee as `application_fee_amount`; the accounts run with Stripe as the loss
  collector and the account paying Stripe's fees, with no platform controls.
- **Rationale**: the MVP connects parties who pay each other via Stripe. The design assessment:
  Stripe documents direct charges as the SaaS pattern, the
  connected account is responsible for disputes, and with `losses: stripe` Ever carries no
  negative-balance liability; the restricted "payment facilitation" category is defined by receiving
  settlement funds, which this shape never does (confidence medium-high). Doc 06 §5.0.
- **Alternatives considered**: Express accounts with destination charges (rejected for the MVP: the
  platform owns disputes and receives settlement funds — a balance pipe, spec 010); OAuth replaced by
  Connect Onboarding (Stripe recommends onboarding for new platforms, but onboarding
  creates platform-controlled accounts; OAuth is what lets the payee bring the account they already
  have).

## R2. Save once on the platform, clone per charge

- **Decision**: the payer's method lives on a Customer on Ever's platform account (SetupIntent
  `usage=off_session` in the hosted Payment Element; a US bank account under Stripe's ACH Direct Debit
  mandate, the account check being Stripe's hosted step); per (payer, payee) Ever creates the payer as a Customer on the
  connected account and **clones the method for each charge** (`card` and `us_bank_account` only);
  EU/UK payees (later corridors) get the SetupIntent `on_behalf_of` the payee for SCA.
- **Rationale**: Stripe's documentation: cloning supports only `card` and `us_bank_account`;
  "creating a charge with the cloned PaymentMethod consumes it"; recurring charges need a Customer on
  the connected account; cloned ACH methods carry the mandate but Stripe sends no new confirmation,
  so Ever's own text must say the authorization extends to connected accounts.
- **Alternatives considered**: saving the method directly on each payee's account (rejected: the
  payer would re-enter the card per payee); Link (later — not clonable today).

## R3. One authorization per block, captured once, never stacked

- **Decision**: `reserve` creates one manual-capture PaymentIntent for the block (default 1 h; longer
  for low rates from the fee floor — spec 003 US2 AS-4), `expires_at` from `capture_before`, captures
  exactly what accrued at the block end with the application fee recomputed for those seconds,
  releases the remainder with the capture, and authorizes the next block only after the capture.
  `authentication_required` → `RailError::NeedsPayer{session}`.
- **Rationale**: Visa MIT authorizations are valid 4 days 18 hours; Mastercard charges integrity
  fees on authorizations not cleared or reversed in time; Stripe warns networks restrict
  authorizations not intended for capture; doc 06 §3.1 (issuer velocity: the policy lengthens the
  block after two declines in a day); doc 06 §3 (a card block is never shorter than one hour because
  the $0.30 fixed fee dominates below ≈ $10).
- **Alternatives considered**: incremental authorization (not generally available for MIT on these
  accounts; not verified); capture-then-authorize overlap (rejected: stacks two
  authorizations).

## R4. Bank debits: one charge per pair per window

- **Decision**: `charge` mode makes one `us_bank_account` PaymentIntent per payer–payee pair per
  window (default `P1D`) on the payee's account for the window's accrual, with the application
  fee; a failure or return pauses the pair's flows (`charge_failed`); the 60-day return note is on the
  pipe and in the mandate text.
- **Rationale**: doc 06 §2.1 (Stripe ACH Direct Debit 0.8% capped at $5, 2–4 business days, 60-day
  consumer return window); the ACH mandate terms (variable-amount disclosure or a range, 7 calendar
  days' notice of a timing change; disputes on business accounts within two business days).
- **Alternatives considered**: hourly debits (rejected: the $5 cap and the return risk make daily the
  default; doc 06 §3).

## R5. Fees: Ever's per-second fee as the application fee; the rail cost is the payee's

- **Decision**: `application_fee_amount` = the flow's Ever fee rate × the seconds the charge carries
  (plus the platform's application-fee rate when set), floored with residue carry by the engine's fee
  algorithm (doc 04 §3.4); Stripe's processing fee lands on the payee (merchant model); with
  `rail_cost_payer: payer` the charge is grossed up and the surcharge note is present — off by default.
- **Rationale**: Ever's fee is a per-second fee, never shown as a percentage; Stripe's documentation
  ("there are no additional Stripe fees on the application fee itself"; "application fees aren't
  automatically refunded" — Ever refunds its fee explicitly); the chooser pays the rail cost.
- **Alternatives considered**: a platform-side markup charge (rejected: Ever would receive payer
  money).

## R6. Disputes: the payee is merchant of record; Ever stages evidence

- **Decision**: `charge.dispute.created` on the Connect endpoint creates the `dsp_` record and fires
  `dispute.opened` and `dispute.evidence_due`; `GET /v1/disputes/{id}/evidence` exports the pack
  (segments, heartbeats, intervals, the charges, the accepted mandate text); Ever **stages** the
  evidence on the Stripe dispute (`submit=false`) and never submits on the payee's behalf — the payee
  submits from their own Stripe dashboard or from Ever's dashboard with an explicit click. No
  ledger row debits an Ever account on a direct-pipe dispute.
- **Rationale**: the connected account is responsible for disputes on direct charges; ACH disputes
  are final and invalidate the mandate; doc 06 §5.0 (evidence attached through
  `POST /v1/disputes/{id}` with `Stripe-Account`).
- **Alternatives considered**: automatic submission (rejected: submission is final and is the
  merchant's decision).

## R7. Webhooks: two endpoints, verify, dedupe, map, then a job

- **Decision**: `POST /hooks/stripe` (platform account events) and `POST /hooks/stripe/connect`
  (connected-account events, routed by `account`), `Stripe-Signature` verification, Stripe's
  published IP allow-list, dedupe by event id in `p_rail_stripe.processed_event`, mapping to
  `RailEvent` in the transformer, and a job for every effect; thin events fetched for current state;
  out-of-order and 3-day-late events reconcile against the stored object.
- **Rationale**: doc 06 §5.1 (`Stripe-Signature` HMAC, thin events preferred, dedupe by event id,
  3-day retries); doc 12 §4; forged or replayed webhooks are met by signatures, a 5-minute window, id
  dedupe and Stripe's IP allow-list.
- **Alternatives considered**: polling only (rejected: Stripe's events are the timely signal; `poll`
  stays as the recovery path after a restore).

## R8. The mirror check is the reconciliation of a direct pipe

- **Decision**: daily per connected account, compare the ledger's `mirror:stripe:{payee}` and the
  charge rows with the Balance API figures and the charge list (plus the platform balance's
  application fees); a difference above one minor unit opens a `ever_pay_reconciliation_case`; a
  known-dirty fixture proves the case opens (standing test 8).
- **Rationale**: doc 06 §5.1 / spec 005 US6; doc 14 §6 ("`verify-ledger` checks the mirror against
  the Balance API daily"); doc 15 §2 test 8.
- **Alternatives considered**: reconciling only on events (rejected: a missed event would never be
  noticed).

## R9. Fraud and PCI for the MVP

- **Decision**: a 3DS challenge on the first authorization of every new card (requested on the
  SetupIntent's customer-initiated confirmation), merchant-initiated marking under the recorded terms
  afterwards; `funding`, `country`, `regulated_status` stored and fed to `risk-basic` (prepaid
  refused; ≤ 3 cards per payer per day; ≤ 5 new payers per IP per day; new payer + new payee pairs
  capped at $2,000/day for 7 days); Radar on the payee's account and Radar for platforms on the
  platform customer with reject reasons passed back; Turnstile on the card-save page; hosted fields
  only, Stripe's CSP directives in the hosted-page template, the weekly page-integrity job, Stripe's
  AOC on file (FAQ 1588).
- **Rationale**: SAQ A is kept under PCI DSS v4.0.1 by doing the script controls anyway; spec 003
  FR-028 ($2,000/day); doc 12 §5–§6.
- **Alternatives considered**: no 3DS for business cards (rejected: a stolen card's first charge is
  the risk the challenge covers).

## R10. Sanctions: Watchman behind the edge, flows freeze

- **Decision**: payers and payees are screened with Moov's open-source Watchman (run as a sidecar
  reachable at `EVER_PAY_WATCHMAN_URL`; OFAC, CSL, FinCEN 311, EU, UK and UN lists, `minMatch=0.80`,
  12-hour refresh) on creation and weekly; a hit freezes the party's flows
  (`status: frozen`, no charge, refund or payout instructed) until a two-person clearance; Ever keeps
  its own case log (`ever_pay_sanctions_screening`); Stripe's screening of connected accounts is a
  second source, not the only one. With `rail-stripe` enabled in live mode a missing Watchman URL
  refuses boot; test mode screens against a fixture list.
- **Rationale**: a sanctions hit freezes the party's flows; a self-hosted deployment needs Watchman
  too; doc 14 §8 (Watchman does not persist search queries and Stripe lists events for 30 days — so
  Ever's own case log is required).
- **Alternatives considered**: Stripe's screening alone (rejected: it does not cover payers, who are
  customers, not connected accounts).
