# Contract: rail and policy traits (003)

*`crates/contracts/rail` (`ever-pay-rail-api`, T1) and `crates/contracts/policy`
(`ever-pay-policy-api`, T1). Indicative Rust after doc 06 §1 and doc 07; `cargo doc` is the truth.
The rule of constitution IV: if a contract mentions a provider's type, a provider's status value
or a fixed hold window, it is wrong. Dependencies of the rail contract: `ever-pay-core`, `serde`,
`async-trait`, `time` — nothing else.*

## 1. Shared types

```rust
pub struct RailRef { pub rail: &'static str, pub id: String }        // opaque: stored, echoed, compared, never parsed
pub struct IdempotencyKey(String);  impl IdempotencyKey { fn scoped(rail: &str, key: &str) -> Self }
pub struct RailEconomics {                                           // per METHOD, never once per rail
    currency, min_amount: Money, min_draw: Money, max_amount: Option<Money>,
    fixed_fee: Money, proportional_ppm: u32, fee_cap: Option<Money>,  // ppm in place of doc 06's bps
    availability: Availability, reversal: Reversal,                   // usable when · reversible until
    request_budget_per_second: Option<u32>, authorization_horizon: Option<Duration>, native_streaming: bool,
}
pub enum RailError { Declined{code}, NeedsPayer{session: HostedSession}, RateLimited{retry_after},
                     Unsupported, BelowMinimum, Transient(String), Permanent(String) }
pub struct RailCapabilities { /* per operation: Supported | Unsupported — rendered as the capability matrix */ }
```

## 2. Direct pipes — `MerchantPayeeRail` (the payee is the merchant)

Doc 06 §1's methods, plus the eight the direct pipe's stories need (marked ✚; `submit_evidence`
and `account_standing` come from spec 005 US5 and US1):

```rust
#[async_trait] pub trait MerchantPayeeRail: Send + Sync {
    fn id(&self) -> &'static str;
    fn economics(&self, method: FundingMethod) -> RailEconomics;
    async fn connect_session(&self, payee: &PartyRef, ret: ReturnTo) -> Result<HostedSession, RailError>;
 ✚  async fn complete_connect(&self, session: &RailRef, callback: CallbackParams) -> Result<ConnectedAccount, RailError>; // account id + dashboard link only
 ✚  async fn source_setup_session(&self, payer: &PartyRef, kind: SourceKind, ret: ReturnTo) -> Result<HostedSession, RailError>;
 ✚  async fn complete_source_setup(&self, session: &RailRef, proof: SetupProof) -> Result<SavedSource, RailError>; // brand, last4, funding, regulated_status, mandate text
    async fn share_source(&self, payer: &PartyRef, payee: &PartyRef, source: &RailRef) -> Result<RailRef, RailError>; // idempotent per (payer, payee)
    async fn reserve_on(&self, payee: &PartyRef, req: ReserveRequest) -> Result<Reservation, RailError>;   // returns expires_at
 ✚  async fn adopt_reservation_on(&self, payee: &PartyRef, req: AdoptReservationRequest) -> Result<Reservation, RailError>; // spec 008 FR-082
    async fn capture_on(&self, payee: &PartyRef, req: CaptureRequest) -> Result<Funding, RailError>;      // ≤ reserved; remainder released
 ✚  async fn release_on(&self, payee: &PartyRef, reservation: &RailRef) -> Result<(), RailError>;
    async fn charge_on(&self, payee: &PartyRef, req: ChargeRequest) -> Result<Funding, RailError>;
 ✚  async fn refund_on(&self, payee: &PartyRef, req: RefundRequest) -> Result<RefundOutcome, RailError>; // reverses the application fee
 ✚  async fn submit_evidence(&self, payee: &PartyRef, dispute: &RailRef, pack: EvidencePack) -> Result<(), RailError>; // stages only, never submits
 ✚  async fn account_standing(&self, payee: &PartyRef) -> Result<PayeeStanding, RailError>; // charges_enabled, requirements → standing
    async fn merchant_balance(&self, payee: &PartyRef, currency: Currency) -> Result<MerchantBalance, RailError>; // available, pending, as_of
    async fn merchant_payouts(&self, payee: &PartyRef, since: Cursor) -> Result<(Vec<Payout>, Cursor), RailError>;
    async fn transfer_app_fee(&self, req: PartyTransferRequest) -> Result<Transfer, RailError>;
}
```
Every request carries `application_fee: Money` and an `IdempotencyKey`; `ReserveRequest` carries the
block; `CaptureRequest` the accrued amount and the recomputed fee. Idempotency keys, each namespaced
by rail: `blk:{flow}:{block}:auth` (authorization), `blk:{flow}:{block}` (capture),
`win:{pipe_party}:{window}`, `rel:{reservation}`, `rf:{charge}:{n}`, `ev:{dispute}:{n}`.

## 3. Balance pipes — `FundingRail`, `PayoutRail`, `PartyAccountRail`, `StreamingRail`

As doc 06 §1 lists them: `FundingRail { economics, methods, prefund_instructions, prefunded_balance,
reserve, adopt_reservation, capture, release, charge, draw, refund, source_setup_session, as_streaming
}`; `PayoutRail { economics(speed), onboarding_session, standing, credit, reverse_credit, payout,
payout_status, quote }`; `PartyAccountRail: FundingRail + PayoutRail { party_account, party_balance,
transfer, set_payout_control }`; `StreamingRail` declared, default `None` from `as_streaming`.

## 4. Events — `RailEvents`

```rust
pub trait RailEvents {
    fn verify_notification(&self, headers: &Headers, body: &[u8]) -> Result<RailEvent, RailError>;
    async fn poll(&self, cursor: Option<Cursor>) -> Result<(Vec<RailEvent>, Cursor), RailError>;
}
pub enum RailEvent {   // neutral; deduplicated by (rail, event id); out-of-order safe
    ReservationAuthorized{..}, ReservationDeclined{..}, ReservationExpiring{..}, Captured{..}, CaptureFailed{..},
    Charged{..}, ChargeFailed{..}, DebitReturned{..}, Refunded{..}, DisputeOpened{..}, DisputeClosed{..},
    FundingSucceeded{finality}, FundingFinalized{..}, Credited{..}, PayoutPaid{..}, PayoutFailed{..}, PayoutReversed{..},
    MerchantBalanceChanged{..}, AccountConnected{..}, AccountNeedsAttention{..}, AccountDisconnected{..},
}
```

## 5. The conformance suite (`ever-pay-rail-api`, feature `conformance`)

Every rail plugin runs it as a dev-dependency against its sandbox (doc 06 §7): **idempotency** (same
key + same parameters → the original receipt; different parameters → a loud failure); **economics
honesty** (a movement below `min_amount` refused before the rail is called); **neutrality** (no
provider type in the plugin's public surface; the contract crate's dependency list); **finality
reporting** (`final_at` matches `economics(method).reversal`; `release_at` is never the rail's);
**event replay** (duplicated and out-of-order notifications → exactly one ledger effect).

## 6. Policies (`ever-pay-policy-api`)

```rust
pub trait FundingPolicy: Send + Sync {
    fn id(&self) -> &'static str;                                       // "reserve" | "charge" | "prefund" | "arrears" | "manual"
    fn schema(&self) -> serde_json::Value;                              // the dashboard form (JSON Schema)
    fn validate(&self, doc: &Value, econ: &RailEconomics, pipe: &PipeView) -> Result<(), PolicyInvalid>; // arithmetic shown
    fn next_due(&self, view: &PayerView) -> Option<Instant>;
    fn decide(&self, view: &PayerView) -> FundingDecision;              // Wait | RequestFunding | Reserve | Capture | Charge | Alert
}
pub trait PayoutPolicy: Send + Sync {
    fn validate(&self, doc: &Value, pipe: &PipeView) -> Result<(), PolicyInvalid>;
    fn next_due(&self, view: &PayeeView) -> Option<Instant>;
    fn decide(&self, view: &PayeeView) -> PayoutDecision;               // Wait | Payout { amount, speed }
    fn quote(&self, view: &PayeeView, speed: PayoutSpeed) -> Quote;     // fee as an amount and the net, never a percentage
}
pub trait RiskGate: Send + Sync {
    fn check(&self, action: &GateInput) -> GateDecision;                // Allow | Refuse { reason } | Confirm { reason }
}
```
Views are read-only snapshots; no trait receives a ledger handle or a rail (constitution III;
a compile-fail test in spec 003 checks it). Every fee a policy exposes is `per_second` / `per_hour` or an
amount per event, with `paid_by`.
