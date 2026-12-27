# Feature Specification: 005 — Stripe rail — the `stripe_direct` pipe (MVP)

**Feature Branch**: `005-stripe-rail` · **Status**: built

**Input**: `docs/06-rails-and-connectors.md` §5, `docs/08` §2–§3 (Pipe, Charge, connect and
payment-method endpoints), `docs/11` §0–§2; Ever Now's `payments-stripe` plugin (async-stripe pinned
behind the trait). The MVP connects parties who pay each other via Stripe; for Stripe it looks like
periodic payments from one party to another. The cash-balance prefund, settlement windows and
Ever-created connected accounts are the **balance pipes** and live in spec 010.

## Why this shape first
The payee is the merchant on their own Stripe account; the payer saves a payment method once;
every charge is a direct charge on the payee's account with Ever's per-second fee as the application
fee. Money never rests anywhere Ever controls; Stripe sees an ordinary Connect platform with Standard
accounts, direct charges and application fees — expected to need no restricted-business approval
(doc 11 C1).

## User Scenarios & Testing

### User Story 1 — A payee connects their own Stripe account (P1)
**Acceptance**:
1. `POST /v1/payees/{id}/connect/sessions` returns Stripe's Connect **Standard** OAuth url
   (`read_write`); the payee signs in to an existing account or creates one in Stripe's hosted flow;
   the callback stores the account id and the dashboard link **only**; the account is used with
   `losses: stripe`, `fees: account` and **no platform controls**; `payee.connected`
   fires; standing is `can_receive` when `charges_enabled` is true, `needs_attention{url}` when Stripe
   reports `requirements.currently_due`; an account another platform controls is refused.
2. Given the payee revokes access in Stripe, when the `account.application.deauthorized` event
   arrives, then the payee is `disconnected`, every flow to that payee pauses with
   `payee_unavailable`, and `payee.disconnected` fires.
3. Given a connected payee, then `GET /v1/payees/{id}/balance` returns `provider_balance{available,
   pending, as_of}` read from the Balance API with the `Stripe-Account` header, labelled as Stripe's
   figures; the mirror is refreshed on `balance.available` events and at most once a minute on read.

### User Story 2 — A payer saves a payment method once (P1)
**Acceptance**:
1. `POST /v1/payers/{id}/payment_methods/setup_session` returns a hosted page (Stripe's hosted
   fields; SAQ A) that creates a SetupIntent for a card (off-session; the merchant-initiated terms
   recorded verbatim: the payer agrees to a series of charges at the agreed rate × seconds worked,
   billed in blocks of up to N hours, the first block authorized in advance and only the time worked
   captured, with the cancellation path — pause or close the flow — and the anticipated timing) or
   an ACH Direct Debit mandate for a US bank account (Stripe's mandate plus the clause that the
   authorization **extends to the connected accounts the payer pays on Ever Pay**, the variable-amount
   disclosure or an agreed range, and 7 calendar days' notice of a timing change),
   as a customer on **Ever's platform account**, which holds no money; `payer.payment_method_saved`
   fires; a 3DS challenge is forced on the first authorization of every new card; for an EU/UK payee
   the SetupIntent is created `on_behalf_of` that payee's account so SCA runs under it.
2. Given a payer–payee pair on `stripe_direct` with no `pipe_party` row, when the first flow opens,
   then the payment method (`card` or `us_bank_account` — the only kinds Stripe clones) is **cloned**
   to the payee's connected account and the payer created as a customer there (`ever_pay_pipe_party`);
   a clone is consumed by one charge, so the job re-clones for each block or window from the saved
   method; the saved method itself is never charged on the platform account.
3. Given a card about to expire, `payer.payment_method_expiring` fires 30 days ahead; given a removed
   method with running flows, the flows pause with `payer_has_no_payment_method`.

### User Story 3 — A card payer is charged block by block on the payee's account (P1)
**Acceptance**: a manual-capture PaymentIntent on the payee's account (`Stripe-Account` header) for
the block with `application_fee_amount` = Ever's per-second fee × the block's seconds (plus the
platform's application fee as a rate, when set), `on_behalf_of` not used; `expires_at` taken from
`capture_before`; **one authorization per block, one capture, the remainder reversed, never two
authorizations stacked on one card** (Visa MIT authorizations are valid 4 days 18 hours;
Mastercard's integrity fees bite on authorizations neither cleared nor reversed in time);
at the block's end exactly the accrued amount is captured and the application fee recomputed to the
seconds actually accrued; the next block authorized only after the capture;
`authentication_required` surfaces as `RailError::NeedsPayer{session}`, `charge.failed` fires with
the next-action url and the flow pauses at once under the `attended` gate; the MIT terms text is
recorded on the payment method; Stripe's processing fee lands on the payee (merchant model) unless
the pipe says `rail_cost_payer: payer`, in which case the charge is grossed up and the surcharge note
is present.

### User Story 4 — A bank-debit payer is charged per window on the payee's account (P1)
**Acceptance**: with `charge` window `P1D`, one ACH Direct Debit PaymentIntent per payer–payee pair
per window on the payee's account for the window's accrual with the application fee; a failed debit
(`payment_intent.payment_failed`, a return code) pauses the pair's flows with `charge_failed`; the
60-day return note is on the pipe and in the payer's mandate text; the ledger books the window's
checkpoints against the charge id.

### User Story 5 — Disputes and refunds (P1)
**Acceptance**: a Stripe TEST dispute on a direct charge arrives as `charge.dispute.created` for the
connected account; Ever records it on the charge, fires `dispute.opened` and `dispute.evidence_due`,
and `GET /v1/disputes/{id}/evidence` exports the flow's segments, heartbeats, intervals, receipts and
the payer's accepted mandate text as the evidence pack; the payee is merchant of record and Ever
carries no negative-balance liability (asserted: no ledger row debits an Ever account on a direct-pipe
dispute); `POST /v1/charges/{id}/refund` issues a refund on the payee's account under the payee's
authority or the platform's mandate and reverses the application fee (`refund_application_fee`).

### User Story 6 — Webhooks are verified, deduplicated and replay-safe (P1)
**Acceptance**: signature verification on the platform endpoint and the Connect endpoint (events of
connected accounts carry `account`); thin events; duplicate deliveries produce one effect;
out-of-order events reconcile; a 3-day-late event is handled; the mirror check (ledger versus the
Balance API and the charge list per connected account) runs daily and opens a reconciliation case on
a mismatch above one minor unit.

### User Story 7 — Conformance (P1)
**Acceptance**: the rail passes the contract conformance suite (`docs/06 §7`) against Stripe TEST
nightly for the direct-pipe methods; the neutrality grep finds no Stripe type in any `pub` item
outside `rail-stripe`.

### Edge cases
A payee whose Standard account is in a different country from the platform (direct charges work;
the application fee is settled in the account's currency — non-USD accounts are refused);
`capture_before` shorter than the block (block shortened at validation); a payer card declined
mid-block for the re-authorization (capture the finished block, pause before the next); a dispute
after a refund; Stripe's rate limit (25 req/s in TEST, 100 live — batches sized for TEST); a payee disconnecting during an authorized block (capture, then pause); card brand change
voids MIT consent (re-setup session).

## Functional Requirements
- FR-050 `rail-stripe` implementing **`MerchantPayeeRail`** (the direct-pipe trait: Standard OAuth
  connect, clone payment method, create direct charge with `Stripe-Account`, mirror balance),
  `FundingRail` (balance pipes, later), `RailEvents`; `economics(method)` — one table per payment
  method (card, US bank debit, and later cash balance and Link, each with its own fee and finality) —
  from a **dated pricing fixture** (`fixtures/stripe-pricing-2026-10-31.json`) with a monthly manual
  check recorded in the fixture's date — never a test that scrapes the pricing page.
- FR-051 **The direct-pipe charge job**: per flow, per block (`reserve`: authorize → capture →
  re-authorize) or per payer–payee pair per window (`charge`), on the payee's account, with the
  application fee computed from the per-second fee and the seconds booked; idempotency `blk:{flow}:
  {block}` and `win:{pipe_party}:{window}`; ledger mirroring of every charge against the checkpoints
  it carries; the mirror check against the Balance API (doc 06 §5.1). *(The settlement window of the
  balance pipes — per payer draw/capture, then per payee credit with `transfer_group`, `rail_schedule`
  or `ever_triggered` payout control — is spec 010 FR-101.)*
- FR-052 Hosted sessions: payment-method setup (SetupIntent / ACH mandate on the platform customer),
  the Standard OAuth connect start and callback, re-authentication on `NeedsPayer`.
- FR-053 Event ingestion: verify (platform and Connect endpoints), dedupe by event id, map to
  `RailEvent`, jobs for effects; the Balance API mirror refresh.
- FR-054 `kyc-stripe` plugin: standing from the connected account's `charges_enabled`,
  `payouts_enabled` and `requirements`; never stores documents; on `stripe_direct` Stripe hosts KYC
  and the payee is Stripe's direct customer.
- FR-055 **Stripe platform profile**: the written description of the `stripe_direct` funds flow
  (Standard accounts, direct charges, application fees, no held money), kept with a dated reading of
  Stripe's Connect and restricted-business terms; the pre-approval ask for the balance pipes belongs
  to spec 010.
- FR-056 Daily mirror reconciliation per connected account (Balance API, charges, application fees)
  and the platform's own balance (application fees only).
- FR-057 **Tax on `stripe_direct`**: Stripe files the payee's 1099-K for card-settled volume
  (`fees.payer = account`); whether it also covers ACH debits is **unverified**, so Ever gives every payer a per-payee annual statement split by
  instrument and the payer files 1099-NEC for the rest; Ever files nothing; `on_missing_tin: pause`
  is the **only** tax mode on this pipe (`withhold` is impossible — the payee's own merchant account
  cannot withhold from itself); surcharging (`rail_cost_payer: payer`) is **off by default** and, when
  a payee turns it on, credit-cards-only, blocked in the states that restrict it and subject to the
  acquirer's 30-day notice. *(The `tax-forms` / `tax-withholding` plugins for balance pipes are spec
  010 FR-106.)*
- FR-058 **Fraud features of the rail (MVP subset)**: a 3DS challenge forced on the
  first authorization of every new card and merchant-initiated marking under the mandate afterwards;
  `funding`, `country` and `regulated_status` read on every card and fed to the velocity rules and the
  prepaid block; Radar on the payee's account (the connected account's own rules) and Radar for
  platforms on the platform customer with reject reasons passed back; Turnstile on the card-save
  page; velocity caps per spec 003 FR-028. *(Payout-destination controls, card-connect tiers and
  Financial Connections name matching belong to the balance pipes — spec 010.)*
- FR-059 **PCI posture on the rail**: hosted fields only (Elements for card-save,
  Stripe's hosted OAuth for connect); Stripe's CSP directives in the hosted-page template; Stripe's AOC
  and responsibility matrix stored as the FAQ 1588 confirmation; the weekly page-integrity job over
  every page that embeds Stripe; Stripe's IP allow-list on inbound webhooks.

## Plugin surface
T4 `rail-stripe`, `kyc-stripe`; uses `ever-pay-rail-api` (`MerchantPayeeRail` beside
`PartyAccountRail`; `economics(method)`), `ever-pay-identity-api`.

## Out of scope
Balance pipes on Stripe (cash-balance prefund with funding instructions, settlement windows,
Ever-created Express accounts, transfers, Ever-triggered payouts, trust tiers, card-connect payouts,
instant payouts by Ever, tax forms and withholding) — spec 010; Treasury/FBO prefunding (010);
stablecoin balances (011); payouts through other providers (010).
