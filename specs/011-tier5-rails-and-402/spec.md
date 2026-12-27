# Feature Specification: 011 — Digital dollars, native streaming rails, the 402 method (outline)

**Feature Branch**: `011-tier5-rails-and-402` · **Status**: outline, not built

**Input**: `docs/06` §6, `docs/08` §9, `docs/11` §6, `docs/13` §5.

## Scope
- `rail-usdc`: digital-dollar deposits and payout destinations owned by a licensed provider (for
  example Stripe's Treasury stablecoin balances once open to platforms); Ever never
  receives, converts or transmits a crypto order; plain English on every surface. A stablecoin pay-in
  to Ever as an agent "deposit" is prepaid value held by Ever and is `PREPAY_TO_EVER` (doc 11 §1.1),
  not a Level 0 funding.
- `rail-mpp`: Stripe/Tempo Machine Payments sessions as a `StreamingRail` (open/set_rate/close;
  checkpoint = settlement = payout).
- `rail-x402`: the `batch-settlement` scheme on digital-dollar networks (`upto` is explicitly not for
  streaming); facilitator verify/settle.
- `agent-402` plugin: the MPP method **`ever`** (charge, session, subscription —
  a subscription is **a schedule of one-off payments, one per calendar month**, never a flow with
  `per: "month"`; `draft-ever-charge-00` and `draft-ever-session-00` proposed to `tempoxyz/mpp-specs`,
  text kept in this repo; Ever-signed JWS **flow credentials**, JWKS, `Payment-Receipt`,
  `payment-need-funding` SSE event) shipped as `@ever-pay/mppx-ever` and the `mpp-ever` crate; the x402
  **`ever:402` `batch-settlement` binding** with Ever's facilitator (`/supported`, `/verify`, `/settle`
  = checkpoint) at `pay-x402.ever.co`, `offer-and-receipt` and `payment-identifier` extensions, RFC
  9421 agent signatures; `x-payment-info` offers in the OpenAPI document and `llms.txt` (one price,
  written one way: a decimal amount per unit of time); `ever-pay validate-402` wrapping `mppx
  validate`; signed checkpoint receipts; mandates exported as SD-JWT with the `ever_rate_budget`
  constraint; optional UCP payment handler `co.ever.pay`. The facilitator never holds funds (Level 0).
- The **`auth-capture` escrow binding** is Ever holding money for two parties: it ships **behind the
  `ESCROW` flag** (doc 11 §1.1, C33), off by default, and its `authorize` must map to a hold at the
  holder (an authorization on the payer's instrument against the payee's own account), never to an
  Ever balance.
- Agent and API payees on the direct pipes: an agent operator's software or API service billed by
  the second is exactly what the **`polar_usage` pipe** (spec 013) is for — software and digital
  services only (Polar's AUP prohibits human services) — beside `stripe_direct`.
- `rail-ever` design spike for $EVER, gated on the decision to launch the currency and on doc 11 C8's
  answer; "Ever Credits" bought by card are `PREPAY_TO_EVER`.
- W-2 daily-cadence pilot: spec 012.

## Functional Requirements
- FR-110 `rail-usdc` deposit and payout via a licensed provider; `DIGITAL_DOLLAR_CUSTODY` stays off;
  vocabulary lint over every new surface.
- FR-111 `rail-mpp` as a `StreamingRail`; engine-versus-rail agreement to the nanominor.
- FR-112 `rail-x402` `batch-settlement` on digital-dollar networks; facilitator verify/settle.
- FR-113 The MPP method `ever` (`charge`, `session`, `subscription` as a monthly schedule of one-off
  payments) in `@ever-pay/mppx-ever` and `mpp-ever`; the JWS flow credential and JWKS; `Payment-Receipt`;
  `payment-need-funding`; the method texts proposed upstream and kept in-repo.
- FR-114 The x402 `ever:402` binding and Ever's facilitator (`/supported`, `/verify`, `/settle` =
  checkpoint; `transaction` is a `chk_…`); RFC 9421 `ever-agent-auth`; the ledger assertion that the
  facilitator holds no balance.
- FR-115 `x-payment-info` offers on every priced OpenAPI operation and in `llms.txt`; `ever-pay
  validate-402`.
- FR-116 Mandates exported as SD-JWT with `ever_rate_budget`; agentic-token hand-offs where they
  apply (Visa, Mastercard, Amex); the optional UCP handler `co.ever.pay`.
- FR-117 The `auth-capture` escrow binding behind `ESCROW`, mapping `authorize` to a hold at the
  holder, never to an Ever balance.
- FR-118 `rail-ever` design spike ($EVER): a funding source, a payout destination, possibly a
  streaming rail; "Ever Credits" as `PREPAY_TO_EVER`.
- FR-119 Reserved.

## Standing tests
Engine accrual equals the rail's reported flow to the nanominor on a streaming rail; neutrality;
vocabulary lint over the new surfaces; a 402-gated example service paid by an agent under a mandate;
the facilitator's ledger assertion (no Ever balance) with a known-dirty control.
