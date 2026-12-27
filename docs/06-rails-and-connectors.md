# 06 — Rails and connectors: the plugin seam to the outside money world

*Provider prices and limits as published on 2026-10-31 unless marked.*

> A **rail** is a plugin that connects Ever Pay to a provider or network. Every rail declares its
> **economics** — minimums, fixed and proportional cost, finality, request budget, whether it can
> stream — and the policies read those numbers instead of hard-coding any provider. The acceptance
> test, stated as a property: *if the contract mentions a Stripe type, a
> PaymentIntent status or a seven-day hold window, it is wrong.*

---

## 1. The contracts, and one economics struct per method

```rust
// crates/contracts/rail/src/lib.rs — deps: ever-pay-core, serde, async-trait, time. Nothing else.

/// What one rail method costs and promises. Read by policies; never hard-coded anywhere else.
/// One rail has several methods with different prices and promises (card, bank debit, cash balance,
/// instant bank payment), so economics are declared PER METHOD, never once per rail.
pub struct RailEconomics {
    pub currency: Currency,
    pub min_amount: Money,                 // smallest movement the rail accepts (Stripe USD: 50 minor)
    pub min_draw: Money,                   // smallest settlement draw/capture/charge worth making: a window below it rolls
                                           // forward as `unsettled`; forced at flow close by bundling across the payer's flows;
                                           // a residue below `min_amount` is absorbed by Ever, bounded and logged
    pub max_amount: Option<Money>,
    pub fixed_fee: Money,                  // per crossing
    pub proportional_bps: u32,             // basis points
    pub fee_cap: Option<Money>,            // e.g. ACH debit capped at $5 — makes the fee cadence-sensitive above the cap (§3)
    pub availability: Availability,        // when the money is USABLE at the holder: Immediate | Delayed{seconds}
    pub reversal: Reversal,                // when the rail can no longer TAKE IT BACK: None | WithinWindow{days} | Disputable{days}
                                           // — the two fields answer two different questions; `final_at` derives from `reversal` only
    pub request_budget_per_second: Option<u32>,   // live budget; the rail also reports its test-mode budget (Stripe TEST: 25 req/s vs 100 live)
    pub authorization_horizon: Option<Duration>,  // how long a reservation lives (Visa MIT 4 d 18 h; others 7 days); None if the method cannot reserve
    pub native_streaming: bool,
}

/// Money IN: how a payer's runway becomes real.
#[async_trait]
pub trait FundingRail: Send + Sync {
    fn id(&self) -> &'static str;
    fn economics(&self, method: FundingMethod) -> RailEconomics;
    fn methods(&self) -> &[FundingMethod];   // Prefund | Reserve | Charge | Deposit
    /// Instructions a payer follows to push money (bank details, a digital-dollar destination). Idempotent.
    async fn prefund_instructions(&self, payer: &PartyRef, currency: Currency) -> Result<Instructions, RailError>;
    /// Current prefunded, payer-owned balance at the holder. The engine never guesses this.
    async fn prefunded_balance(&self, payer: &PartyRef, currency: Currency) -> Result<Money, RailError>;
    /// Authorize (do not take) `amount` on a saved source. Returns the authorization and its expiry.
    async fn reserve(&self, req: ReserveRequest) -> Result<Reservation, RailError>;
    /// Adopt an authorization another system already holds (an Ever Now checkout hold) as this flow's
    /// reservation. The adopted hold keeps ITS expiry: the engine re-authorizes before it (with the
    /// grace in §3.1) or pauses the flow at the block end if it cannot.
    async fn adopt_reservation(&self, req: AdoptReservationRequest) -> Result<Reservation, RailError>;
    /// Take `amount` (≤ reserved) from a reservation; the remainder is released.
    async fn capture(&self, req: CaptureRequest) -> Result<Funding, RailError>;
    /// Release an unused reservation.
    async fn release(&self, reservation: &RailRef) -> Result<(), RailError>;
    /// Pull `amount` outright from a saved source (card or bank debit), off-session.
    async fn charge(&self, req: ChargeRequest) -> Result<Funding, RailError>;
    /// Draw `amount` from the payer's prefunded balance into the platform's position for settlement.
    async fn draw(&self, req: DrawRequest) -> Result<Funding, RailError>;
    /// Return unspent money to the payer.
    async fn refund(&self, req: RefundRequest) -> Result<RefundOutcome, RailError>;
    /// Hosted page to add or re-authenticate a funding source. Ever Pay never sees card data.
    async fn source_setup_session(&self, payer: &PartyRef, ret: ReturnTo) -> Result<HostedSession, RailError>;
    /// The same rail as a streaming rail, if it is one (Tier 5). `None` for every current rail.
    fn as_streaming(&self) -> Option<&dyn StreamingRail> { None }
}

/// Money OUT: how a payee's balance leaves.
#[async_trait]
pub trait PayoutRail: Send + Sync {
    fn id(&self) -> &'static str;
    fn economics(&self, speed: PayoutSpeed) -> RailEconomics;     // Standard | Instant
    /// Hosted onboarding (identity verification is the rail's, never Ever Pay's).
    async fn onboarding_session(&self, payee: &PartyRef, ret: ReturnTo) -> Result<HostedSession, RailError>;
    async fn standing(&self, payee: &PartyRef) -> Result<PayeeStanding, RailError>; // CanReceive | NeedsOnboarding | Restricted
    /// Move settled money from the platform's position to the payee's own position at the holder (free on Stripe).
    async fn credit(&self, req: CreditRequest) -> Result<Credit, RailError>;
    async fn reverse_credit(&self, req: ReverseCreditRequest) -> Result<(), RailError>;
    /// Send money from the payee's position to their destination (`ever_triggered` pipes only).
    async fn payout(&self, req: PayoutRequest) -> Result<Payout, RailError>;
    async fn payout_status(&self, payout: &RailRef) -> Result<PayoutStatus, RailError>;
    /// Quote a payout before taking it (instant fee, FX). Valid until `expires_at`.
    async fn quote(&self, req: QuoteRequest) -> Result<Quote, RailError>;
}

/// THE MVP SHAPE — "the payee is the merchant" (`stripe_direct`, `polar_usage`): the payee is the
/// provider's own customer; Ever creates charges ON THE PAYEE'S ACCOUNT from the payer's saved method,
/// takes its fee as the provider's application fee, and only reads the payee's balance and payouts.
/// Nothing in this trait moves money into or out of a position Ever controls.
#[async_trait]
pub trait MerchantPayeeRail: Send + Sync {
    fn id(&self) -> &'static str;
    /// Connect the payee's existing account at the provider, or create one, through the provider's
    /// hosted flow (Stripe: Standard account OAuth). Ever stores the account id, never documents.
    async fn connect_session(&self, payee: &PartyRef, ret: ReturnTo) -> Result<HostedSession, RailError>;
    /// Make the payer's saved method usable on the payee's account (Stripe: cross-account
    /// payment-method sharing + a customer on the connected account). Idempotent per (payer, payee).
    async fn share_source(&self, payer: &PartyRef, payee: &PartyRef, source: &RailRef) -> Result<RailRef, RailError>;
    /// Authorize / capture / charge ON THE PAYEE'S ACCOUNT, with `application_fee` for Ever (and the platform).
    async fn reserve_on(&self, payee: &PartyRef, req: ReserveRequest) -> Result<Reservation, RailError>;
    async fn capture_on(&self, payee: &PartyRef, req: CaptureRequest) -> Result<Funding, RailError>;
    async fn charge_on(&self, payee: &PartyRef, req: ChargeRequest) -> Result<Funding, RailError>;
    /// The payee's own balance and payouts, as the provider reports them (mirror only).
    async fn merchant_balance(&self, payee: &PartyRef, currency: Currency) -> Result<Money, RailError>;
    async fn merchant_payouts(&self, payee: &PartyRef, since: Cursor) -> Result<(Vec<Payout>, Cursor), RailError>;
    /// Transfer a platform account's share of the application fee to its own connected account (each window).
    async fn transfer_app_fee(&self, req: PartyTransferRequest) -> Result<Transfer, RailError>;
}

/// Rare: a rail that moves money continuously by itself. Default-unsupported.
#[async_trait]
pub trait StreamingRail: FundingRail + PayoutRail {
    async fn open_flow(&self, req: OpenFlowRequest) -> Result<RailFlow, RailError>;
    async fn set_rate(&self, flow: &RailRef, rate: Rate) -> Result<(), RailError>;
    async fn close_flow(&self, flow: &RailRef) -> Result<Money, RailError>;  // exact amount that flowed
}

/// Every rail also:
pub trait RailEvents {
    fn verify_notification(&self, headers: &Headers, body: &[u8]) -> Result<RailEvent, RailError>;
    async fn poll(&self, cursor: Option<Cursor>) -> Result<(Vec<RailEvent>, Cursor), RailError>;
}
```

### 1.1 The Level 0 shapes: the payee as merchant, and party account · party balance · transfer · payout schedule
Two shapes keep Ever out of the money at Level 0, and the pipe (doc 02 §7.4) names which one a flow
uses.

**The lightest shape — the payee is the merchant** (`MerchantPayeeRail`, the MVP pipe
`stripe_direct`): the payee has their own account at the provider as an ordinary merchant (a Stripe
**Standard** account connected by OAuth), the payer's saved method is shared onto that account, and
Ever creates the charges there with its fee as the application fee. There is no transfer and no
platform transit at all: the money goes from the payer's card or bank straight into the payee's own
balance, and the provider's own payout schedule — the payee's, set in the provider's dashboard —
releases it. To the provider it is a plain Connect platform with Standard accounts, direct charges
and application fees, the pattern with the least scrutiny (no custody, no payout control); it is
expected to need no restricted-business approval. Polar fits the same shape as a merchant of record
(`polar_usage`: Ever feeds the usage meter, Polar bills and pays).

**The prefunding shape** (`PartyAccountRail`, the balance pipes; later). A provider can run a
prefunded Level 0 pipe only if it has **an account per party at the provider, a balance owned by that
party, a transfer between two parties' balances, and a payout schedule the payee owns.** Stripe
Connect fits it (connected accounts; the transfer passes through the platform balance for minutes,
and a customer cash balance in the payer's name lives on Ever's platform account — the shape whose
note says so), **Moov** fits it natively (an account and wallet per party; wallet-to-wallet transfers
are immediate and need no platform transit), and European providers with a balance account or
e-wallet per party fit it too. Merchant-of-record vendors, payfac programmes, mass-payout vendors
and orchestration layers do not, which is why they are not Level 0 rails (§4). The contract names the
shape explicitly:

```rust
/// A rail that can hold a balance for each party under its own licence (a prefunded Level 0 pipe requires this).
#[async_trait]
pub trait PartyAccountRail: FundingRail + PayoutRail {
    /// Create or adopt the party's own account at the provider (payer or payee). Idempotent.
    async fn party_account(&self, party: &PartyRef, role: PartyRole) -> Result<RailRef, RailError>;
    /// The party's own balance at the provider, as the provider reports it.
    async fn party_balance(&self, party: &PartyRef, currency: Currency) -> Result<Money, RailError>;
    /// Move money from one party's balance to another's. On Stripe this is draw/capture + transfer
    /// inside one window (1 + k calls for k payees); on Moov a single wallet-to-wallet transfer.
    async fn transfer(&self, req: PartyTransferRequest) -> Result<Transfer, RailError>;
    /// Payout control per pipe (doc 02 §7.5): `RailSchedule(daily|weekly|monthly)` leaves release to
    /// the provider's own schedule on the payee's account; `EverTriggered` sets the account to manual
    /// payouts so Ever's `payout-schedule` plugin releases money with `PayoutRail::payout`.
    async fn set_payout_control(&self, payee: &PartyRef, control: PayoutControl) -> Result<(), RailError>;
}
```

### 1.1a The European deltas: name verification and funding-instruction kinds
The same shape runs in the EU and the UK on the same `rail-stripe` adapter (Stripe Payments Europe,
Stripe UK), and European licensed providers with an account per party fit it too. Three things differ from the
US and are modelled in the contract, not left to the adapter:

- **The payee credential is an account number plus the account-holder's name as the bank holds it.**
  Since 2025-10-09 every euro credit transfer runs **Verification of Payee** (EPC VoP scheme) and
  every UK payment runs **Confirmation of Payee**; the provider is the payer PSP for a payout and
  returns one of `match · close_match · no_match · not_possible`. That result is a **state of the
  payout destination** (`PayoutDestination.name_check`, with the provider's suggested name), not a
  log line: `match` pays; `close_match` asks the payee to confirm or correct; `no_match` and
  `not_possible` hold and re-collect. Ever never opts out of VoP on bulk payout files, because the
  opt-out moves liability to whoever authorised. VoP already covers **every euro credit transfer,
  instant or not**, under the Instant Payments Regulation; the extension still to come is to
  **non-euro currencies** under the Payment Services Regulation (PSR), 24 months after it enters into
  force (≈ 2028–29).
- **A funding instruction carries the beneficiary name verbatim.** A payer pushing into their own
  balance at a provider-issued virtual IBAN or UK sort code gets `no_match` from their bank if they
  type "Ever" where the account is held in the provider's name (Stripe: "a beneficiary name that
  exactly matches your business name registered on Stripe"). `FundingInstruction.beneficiary_name` is
  stored per provider and currency and shown as the only thing to type.
- **Funding-instruction kinds** gain `sdd_mandate` (`core` or `b2b`), `bacs_mandate` and
  `vrp_mandate` (UK commercial Variable Recurring Payments through a UKPI-certified PISP) beside
  `bank_transfer` and `card`. A PISP is a **funding-instruction
  provider**, not a holder: it plugs in under `FundingRail` and never under `PartyAccountRail`.

The funding event is the provider's *arrival* webhook, never the instruction timestamp: an SCT Inst
push lands in seconds, a regular SCT next business day, and both are good funds on arrival (a SEPA
recall is a request the provider may refuse; UK FPS has no scheme recall). SDD Core carries an 8-week
no-questions refund right and Bacs an open-ended Direct Debit Guarantee, so both are modelled exactly
like the US ACH return window in doc 07 §3, with the Guarantee as unbounded.

### 1.1b Currency conversion seams
```rust
/// Tradable: the rail quotes and executes the conversion on its transfer leg (Stripe fx_quotes +
/// transfers). Never on a Stripe payout leg — Stripe does not support it
/// there. So a Level 0 pipe converts ON THE SETTLEMENT TRANSFER, once per window per payee, with the
/// quote stored on the transfer (`fx_point: transfer`); "convert once, at payout" exists only for
/// Level 1 pipes, where Ever's balance holds the money until the payout (`fx_point: payout`).
#[async_trait]
pub trait FxQuoteSource: Send + Sync {
    async fn quote(&self, req: FxQuoteRequest) -> Result<FxQuote, RailError>;      // lock: none | five_minutes | hour
    async fn execute(&self, quote: &RailRef, transfer: PartyTransferRequest) -> Result<Transfer, RailError>;
}
/// Informational: the reference rate the disclosure names (ECB mandatory; an hourly source optional).
#[async_trait]
pub trait FxReferenceSource: Send + Sync {
    async fn reference(&self, pair: Pair, at: Instant) -> Result<ReferenceRate, RailError>;   // carries source + as_of
}
```
All FX arithmetic is `Decimal` with one `round_half_even_to_minor(currency)` step; `Currency::exponent()`
is ISO while `Rail::payout_granularity(currency)` is the rail's (Stripe treats ISK, HUF, TWD, UGX
specially).

### 1.2 Rail-side stream semantics (doc 18)
Three stream ideas belong to rails, not to the engine: **retry** with backoff under a rail-scoped
idempotency key; **`exhaustMap`-shaped failover** — one in-flight attempt per settlement window, and a
new trigger while one is pending is ignored, never cancelled, because `switchMap` would cancel money in
flight; and **`poll_ready`** — a rail's request budget and limits act as backpressure on payouts and
settlements (the engine asks before it sends). A pool's split maps to `k` transfers under one
`transfer_group` (the settlement window id) or, on a rail with typed splits, to one payment with `k`
splits.

Design points:

- **Flow-marker generics and a transformer boundary**: each rail implements one
  `RailIntegration<Flow, Req, Resp>` per supported operation; the only file that knows a provider's
  JSON is its `transformers.rs`; unsupported operations fall through to a default that records a
  metric and returns `Unsupported`, never panics.
- **Opaque references** (`RailRef { rail, id }`) the core stores, echoes and compares, and **never
  parses**; idempotency keys namespaced by rail (`IdempotencyKey::scoped`) so a key replayed after
  a rail switch cannot become a second movement — both exactly as in Ever Now's payments contract.
- **Secrets as `Secret<String>`**, exposed only at the wire; typed per-rail auth structs.
- **Two implementations from day one**: `rail-stripe` and `rail-fake`. A seam with one
  implementation is not a seam. The fake rail scripts outcomes (decline, dispute, delayed finality,
  rate-limit) and is what every test and the sandbox run on.

---

## 2. Rail economics that matter (USD unless noted)

### 2.1 Funding (payer side)

| Rail / method | Cost | Minimum | Speed to usable | Reversal | Fits which funding mode |
|---|---|---|---|---|---|
| **Stripe bank transfer → customer cash balance** | **0.5%, capped $5** per applied transfer; incoming wire $15 | $0.50 per draw | Same/next business day (ACH credit), seconds on instant rails where the payer's bank supports them | US ACH credit: remitting bank may reverse within 5 days; otherwise final | **Prefund** — the primary employer rail |
| Stripe card, off-session | 2.9% + $0.30 (+1.5% intl, +1% FX) | $0.50 | Instant authorization; funds T+2 | Disputes up to ~120 days, $15 fee | **Reserve** (authorize block → capture) or arrears |
| Stripe ACH Direct Debit | 0.8%, cap $5 (T+4); 1.2% for T+2 | $0.50 | 2–4 business days | 60-day consumer return window; $4 failure fee | **Charge** to replenish a prefund; never the runway itself |
| Stripe Instant Bank Payments (Link) / Pay by Bank | 2.6% + $0.30 / 1.5% + $0.30 | $0.50 | Instant | Low | Replenish, where available |
| Stripe stablecoin pay-in (USDC on Base/Solana/Polygon/Ethereum/Tempo) | 0.8% (promotional to 2027-01-01) | $0.50; max $10,000 per transaction | Seconds | None | **Deposit** |
| Stripe SEPA Direct Debit (EU) — **B2B** scheme for business payers | €0.35 flat | €0.50 | presented one business day before the due date; Stripe makes funds usable after settlement (days) | **No refund right** for authorised debits; mandate registered at the debtor's bank | **Charge** to replenish; the pull of choice for business payers who insist on being debited |
| Stripe SEPA Direct Debit (EU) — **Core** scheme | €0.35 flat | €0.50 | presented one business day before the due date; usable after settlement | **8-week no-questions refund**; 13 months if unauthorised | Replenish only behind a reversal-window hold (doc 07 §3) — never the runway |
| Stripe Bacs Direct Debit (UK) | 1%, min 20p, cap £4 (since 2024-06-01) | £0.30 | 3 working days; AUDDIS lodgement + advance notice first | **Direct Debit Guarantee**: open-ended refund via the payer's bank, recovered by indemnity claim | Replenish behind a reversal-window hold; worse than SDD Core |
| **SCT Inst / regular SCT push into the payer's own balance** (Stripe unique IBAN DE/FR/IE/NL; other providers' vIBANs) | Payer's bank: parity with regular SCT since 2025-10-09 (typically €0 for consumers and SME tariffs); Stripe's EU bank-transfer fee not published on the pages read (US analogue 0.5% capped $5) | — | Seconds (SCT Inst, 35.6% of euro credit transfers in Q1 2026) **or next business day** (SCT) — reconcile on arrival, never on instruction | **Final on arrival**; recall is a request (10 banking days DUPL/TECH, 13 months FRAD/AC03/AM09) the provider may refuse | **Prefund — the primary European employer rail**; the beneficiary name must be the provider's exact string (VoP) |
| **UK Faster Payments push into the payer's own GBP balance** (Stripe sort code + account) | Payer's bank: free on business tariffs; provider fee as for SEPA | — | Seconds, 24×7; £1,000,000 scheme limit, lower bank limits | **No scheme recall**; best-efforts recovery between PSPs | **Prefund**; CoP runs on the payer's bank side |
| **Commercial VRP** (UK, UKPI Wave 1 live 2026-06-02 via certified PISPs; Wave 2 e-commerce unconfirmed) | Pence-level Access Fee set by a committee under the FCA/PSR; unpublished | — | Instant, irrevocable, no mandate paperwork after the one-time consent | None (credit push under a standing consent) | **Charge to replenish at the funding cadence** — behind a flag until a payer topping up its *own* e-money balance is confirmed as a Wave 1 use case |
| Open-banking single payment (PIS) | ≈ 0.3–1% all-in | — | Seconds, irrevocable | None | Replenish; consumer payers later (Wero/iDEAL checkout) |
| RTP / FedNow push from the payer's bank | $0.045 network fee (bank markup on top; Moov 0.95% min $0.50 cap $5) | — | Seconds, 24×7, $10M limit | None (credit push) | **Prefund** when the payer's bank can push on a schedule |
| SEPA Instant (EU) | Price parity with regular SCT since 2025 | — | ≤10 s | Recall procedure only | **Prefund** |
| USDC on Base (self-custodied, Tier 5) | ≈ $0.001 per transfer | — | Seconds | None | Deposit / native streaming |

### 2.2 Payouts (payee side)

| Rail | Cost | Speed | Notes |
|---|---|---|---|
| Stripe standard payout (Connect, platform pricing) | 0.25% + $0.25 per payout, plus $2 per monthly-active connected account | US T+2, UK/EU T+3 (7 days for new accounts) | Minimum payout $0.01 |
| Stripe **Instant Payout** (Connect) | **1%** (platform), min $0.50, max $9,999 per payout | ~30 minutes, 24×7 | Debit cards and eligible bank accounts; no US prepaid cards; card-funded balances eligible immediately, bank-debit-funded only after settlement |
| Stripe Transfer (platform → connected account) | **Free** | Immediate | Cross-border transfers from 0.25% |
| Stripe standard SEPA / FPS payout (Connect, EU/UK, platform pricing) | 0.25% + €0.10 per payout; €2 per monthly-active account; UK Global Payouts 0.05% above £1m/month | SEPA credit transfer on the account's schedule (next business day); FPS same day | The European **free rail** for payees; Stripe Payments Europe and Stripe UK must send SCT Inst by 2027-04-09, as every PI/EMI must |
| Stripe **Instant Payout** (Connect, EU/UK/DK/SE/NO) | **1%**, min €0.50 / 40p; max €9,999 | ≈ 30 minutes, 24×7 | To debit cards *or* bank accounts that support it (UK via FPS without a card); card-funded balances eligible at once, SDD-funded only after settlement; the payee's opt-in |
| **Push-to-card in the EU/UK** | — | — | **Not built.** SCT Inst and FPS reach the payee's existing IBAN or sort code in seconds at 0.25% standard / 1% instant (Stripe) or pence through a direct scheme participant; the US card-payout design has no European job |
| Moov wallet → wallet | free (no per-transfer fee listed); wallets $0.50 per active wallet per month; KYC $2.50 + $0.50/month per individual | Immediate | The payee's own Moov wallet is where the money rests between the cadences; daily sweep to bank by ACH (25¢ / 40¢ same-day) or instant bank credit 0.95% min 50¢ cap $5; **US only**; $500/month minimum |
| Moov RTP/FedNow/push-to-card | 0.95%, min $0.50, cap $5; deferred push-to-card $0.25 | Seconds / ≤30 min | $500/month minimum (Tier 3) |
| Stablecoin payout via Stripe Treasury stablecoin balance (USDC/OUSD, custodied by Bridge) | Not published | Seconds | US public preview; Treasury *for platforms* is US private preview |

### 2.3 Card-connect: pull from one card, push to another

The idea: nobody registers anywhere — the payer connects a card to pay
from, the payee connects a debit card to be paid into. The rails exist and are mature in the US: a
card **pull** is a Visa Account Funding Transaction or Mastercard Funding Transaction; a card **push**
is a Visa Original Credit Transaction or Mastercard Payment Transaction, landing in the account behind
the payee's debit card in under a minute (Visa, from April 2025; 99% of US bank accounts reachable).
Three facts shape what Ever Pay does with it:

- **A pull-from-A-to-pay-B program is network-licensed money transfer.** Visa approves such programs
  only for a licensed acquirer or a third party it sponsors, after reviewing the originator's licences,
  KYC and sanctions screening; published sponsor terms forbid using push-to-card
  "to pay payees on behalf of third parties"; and the networks state that an AFT "is not intended for
  paying goods and services". So Ever's pull is a **card purchase** (acceptance: Stripe 2.9% + $0.30,
  Moov IC+ 0.60% + 15¢) and its push is a **disbursement** — the Connect model this corpus already
  has. The literal AFT→OCT pair is sold by licensed money-transmitter programmes, and on those the
  money rests in **the platform's** settlement account between pull and push: **Level 1**.
- **The payee still identifies themselves.** The lightest receive-only tier collects
  name, email, phone, address, DOB and IP; every push is OFAC-screened; a US contractor owes a W-9 at
  the $2,000 1099-NEC threshold (tax year 2026). The card replaces bank-account details, not identity.
  The truthful claim is **"connect a debit card, confirm your name and address, get paid in minutes —
  no app, no bank login."**
- **The push is nearly free; the pull is the cost.** Network: OCT interchange $0.10 plus a 0.10%
  disbursement fee capped at 25¢; AFT on exempt debit 1.75% + 20¢, on regulated (Durbin) debit 0.05% +
  21¢ — the payer's card type is the biggest lever and is knowable per BIN. One card→card hop at
  $100: ~2.2% on Moov's financial-institution tariff, ~4.2% as a Stripe purchase plus 1% instant
  payout; at $2,000: 0.8% vs 3.9%. At $120/h, hourly pulls with daily instant pushes cost ~1.6% on
  Moov's capped fees and ~4.2% on Stripe's uncapped percentages.

**Design.** Card-connect is a **payee onboarding and payout option on top of the
Level 0 rails**, not a new money path: the payee tokenizes a debit card in the provider's hosted
field, the eligibility check (`instant` / Fast Funds) runs, and pushes follow the payee's payout
policy (Stripe Instant Payouts at 1%, min 50¢, max $9,999 today; Moov push-to-card at 0.95%, min
50¢, cap $5, with a 25¢ deferred option when `rail-moov` lands). The payer side stays card
*acceptance* in `reserve` or `arrears` mode with BIN classification so regulated-debit payers are
priced accordingly. The literal P2P pair (`rail-card-p2p` on a licensed P2P programme) is a **Level 1,
flagged** rail — built, off until a legal review confirms a sponsor-licensed P2P program keeps Ever
outside money transmission in the states it serves and the pull can be priced on
regulated-debit interchange rather than a flat 2.9%. Trust tiers for the reversible pull /
irreversible push pair are in doc 07 §3.3; they apply to `ever_triggered` pipes, since on a Standard
account the payee's card and payouts are their own Stripe matter.

### 2.4 Internal moves

| Move | Cost |
|---|---|
| Ever Pay checkpoint (ledger) | zero |
| Stripe transfer platform → connected account | zero |
| Draw from a payer's cash balance (one PaymentIntent per payer per settlement window; balance pipes) | 0.5% capped $5 — percent-only below the cap, **cadence-sensitive above it** (§3) |
| Direct charge on the payee's account (`stripe_direct`) | the payee's own Stripe card or ACH pricing (2.9% + $0.30; 0.8% capped $5), borne by the payee as merchant unless the pipe says `rail_cost_payer: payer` |

---

## 3. The fee math that decides cadences

**Ever's fee is not in this section.** It is a per-second amount on each flow — by default 0.5% of
the rate, shown as *"$0.000167 per second · $0.60 per hour on this flow"* and never as a percentage
on any surface — and it does not change with the cadence. What follows is the
**rail's** cost, a separate line at cost, paid by the party that chose the method (the payee as
merchant in `stripe_direct`; the payer in a prefunding pipe; a platform may absorb it).

Card at `2.9% + $0.30`: effective fee `f(A) = 0.029 + 0.30 / A`.

| Charge size `A` | Fee share | `$120/h` payer: block that produces `A` | `$30/h` |
|---|---|---|---|
| $0.50 (minimum) | 62.9% | 15 s | 1 min |
| $2 | 17.9% | 1 min | 4 min |
| $10 | 5.9% | 5 min | 20 min |
| $20 | 4.4% | 10 min | 40 min |
| **$50** | **3.5%** | **25 min** | 100 min |
| $120 | 3.15% | 1 h | 4 h |
| $960 | 2.93% | 8 h | 32 h |

Only the `$0.30` scales with the number of crossings; the percentage is invariant to slicing. A
card-funded flow at `$120/h` can be settled hourly at 3.15% and must not be settled oftener than
every ~25 minutes to stay under 3.5%. **A capped percentage rail is cadence-sensitive the other way
round**: the Stripe cash-balance draw (0.5% capped $5) costs the same per dollar at every window size
*below* a $1,000 draw and then the cap bites — a payer settled hourly at $120 pays 0.5%; settled
daily at $960, still 0.5%; settled weekly at $4,800, about 0.1%. So the hourly settlement window
stays the default (it keeps the payee's "arriving" money small and the exposure to one window), but
**daily is cheaper for any payer above about $1,000 a day** on a cash balance, and the policy editor
says so in words when a payer's outflow crosses that line.

Minimum viable settlement window on cards for the fee to stop dominating (`0.30 = 0.029·A`, i.e.
`A = $10.34`): **10.3 min at $60/h · 5.2 min at $120/h · 62 s at $600/h · 1.03 s at $10/s**. This is
the reason "every 10 minutes on a card" is a fine
*reserve* block but a bad *capture* cadence — and the reason a card block is **never shorter than one
hour** (doc 07 §1).

### 3.1 Hourly merchant-initiated authorizations: the scheme and velocity analysis
A card `reserve` that re-authorizes every hour is 720 merchant-initiated authorizations per payer per
month. Three things bite, none of them in the price list:

- **Scheme fees on authorizations released without capture.** Visa's misuse-of-authorization fee and
  Mastercard's processing-integrity fee apply to authorizations that are not cleared or reversed in
  time, and Stripe warns that the networks restrict authorizations "not intended for capture". The
  rule therefore is **one authorization per block, one capture, reverse the remainder at once, never
  stack** two open authorizations on one card. A `stripe_direct` block is one
  `PaymentIntent` with `capture_method=manual` on the payee's account, captured once for what accrued.
- **Issuer velocity declines.** Issuers decline cards that authorize too often; the hourly block is
  the floor, and the funding policy lengthens the block (2 h, 4 h) when a card has declined twice in
  a day, and switches to `charge` per window (one capture of yesterday's seconds) where the payer's
  trust allows.
- **Request budget.** Stripe's **test mode allows 25 requests/s** against 100 live; every rehearsal
  runs on TEST, so settlement is sized to 25 and the live budget is a configuration value read from
  `economics(method).request_budget_per_second`.

**The four edge cases, specified** (each has a ledger row in doc 05 §4.1):

| Case | What the rail does | What the engine does |
|---|---|---|
| **Partial capture** (accrued < authorized — the normal case) | `capture` for the accrued amount; Stripe releases the remainder on the capture | hold `posted` for the capture, `voided` for the rest; the next block is authorized in the same job |
| **Capture failure** (the issuer refuses to capture an authorized block — rare) | `capture` returns a decline; the authorization is reversed | no money moves; the flow pauses at the block end; the seconds stay in `due:P:E` as owed by the payer, shown to both; a `funding` row `failed` and a reconciliation case; the payer is asked to re-authenticate (`NeedsPayer`) |
| **Authorization expiring mid-block** (the adopted or long block outlives `authorization_horizon`: Visa MIT 4 d 18 h) | — | the engine re-authorizes **before** expiry with a grace of `max(10 min, 5% of the horizon)`, captures the old authorization for what has accrued so far, and never lets two authorizations overlap by more than the grace |
| **Re-authorization declined** while flows run | the new block's authorization is declined | the current block runs to its end (the money for it is authorized); the flow **pauses at the block end**, `reserve.declined` fires at once with the time left, and `on_underfunded` applies |

**The $120/h example in week one, under the defaults**: $120/h, 8 h/day,
card, new employer, new contractor, `stripe_direct`. The new-pair card cap is $2,000/day for 7 days
(not $200), so a $960 day fits with room; there is no payee reserve at T0; the money is the
contractor's own Stripe merchant proceeds, so Stripe's ordinary new-account payout timing applies
(first payout 7 days after the first charge, then the account's schedule), not an Ever hold. **It runs
all day from day one**: hour by hour the employer's card is authorized for $120 and captured for the
hour that ran; the contractor sees *"$119.40 billed to Acme this hour · in your Stripe balance"*;
their first Stripe payout lands on day 7 and daily after that if they set it so.

---

## 4. Tiers — which rails, in what order

| Tier | Rails | Why | When |
|---|---|---|---|
| **0** | `rail-fake` | The second implementation that makes the seam real; scripted outcomes for tests and sandbox | built |
| **1** | `rail-stripe`. **MVP = Standard accounts + direct charges** (`stripe_direct`): the payee connects a Standard account by OAuth (`losses: stripe`, `fees: account`, full dashboard, no platform controls — the SaaS pattern Stripe itself recommends), the payer's saved card or `us_bank_account` is cloned to that account (the only two method types Stripe clones; one clone per charge), charges are direct `PaymentIntent`s on the payee's account with `application_fee_amount`, the payee's own Stripe payouts and Instant Payouts release the money, Ever mirrors the balance. **Later balance pipes on the same adapter:** cash-balance prefund (bank transfer), card reserve/charge on the platform, ACH debit replenish, SEPA/Bacs debit, stablecoin pay-in; Express / Accounts v2 payees, transfers, standard and instant payouts, 1099 e-file. **EU + UK on the same adapter with three deltas**: funding instructions are a unique IBAN (DE/FR/IE/NL) or GB sort code with the beneficiary name verbatim for VoP/CoP; off-session pulls are SDD **B2B** or Bacs, with SDD Core/Bacs behind the reversal-window hold; payouts are standard SEPA/FPS by default (0.25% + €0.10) with Instant Payouts (1%, min €0.50/40p) as the payee's opt-in; EU/UK `stripe_direct` payers need the SetupIntent created `on_behalf_of` the connected account for SCA | One provider covers every funding mode and every payout speed in all 27 EU states, the UK, CH/NO/LI, US, CA and AU under its own licence, self-serve, published pricing, audited safeguarding; cost floor €2 per active account per month (balance pipes; a Standard account costs the platform nothing) | first: `stripe_direct` (US) · later: balance pipes; EU/UK with multi-currency |
| **1b** | `rail-polar`: the `polar_usage` pipe — the payee is a Polar seller (organization), Ever feeds Polar's usage meter with the seconds per window, Polar bills the payer on **its** billing cycle and pays the seller on **its** terms (manual withdrawal, 7-day settlement delay, reserves up to 120 days) as merchant of record | A second provider for the same "payee is the merchant" shape, with tax handled by the MoR. **Software, API and agent payees only** (Ever One compute, Ever Ops agents): Polar's AUP (effective 2026-10-01) prohibits "Human services" and selling others' services against upfront payment, and its Terms define the Product as software or digital content — so human contractor time, including Ever Now, stays on `stripe_direct` | next |
| **2 (US, flagged)** | `rail-moov`: an account and wallet per party, ACH-debit prefund into the payer's own wallet, **immediate wallet-to-wallet transfers** (no platform transit), per-account daily sweeps, instant bank credit (RTP/FedNow, 0.95% min 50¢ cap $5), push-to-card, hosted onboarding, OpenAPI (no Rust SDK — generate) | A native account-per-party model for a prefunded Level 0; US-only by contract; $500/month minimum; funds pooled at partner banks, uninsured — **gate: Moov's licensing letter and confirmation that contractors can cash out their own wallet without per-payee underwriting** | later |
| **2** | **A second Level 0 rail per corridor (EU, UK, APAC), once a quote beats Stripe's 0.25% + €0.10 payout and €2 account fee at the integrator's volume**: a licensed bank, EMI or payment institution with an account per party, SCT Inst / FPS payouts and pay-in instructions with VoP/CoP handling; payee-side providers with cheap SDD and Pay by Bank; a bank-debit provider for SDD/Bacs/ACH replenishment. **Funding-instruction providers (`vrp_mandate`, PIS), not holders**: UKPI-certified PISPs | Rail plurality per corridor; licensed holders where Stripe's price, FPS/SCT Inst nativeness or branded-account need falls short | later |
| **3** | Direct US bank rails behind virtual accounts, and further European holders | Direct US bank rails at scale are **Level 1+** programmes (Ever is the account holder), so they wait for the flag and the licences (doc 11 §9) | later |
| **4** | Further payout providers and FX corridors payees ask for; an orchestration rail (§4.1) and `rail-card-p2p` (§2.3) | Payout destinations payees ask for — **all platform-funded, i.e. Level 1**: the platform pays from its own balance, so each is a **Level 1 rail: built, flagged on `EVER_PAY_HOLDING=platform`, off until the licences allow** | built, flagged |
| **5** | `rail-usdc` (self-custodied, or Stripe's stablecoin rails), `rail-x402` (`upto`, `batch-settlement`), `rail-mpp` (Stripe/Tempo sessions) | The only rails where settling every few minutes costs less than running a ledger; native streaming; agents | later |
| **Not rails** | Orchestration layers (hold nothing, pay no one); processors without payee onboarding; payfac programmes (platform-held); merchant-funded payout services; card-issuing-only APIs; business-banking APIs over the business's *own* account or core-banking software for banks (no account per third party); consumer wallet checkouts (not a pull mandate) | — | — |
| **Fee billing, not rails** | Merchant-of-record vendors | Under an MoR the buyer pays the MoR, which pays **the platform**, so Ever would hold payer money (the inverse of Level 0). The category fits one Ever use: **billing Ever Pay's own fees to integrators with tax handled** — a plugin seam, `fees-billing`, with two providers both built: `fees-stripe-billing` (Stripe Billing + Stripe Tax, Ever as merchant) and `fees-polar` (Polar as merchant of record); which one a deployment uses is configuration. Polar as a **payee's** MoR is a different thing and is the `polar_usage` pipe above | — |

**State gating for the prefunding shapes.** The cash-balance and destination-charge pipes rely on the
US state **agent-of-payee** exemption, which about 13 jurisdictions lacked as of September 2024 (AL,
AK, DE, DC, FL, MS, NJ, NM, OK, OR, RI, UT, WY; Massachusetts added one from 2026-01-01). Those pipes
carry a state table in configuration and refuse payers or payees in a non-exemption state until a
legal review says otherwise. `stripe_direct` has no such gate: Ever neither accepts nor transmits funds
in it.

### 4.1 Orchestration layers
A payment orchestration layer covers what a payer-side `FundingRail` needs — saved card and
bank-debit mandates, off-session merchant-initiated charges, manual and multiple capture, incremental
authorization — but not the rest of Level 0: no hosted onboarding of connected accounts, no
standalone transfer per settlement window, no payee payout-schedule control and no cash-balance
object. Those are exactly the `PartyAccountRail` and `PayoutRail` calls, so an orchestration rail
would be a second Stripe integration beside the first. The funds flow is also **single-provider by
construction**: money charged on processor X cannot be transferred to a payee's account at provider Y
without someone taking custody in between — the Level 1 question, not a connector question.
Orchestration therefore adds a hop but no reach at Level 0, and it adds services to run and PCI scope
for every self-hoster.

So Ever Pay runs on **direct rail plugins** (`rail-stripe`, then `rail-moov`, …), each implementing
the full party-account shape, because each provider's marketplace primitives are closed-loop. The
rail design includes a capability matrix per rail (`RailCapabilities`), a payout state machine in
which "payee not onboarded" is its own state, and webhook verification with event-id idempotency.
**Later, behind the Level 1 flag:** an optional orchestration rail as a **FundingRail only** (local payment
methods, auth-rate routing, retries) once custody decouples pay-in from payout, with an external card
vault so self-hosters stay at SAQ A. **`async-stripe`** 1.0.0-rc.10 (2026-10-26, weekly OpenAPI
codegen, modular crates incl. `stripe-connect`, `stripe-treasury`, `stripe-webhook`) is the Stripe
client; an exact release candidate is pinned behind the rail trait.
---

## 5. The Stripe mapping (Tier 1), method by method

### 5.0 The MVP mapping — `stripe_direct`, the payee is the merchant (`MerchantPayeeRail`)

| Contract | Stripe | Where the Stripe-specific fact stops |
|---|---|---|
| `connect_session` | Connect **OAuth** for a **Standard** account (`/oauth/authorize` → `stripe_user_id`): the payee connects an existing Stripe account or Stripe hosts the creation and KYC; `losses: stripe`, `fees: account`, full dashboard, no platform controls. Ever stores `acct_…`, never a document | the payee is Stripe's direct customer with Stripe's own payouts, Instant Payouts, disputes and 1099-K |
| `share_source` | the payer's saved method lives on a Customer on **Ever's** platform account (SetupIntent, `usage=off_session`, hosted Payment Element — SAQ A); for each pipe to a payee Ever clones it to the connected account (`POST /v1/payment_methods` with `customer` + `payment_method`, `Stripe-Account: acct_…`) and creates the payer as a Customer there. Only **cards and `us_bank_account`** clone; **one clone per charge**; EU/UK payers: the SetupIntent is created `on_behalf_of` the connected account so SCA holds | the payer saved one method once |
| `reserve_on` | `PaymentIntent` on the payee's account (`Stripe-Account`), `capture_method=manual`, `off_session=true`, `confirm=true`, `application_fee_amount` = per-second fee × the block's seconds, for the block (default 1 h); `Reservation.expires_at` from `capture_before` (Visa MIT 4 d 18 h; others 7 days). **One authorization per block, never stacked** (§3.1). The MIT terms on file say how the amount is determined (rate × seconds, up to the block) and how to cancel | the hold horizon is a returned fact |
| `capture_on` | `POST /v1/payment_intents/{id}/capture` on the payee's account with `amount_to_capture` = seconds that ran × rate and `application_fee_amount` recomputed for those seconds; the remainder is released by the capture | — |
| `charge_on` | `PaymentIntent` `confirm=true off_session=true` on the payee's account for the window (bank debit: once a day, `us_bank_account`, with the mandate that extends to charges by connected accounts and discloses variable amounts; cards: `charge` mode where trust allows) | the mandate text is Stripe's; the 7-day advance notice of a varying debit is Ever's job (doc 07 §1) |
| `merchant_balance` | `GET /v1/balance` with `Stripe-Account` — the payee's own available and pending; mirrored into `mirror:stripe:E` | a `Money`; Ever never moves it |
| `merchant_payouts` | `payout.*` events on the connected account (`Connect` webhook endpoint) and `GET /v1/payouts` with `Stripe-Account`; Instant Payouts the payee triggers in their own dashboard appear here too | mirror only; Ever links to the payee's Stripe dashboard for the schedule |
| `transfer_app_fee` | the application fee lands in Ever's platform balance; each window Ever `POST /v1/transfers` the platform account's share to the integrator's own connected account (`transfer_group = stl:{window}`) | only Ever's own fee stays in Ever's balance |
| disputes | `charge.dispute.created` on the payee's account; Ever attaches evidence (segments, heartbeats, the flow's terms) through `POST /v1/disputes/{id}` with `Stripe-Account`; `application_fee.refunded` reverses Ever's fee in the ledger | the payee is the merchant of record; Ever carries no negative-balance liability |
| surcharge (`rail_cost_payer: payer`) | the charge is grossed up by Stripe's fee; **off by default**: Visa caps surcharges at 3%, credit only, after 30 days' acquirer notice, and about ten US states restrict them | — |

### 5.1 The balance-pipe mapping (`PartyAccountRail`; later)

| Contract | Stripe | Where the Stripe-specific fact stops |
|---|---|---|
| `economics(method)` | the table in §2, as constants in the plugin per method (card, `us_bank_account`, `customer_balance`, Link), refreshed by a monthly manual check against a dated fixture | inside `rail-stripe` |
| `prefund_instructions` | `POST /v1/customers/{id}/funding_instructions` (US ACH + wire; EU IBAN; GB sort code; MX CLABE) — returns the same instructions on every call | the payer sees bank details, nothing else |
| `prefunded_balance` | `customer.cash_balance.available.usd`; `customer_cash_balance_transaction.created` events (`funded`, `applied_to_payment`, `refunded_from_payment`, `return_initiated`) | the engine reads a `Money` |
| `reserve` | `PaymentIntent` `capture_method=manual`, `off_session=true`, `confirm=true` on the saved card; `Reservation.expires_at` from `charge.payment_method_details.card.capture_before` (Visa MIT: 4 days 18 hours; others 7 days) | the hold horizon is a returned fact, never a constant |
| `capture` | `POST /v1/payment_intents/{id}/capture` with the accrued amount (≤ authorized); remainder released | — |
| `release` | `POST /v1/payment_intents/{id}/cancel` — free | — |
| `charge` | `PaymentIntent` `confirm=true off_session=true` on a saved card or bank-debit mandate; `authentication_required` → `RailError::NeedsPayer{session}` | the MIT/CIT regime is Stripe's |
| `draw` | `PaymentIntent` with `payment_method_data[type]=customer_balance`, `confirm=true` — succeeds synchronously if the cash balance covers it, fails otherwise; **`on_behalf_of` unsupported**, so Ever Pay uses *separate charges and transfers* | — |
| `refund` | `POST /v1/refunds`; `refund.failed` reasons mapped to `RefundOutcome::Failed{returned_to_platform}` | refunds go only to the original instrument — a rail fact the policy layer displays |
| `source_setup_session` | Checkout Session `mode=setup` or a SetupIntent + Payment Element with `usage=off_session`; MIT terms recorded ("variable amount, unscheduled top-ups / reserves while flows run") | card data never touches Ever Pay (PCI SAQ A) |
| `onboarding_session` | Connect hosted onboarding (Express or Accounts v2); `recipient` service agreement where the payee only receives | KYC is Stripe's |
| `standing` | connected account `requirements.currently_due / eventually_due` | — |
| `credit` | `POST /v1/transfers` with `source_transaction` and `transfer_group` = settlement window | free |
| `set_payout_control` | `RailSchedule`: `settings[payouts][schedule][interval]=daily|weekly|monthly` on the connected account (Express / Accounts v2 pipes), or nothing at all on a Standard account, where the payee sets it in their own dashboard; `EverTriggered`: `interval=manual`, and `payout` below creates each payout | which model a pipe uses is the pipe's `payout_control`, printed in its note |
| `payout` (`ever_triggered` only) | `POST /v1/payouts` on the connected account; `Instant` → `method=instant` (a speed the payee asked for, not a schedule) | the 1% / $0.50 / $9,999 are returned as a `Quote` |
| `quote` | computed from `economics(speed)` and `Balance.instant_available.net_available` | — |
| `verify_notification` | `Stripe-Signature` HMAC (`t=`, `v1=`), thin events preferred, dedupe by event id, 3-day retries | — |
| `as_streaming` | `None` today; MPP sessions (`intent=session`, settles whole cents to the Stripe balance, $0.01 USDC minimum) are the candidate when Stripe opens them to platforms | — |

### 5.2 The settlement window on Stripe
Every `settlement_window` (default hourly; bounded by the platform request budget — **25 requests/s
on TEST, 100 live** — and by the rail's `min_draw`), per pipe:

**`stripe_direct` (MVP).** For each (payer, payee) pair with checkpoints in the window, **one call on
the payee's own account**: `capture_on` the open block for the seconds that ran and authorize the next
block (cards), or `charge_on` for the window (bank debit, once a day). Idempotency key
`stl:{payer}:{payee}:{window}`. The money lands in the payee's own Stripe balance; Ever's fee rides on
the charge as the application fee; the payee's own Stripe payout schedule releases it. The ledger
books the *Charge captured / succeeded* row of doc 05 §4.1 from the `payment_intent.succeeded` event,
never from the request. Nothing else happens: there is no transfer, no platform transit and no payout
of Ever's.

**Balance pipes (later): 1 + k calls for a payer with k payees.**
1. For each payer with unsettled checkpoints whose window gross is at or above `min_draw`: one `draw`
   (cash-balance PaymentIntent) **or** one `capture` of the open reservation **or** one `charge`
   (arrears), for the sum of that payer's checkpoints in the window. Idempotency key
   `stl:{payer}:{window}`. Ledger: `rail:stripe:funds` ← draw/capture/charge (the *Window draw* row).
   A window below `min_draw` rolls forward as `unsettled` ("arriving"); a failed draw after the
   checkpoint leaves `unsettled` in place, retries the payer's balance next window, and after three
   retries pauses the payer's flows (doc 05 §4.2). (Where the rail allows it, a **destination charge**
   with `transfer_data[destination]` and `application_fee_amount` does steps 1 and 2 in one call —
   the `arrears_destination_charge` shape.)
2. **Level 0 — party-held (default):** in the **same window**, for each payee of that payer, one
   `credit` (transfer, free) of the payee's net into the payee's **own** connected account,
   `transfer_group = stl:{payer}:{window}`; the *Settled* row moves `unsettled` → `available` /
   `pending`. A currency conversion, if any, happens **here**, once per window per payee, with the
   FX quote stored on the transfer (`fx_point: transfer`). From there the pipe's `payout_control`
   decides release: `rail_schedule` — the payee's own Stripe payout schedule (daily · weekly ·
   monthly), nothing held back, Ever never touches release; or `ever_triggered` — the account on
   manual payouts and Ever's `payout-schedule` plugin creating each payout, which is what a 12-hour
   cadence, a time of day, `min_amount`, holds, cooling, reserves and cliffs require, under the note
   *"Ever directs release from your account"*. Ever's platform balance holds only
   its own fee and the minutes between the two calls.
   **Level 1 — platform-held (flag):** nothing more happens now; the money rests in Ever's platform
   balance until each payee's payout clock, when one transfer moves the accumulated net to the
   connected account and the payout follows (`fx_point: payout` is possible only here).
3. Ever's own fee stays in the platform balance. A **platform account's application fee is
   transferred to the integrator's own connected account in the same window** (`transfer_app_fee`);
   it never rests in Ever's balance past the window.

At Level 0 the platform balance holds money only inside a window — consideration for work already
checkpointed, on a fixed disbursement schedule, a posture that is *not float* —
and both cadences are still fully independent, because the money between them is the payee's own
balance at Stripe. In `stripe_direct` not even that transit exists. At Level 1 Ever **holds** the
money between the cadences, which is a licensed activity. Doc 11 §1–§2 states what each pipe means
legally.

### 5.3 Limits Stripe imposes that the design absorbs
- **A cash balance is not stored value the payer can spend elsewhere** (balance pipes): funds apply only to that payer's payments or are
  returned, so runway is *the payer's* money at every instant — exactly the property doc 11 wants.
  **Which balances expire is unresolved:** one reading of Stripe's documentation has *unreconciled*
  funds returned after 75 days and the remainder swept to the platform balance at 90 days; another has
  *every* cash balance expiring back to the payer after 75 days. Both readings are **unverified**
  against Stripe's current documentation and are re-verified, with the source and its date, before the
  cash-balance pipe is built. Until then the runway
  calculation models expiry **defensively**: a prefund older than 60 days raises `payer.runway_low`
  with the reason *"top-up ageing"*, and at 75 days the engine treats it as returned (runway excludes
  it) unless Stripe's documentation is confirmed to say otherwise. Whatever Stripe sweeps into Ever's
  balance at 90 days is the payer's money in Ever's hands: it is booked to `refunds:pending:P`, a
  return job sends it back, and a dormancy tracker starts the unclaimed-property clock.
- **Card reserves expire** (Visa MIT 4 d 18 h). Blocks are hours, not days; a reserve is renewed
  on capture, one authorization per block, never stacked (§3.1).
- **Standard accounts have no platform controls** (`stripe_direct`): Ever cannot set the payout
  schedule, create payouts, or hold money there; the payee does all of that in their own dashboard.
  That is the point of the MVP pipe, and the reason cooling, reserves and Ever-directed release
  exist only in `ever_triggered` pipes on Express / Accounts v2 accounts, where Stripe caps a US
  manual-payout hold at **2 years**.
- **Instant payouts** need manual payout schedules on platform-controlled accounts and are eligible
  only for card-funded balances immediately, bank-debit-funded after settlement; on a Standard
  account the payee requests them in Stripe's dashboard under Stripe's own eligibility;
  **cash-balance-funded** draws are treated as bank transfers, with eligibility to be confirmed with
  Stripe.
- **Payment facilitation/aggregation is a restricted business** for the shapes in which the platform
  receives settlement funds — the cash-balance, platform-side card and destination-charge pipes need
  Stripe's written approval before they go live (doc 11 §2.3). `stripe_direct`, where the platform
  receives no settlement funds, is expected to need no such approval; the approval request to Stripe
  lists each pipe separately.
- **Refunds return only to the original instrument**; an unspent cash balance is returned by
  Stripe to the payer's bank.
- **Funds segregation** (private preview) is US-connected-accounts-only on a US platform; the
  design does not depend on it.

---

## 6. Native streaming rails (Tier 5) — where the pipe becomes literal

On a streaming rail the holder itself maintains `balance(t) = static + rate × (t − since)`:
streaming-payment protocols, and Stripe/Tempo **Machine Payments Protocol sessions** (a buyer funds a
channel once; the server charges per unit in increments as small as 0.000001 USDC and settles whole
cents to a Stripe balance). On such a rail Ever Pay's checkpoint, settlement and payout clocks
collapse into the accrual clock: `open_flow` at the rate, `set_rate` on changes, `close_flow`
returns the exact amount that flowed, and the engine's own accrual becomes a *check* on the rail's
number rather than the source of it.

What holds for this tier, stated plainly so that nothing oversells it: even on the cheapest
digital-dollar rail a millisecond of a $60/h flow is worth less than the rail's cost to move it
(Base: ~$0.001 per transfer vs $0.0000167 per ms); every production "streaming" system settles at
checkpoints; the buyer must hold digital dollars; there are no chargebacks; and the fiat off-ramp is a
licensed activity wherever it happens. The honest value of Tier 5 is (a) a **licence-free,
payer-owned balance** that streams out under the payer's own signature — the one construction that
gets prefunded drawdown without a holder — and (b) agent-to-agent and API-metered payments where a
402 challenge says "open a flow to this payee at this rate" (doc 08 §9). Both are real; neither is
why employers will adopt Ever Pay.

In this stack Ever Pay is an **MPP payment method (`ever`)** and an **x402 `batch-settlement`
network binding (`ever:402`)**, not a new protocol — MPP registers methods under *Specification
Required* and already has fiat ones (Stripe's `stripe`, Visa's `card`); x402 v2 encourages
non-blockchain CAIP-2 networks. MPP sessions on Stripe "round down to the cent" and forfeit sub-cent
remainders at close; Ever's exact accrual carries them. `rail-mpp` and `rail-x402` remain `StreamingRail`
implementations for buyers who hold digital dollars; the Ever-side facilitator verifies and books
checkpoints between party-held balances and never holds funds, so it stays inside Level 0.

---

## 7. Adding a rail

`cargo xtask new-rail <name>` scaffolds `crates/plugins/rail-<name>/` with `lib.rs`,
`transformers.rs`, an `economics()` table, a sandbox-credential `auth.toml` (git-ignored) and the
contract conformance test suite, which every rail must pass against its sandbox:

1. **Idempotency**: the same key with the same parameters returns the original receipt; the same
   key with different parameters fails loudly.
2. **Economics honesty**: a movement below `min_amount` is refused *before* the rail is called.
3. **Neutrality**: the plugin's public surface contains no provider type (a `cargo metadata`
   assertion on the contract crate's dependency list, and a grep test on `pub` items).
4. **Finality reporting**: a funding's `final_at` matches `economics(method).reversal`; the pipe's
   `release_at` (a trust-tier decision, doc 07 §3) is never the rail's to report.
5. **Event replay**: duplicated and out-of-order notifications produce exactly one ledger effect.

A rail ships with its frontend half (`packages/plugins/rail-<name>`) only when it needs a hosted
page or a widget; most do not.
