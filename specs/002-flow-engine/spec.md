# Feature Specification: 002 — Flow engine

**Feature Branch**: `002-flow-engine` · **Status**: built

**Input**: `docs/04-flow-engine.md` (the design), `docs/02-concepts.md` (the words),
`docs/14-data-model.md` §3.

## User Scenarios & Testing

### User Story 1 — Open a flow and watch it accrue exactly (P1)
As an integrator I open a flow at a rate and read its accrual at any instant, exact to the nanominor.
**Independent test**: with the fake rail and a prefunded payer, open at $120/h, advance a test clock
14 m 32 s, read `accrued`.
**Acceptance**:
1. Given $120/h and 872 s elapsed, when I read the flow, then `accrued` is 2,906,666,666,666
   nanominor; the ticker shows **earned `$29.06`** (display rounds **down**; the residue `0.67¢` may be
   shown separately, never folded up into `$29.07`); `available` is unchanged until the next
   checkpoint, which books `$29.06` with residue 666,666,666.
2. Given any random segment history and any random set of checkpoint instants, when all checkpoints
   are summed, then the total **plus the final residue** equals one exact evaluation, and the summed
   cents alone are within one cent of it (property test, 10k cases).
3. Given a checkpoint, then `settled_minor × 10⁹ + residue == accrued(settled_through)` and
   `0 ≤ residue < 10⁹` (asserted by trigger and test).

### User Story 2 — Pause, resume, change rate, close (P1)
**Acceptance**:
1. Pause closes the open segment at the effective instant and posts a checkpoint; a paused flow
   accrues nothing; pausing a paused flow is a no-op `200`.
2. Resume sets the `attended` gate and opens an accruing segment if every gate passes; otherwise the
   flow stays paused with the gate named. A pause and a rate change at the same instant produce one
   stored boundary (the open segment is rewritten in place); no zero-length segment is stored.
3. `set_rate` lower is always allowed; higher needs payer authority or a mandate with headroom;
   `effective_at` in the past is refused.
4. Close posts the final checkpoint; the flow is immutable afterwards; intervals or heartbeats are
   refused.

### User Story 3 — The guarantee holds under exhaustion (P1)
As a payee I am never shown as earned what the payer has not funded.
**Acceptance**:
1. Given a balance pipe, a payer with **$60.00** available and two flows at $60/h and $120/h (fees
   configured at zero for this scenario; FR-015 covers the fee legs), when 20 minutes pass, then both
   flows are paused at exactly `t_exhaust = now + 20 min` (`60/180 h`, a whole number of
   nanoseconds) with reason `underfunded`, the payees received **$20.00 and $40.00** exactly, and the
   payer's available is 0 — no residue, because 1,200 s at these rates is whole cents.
   Given instead **$100.00** available, then `t_exhaust = now + floor(100/180 h) = now + 2,000 s`, the
   payees receive **$33.33 and $66.66** (floored to cents), and the payer's available is **$0.01**: the
   two sub-cent residues (333,333,333 and 666,666,666 nanominor, plus the one nanominor the two floors
   dropped) never left `payer:final`, and `0 ≤ available < 2¢` holds (doc 04 §6.2).
2. Given the exhaustion job runs 4 seconds late, then the segments still end at `t_exhaust`.
3. Given a funding lands after exhaustion and `requested == running`, then the `funded` gate flips
   and **nothing resumes at the funding's instant**: a `heartbeat` flow resumes from its next
   heartbeat's arrival and a `clock` flow only on an explicit `resume` (the `attended` gate, doc 04
   §2.6); `flow.resumed{reason: funded}` carries that instant, and the idle time between funding and
   the signal is unpaid.
4. Given the concurrency race (funding, checkpoint, exhaustion on one payer, 1,000 runs), then the
   invariant `Σ unbooked accrual ≤ available` holds in every ordering, and after exhaustion
   `0 ≤ available < k¢` with `k` the flows paused there.
5. Given a **direct pipe** (`stripe_direct`, card) with one-hour blocks, when the authorization for the
   next block is declined at a block boundary, then the flow is paused at the **block end** with
   reason `underfunded`, every segment ends at that instant even though the decline is recorded
   later, the captured amount equals the block's accrual to the cent, and a later successful
   authorization flips `funded` without resuming anything until the next `resume` or heartbeat (doc
   04 §6.8).

### User Story 4 — Heartbeat flows stop when the tracker dies (P1)
**Acceptance**: lease 60 s; heartbeats every 20 s keep it accruing; a stop in heartbeats ends the
segment at `last + 60 s` with reason `lease_expired` even if the sweeper runs late; the next heartbeat
opens a new segment from its arrival; the gap is unpaid and visible.

### User Story 5 — Reported intervals (P2)
**Acceptance**: non-overlapping, in-window, in-lifetime intervals are accepted and priced at the
rate in force; overlap, future or out-of-window intervals are refused with reasons; the covered part
is booked payer → payee and the uncovered part to `owed`. An interval reported for a time **before**
the flow's `settled_through` (inside the reporting window) is accepted as a **signed late entry** with
the interval's `effective_at` and today's `recorded_at`; `settled_through` never moves back and the
earlier period's statement re-renders with the late entry marked (doc 04 §5.3).

### User Story 6 — Caps, schedules and sessions (P2)
**Acceptance**: `cap` closes at `t_cap = from + ceil((cap − accrued_before) × den / num)` — rounded
**up** to the nanosecond so the cap is reached, with a final checkpoint of exactly the cap; a cap is
**gross of fees** (the payee's net at the cap is `cap × (1 − φ)`); `ends_at` closes at `ends_at`;
`max_session` pauses at `session_start + max` and the pause clears only on an explicit `resume` or,
for a `heartbeat` flow, its next heartbeat; a rate change reschedules `t_cap`.

### User Story 7 — Live sync (P2)
**Acceptance**: a sync is emitted on every transition and at most once a minute otherwise, carrying
`settled_through` (the last checkpoint's instant) and `stops_at` (the earliest of `exhausts_at`,
`t_cap`, `ends_at`, `lease_until` and the session end); the TypeScript ticker and the Rust engine
agree on 1,000 shared vectors to the nanominor. The vectors include syncs taken **mid-flow**
(`settled_through` strictly after the open and before `server_now`) and syncs whose `stops_at` falls
inside the horizon; from the sync in doc 04 §9 the ticker shows `$29.06` at `settled_through`,
`$31.06` sixty seconds later, and clamps at `$245.36` at `stops_at`. The ticking number is labelled
"earned" and rounds down; `available` is a separate field that steps at checkpoints.

### User Story 8 — Flows compose: a pool, a fee and a relay (P2, engine only in this spec)
**Acceptance** (pure-math tests; the API comes later):
1. Given a pool with shares 2:1:1 behind a 15% fee fed by a relay at $76.50/h from a $90/h inflow,
   when a 10-minute window posts $15.00, then the pool's leg is $12.75 (floored with residue carry —
   exact here), the fee leg — the plug — is $2.25, the member legs are $6.39, $3.18, $3.18 (two
   remainder cents on the remaining member) and the legs sum to $15.00 exactly. The members' derived
   rates ($38.25, $19.125, $19.125 per hour) are display only; the split at the checkpoint is what is
   booked.
2. Given random share vectors and amounts (10k cases), then `Σ post_j = post` always.
3. Given a relay whose requested outflow exceeds its inflow and no funding policy, then the outflow is
   refused; given one with a funding policy, then its runway is `available / (r₂ − r₁)`. Given the
   upstream pauses and the relay has no runway of its own, then the outflow pauses at the same
   instant (upstream gate); given it has runway, then the outflow runs on the relay's balance and its
   own `t_exhaust`.
4. Given random relay graphs and checkpoint orders, then no booked balance is ever negative and no
   downstream flow accrues while its upstream is paused and the relay has no runway.
5. Given a schedule with `nothing_until`, then checkpoints book into `pending` and `available` is
   released in one step at the cliff; the payer funded every window first. Given the flow closes
   **before** the cliff, then the `pending` balance returns to the payer in one entry at close.
6. Given the fee algorithm of doc 04 §3.4 over random gross amounts, fee fractions and residues (10k
   cases), then the payee leg equals `floor(Σgross × (1 − φ))` to the cent over the run, no leg is ever
   negative, the legs sum to the gross at every checkpoint, and the worked example of doc 04 §3.4 yields payee
   $28.91, Ever fee $0.15 (and, with a 1% platform fee, $28.62 / $0.29 / $0.15).

### Edge cases
Pause and rate change at the same instant (one stored boundary; zero-length segments are legal in the
arithmetic, exercised by the property tests, never stored); `cap` below current accrual (refused);
payee offboarded mid-flow (`paused{payee_unavailable}`; a cliff not yet reached returns `pending` to
the payer); an interval reported for a time before `settled_through` (signed late entry; the
checkpoint instant never moves back); test clock parity with real time; leap second documented; JPY
and KWD flows.

## Functional Requirements
- FR-010 `engine::math`: `accrue`, `checkpoint`, `exhaustion`, `cap_instant`, `fee_split` — pure,
  property-tested, no I/O.
- FR-011 `engine::pg`: flow and segment store (every stored segment has `from_ns < through_ns`);
  transitions in one transaction with lock order payer → flow → ledger shard, payers taken in
  ascending payer id when a transaction touches two, relay outflows booked in a second transaction
  behind the inflow; one sharding rule — entries sharded by payer id, entries with no payer on the
  fixed `platform` shard — and hot accounts (fees, rail funds) as per-shard sub-accounts summed on
  read (doc 04 §6.3); every write's instants and ids from the injected time-and-id provider (spec
  001 FR-002); outbox events; job upserts for exhaustion, cap, ends_at, lease, session, periodic
  checkpoint, keyed by `test_clock_id`.
- FR-012 Requested vs effective state with the seven gates (funded, lease, session, schedule, cap,
  mandate, attended); the `funded` gate is supplied by the flow's pipe — runway for a balance pipe,
  the block authorization or window charge for a direct pipe (doc 04 §6.8) — and the engine never
  reads the pipe for accrual. **Pipe-agnostic engine**: every flow references a `pipe_` (the
  configured path its money travels — defined in doc 02, owned by spec 003/005). No accrual, checkpoint, cap or exhaustion computation reads the pipe; the pipe supplies
  only the `funded` gate and the ledger mapping its rail needs (FR-015). A test swaps a flow's pipe
  between a balance pipe and `stripe_direct` and asserts byte-identical segments and accrual.
- FR-013 Time sources as plugins behind `ever-pay-time-api`: `time-clock`, `time-heartbeat`,
  `time-reported`.
- FR-014 Rate models behind `RateModel`: `flat`, `scheduled` (features of `rate-models`).
- FR-015 Checkpoint ledger mapping per `docs/05 §4` including fee legs computed by the one algorithm
  of `docs/04 §3.4` (payee leg floored with residue carry; the Ever fee leg the plug; the platform's
  application fee from the gross), final-first drawing and provisional tagging. Ever's fee is a
  per-second amount per flow (a fee rate derived from the flow's rate, 0.5% of it by default,
  capped), exposed as money per second and per hour and never as a percentage.
- FR-016 Runway and `exhausts_at` (floored to the nanosecond) on the payer read model;
  `payer.runway_low` by the policy's marks; after exhaustion `0 ≤ available < k¢`, the unbooked
  residues staying in `payer:final`.
- FR-017 Sync message shape per `docs/04 §9` (`settled_through`, `stops_at`, `server_now`; the client
  clamps at `stops_at`, rounds down and labels the ticking number "earned") and `docs/08 §5`.
- FR-018 Budgets measured on the scale corpus: accrual read, sweep throughput, exhaustion latency.
- FR-019 **The algebra (doc 18).** `engine::math` implements all sixteen core primitives
  as pure functions: account net rate (`static + n × Δt` for every account), pool split with the
  remaining-member rule and ordered caps (the checkpoint split is the ledger truth; derived member
  rates are display only), fee legs with the Ever fee as the plug (fees at one hop add, fees across
  hops multiply), relay (funding law, frontier order, upstream gate), one-off payments, schedules
  with `nothing_until` (returned to the payer if the flow closes before the cliff), bitemporal
  instants, reversals as signed late entries, limits as computed instants (`cap` rounded up to the
  nanosecond and gross of fees; `max_per_interval` a calendar interval counted from the mandate's
  anchor, never a token bucket), shared kill switch. The
  **seven laws** (conservation, linearity of netflow, split exactness, fee composition, checkpoint
  invariant + frontier order, effective-time determinism, never advance) are standing property tests
  over random flow graphs, share vectors, checkpoint instants and late events. Overflow strategies
  other than `pause`/`owe`/`close`, exponential shapes, `zip`/`race`/`combineLatest`-style combinators
  are refused at validation. API exposure of pools, relays, one-off payments and schedules comes
  later with spec 009/010 (not built yet); the engine and its tests land here.

## Plugin surface
`engine` (T2), `ever-pay-time-api` and `ever-pay-policy-api::RateModel` (T1), plugins
`time-clock`, `time-heartbeat`, `time-reported`, `rate-models`.

## Out of scope
Funding and payout policies (003) except the `funded` gate they feed; rails (005).
