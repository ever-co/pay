# Contract: `engine::math`, the sync, and the shared vectors (002)

*What spec 003 (policies), spec 004 (API, live stream), spec 006 (`packages/runtime/live`) and
embedders (Ever Now, Ever One) may rely on. Signatures are indicative Rust; `cargo doc` is the truth.
A breaking change here is a spec change. Every function is pure: no I/O, no clock, no
randomness, no float.*

## 1. Pure functions (`crates/engine/src/math/`)

```rust
// accrual and checkpoints (doc 04 §3)
fn accrue(segments: &[Segment], t: Instant) -> Result<Accrued>;                       // Σ floor(num × Δ / den)
fn checkpoint(state: &SettledState, accrued_at_t: Accrued) -> Result<CheckpointPost>;  // { post_minor, residue' }
                                                                                       // invariant: settled×10⁹ + residue == accrued
// fees (doc 04 §3.4; fractions in ppm)
fn fee_split(gross_minor: i64, ever_ppm: u32, app_ppm: u32, residues: FeeResidues) -> Result<FeeLegs>;
    // FeeLegs { payee_minor, app_fee_minor, ever_fee_minor /* the plug */, residues' } ; Σ legs == gross
    // ever_ppm == 0 (Ever products): the plug is the application-fee leg instead (spec 008)
fn surcharge_leg(seconds_ns: i64, surcharge: &Rate, residue: i64) -> Result<(i64, i64)>;   // payer-side leg (008 FR-083)

// instants (doc 04 §6–§7)
fn net_rate(inflows: &[Rate], outflows: &[Rate]) -> Result<Rate>;                      // per account, any sign
fn runway(available_nanominor: i128, outflow: &Rate) -> Result<Option<Duration>>;      // floor to the ns; None = ∞
fn exhaustion(available_nanominor: i128, outflow: &Rate, now: Instant) -> Result<Option<Instant>>;
fn cap_instant(open: &Segment, accrued_before: Accrued, cap: Money) -> Result<Instant>; // ceil to the ns
fn session_end(session_start: Instant, max_session: Duration) -> Instant;
fn stops_at(inputs: &StopInputs) -> Option<Instant>;                                   // min of block end, exhausts_at, t_cap, ends_at, lease_until, session end

// composition (doc 18 §3; API later)
fn pool_split(post_minor: i64, members: &[Share], remaining: MemberRef, caps: &[OrderedCap]) -> Result<Vec<(MemberRef, i64)>>;  // Σ == post
fn relay_check(inflow: &Rate, outflow: &Rate, has_funding_policy: bool) -> Result<()>;  // funding law
fn relay_frontier(out_settled_through: Instant, in_settled_through: Instant) -> Instant; // frontier order
fn schedule_release(schedule: &Schedule, closed_at: Option<Instant>) -> CliffOutcome;   // Release | ReturnToPayer
fn interval_window(mandate_anchor: Instant, interval: Duration, t: Instant) -> (Instant, Instant);  // calendar span, not a token bucket

// validation (refusals with reasons)
fn validate_overflow_strategy(s: &str) -> Result<OnUnderfunded>;   // pause | owe | close only
fn validate_rate_shape(shape: &RateShape) -> Result<()>;           // refuses exponential and back-weighted
```

`RateModel` (in `ever-pay-policy-api`): `fn price(&self, segments: &[Segment], t: Instant) ->
Result<Accrued>` — cumulative, pure; `flat` equals `accrue`.

## 2. The sync (the ticker's only input)

The wire shape is pinned in [`specs/004-api-and-developer-surface/contracts/mvp-surface.md`](../../004-api-and-developer-surface/contracts/mvp-surface.md)
("Sync"): `{flow, settled, residue_nano, rate{num, den}, currency, state, settled_through, stops_at,
server_now}`. The client computes, per frame, with `skew = server_now − receive_time` applied once:

```text
t      = min(client_now + skew, stops_at)
earned = settled × 10⁹ + residue_nano + rate × max(0, t − settled_through)     // nanominor, exact
shown  = floor(earned / 10⁹) minor units, labelled "earned"                     // never rounds up
```
Nothing ticks when `state ≠ accruing`. `available` is never the ticking number.

## 3. The shared vector file

**Path**: `contracts/vectors/accrual-sync.v1.json` (repository root). **Producer**:
`cargo run -p ever-pay-engine --example gen_vectors` (deterministic seed recorded in the file).
**Consumers**: `crates/engine/tests/vectors.rs` and `packages/runtime/live/test/vectors.test.ts`
(spec 006). A change to the file is a reviewed diff; both consumers must stay green.

```jsonc
{
  "version": 1,
  "seed": "0x…",                       // the generator's seed
  "generated_by": "ever-pay-engine 0.1.0",
  "vectors": [                         // 1,000 entries
    {
      "id": "v0001",
      "kind": "worked_example" | "mid_flow" | "stops_inside_horizon" | "paused" | "jpy" | "kwd" | "random",
      "currency": "USD",
      "sync": { /* exactly the mvp-surface Sync */ },
      "samples": [                     // instants the client asks about, with the engine's answer
        { "client_now": "2026-10-31T14:15:32.000000000Z", "skew_ns": "0",
          "earned_nanominor": "3106666666666", "shown": "31.06" }
      ]
    }
  ]
}
```
Mandatory members (spec 002 US7): the worked example (`$29.06` at `settled_through`, `$31.06` sixty
seconds later, clamped at `$245.36` at `stops_at` — doc 04 §9); vectors whose `settled_through` is
strictly after the open and before `server_now`; vectors whose `stops_at` falls inside the sampled
horizon; JPY (exponent 0) and KWD (exponent 3).

## 4. The store (`engine::pg`) — what other crates call

```rust
EngineCtx::new(provider: Arc<dyn TimeIdProvider>, ledger: Arc<dyn LedgerBackend>)
open(tx, OpenFlow) -> Result<FlowView>            pause(tx, flow, by) / resume(tx, flow) / set_rate(tx, flow, Rate, effective_at)
close(tx, flow) -> Result<FlowView>              heartbeat(tx, flow)        report_intervals(tx, flow, &[Interval])
checkpoint_now(tx, flow, reason) -> Result<Option<CheckpointId>>    // on demand, before any charge or payout
mark_unfunded(tx, flow, at: Instant, reason) / mark_funded(tx, flow)  // the pipe's `funded` gate (spec 003)
freeze(tx, flow, case) / unfreeze(tx, flow, two_person: Approvals)
read_flow(conn, flow, at: Instant) -> Result<FlowView>               // accrued, charged, next_charge, sync
payer_runway(conn, payer) -> Result<RunwayView>                       // runway, exhausts_at, net_rate (balance pipes)
```
All writes take the caller's transaction and the injected provider; none calls a rail.
