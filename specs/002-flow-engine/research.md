# Research: 002 — Flow engine

*Research for [plan.md](plan.md). The evidence lives in docs 04, 05 and 18; each decision points to it
rather than repeating it. No `NEEDS CLARIFICATION` remained.*

## R1. The meter does not tick: accrual is a pure function of segments

- **Decision**: `accrued(t) = Σ floor(num × (min(through, t) − from) / den)` over accruing segments,
  each a checked `i128` multiply then one integer division; no timer, no row per second; the only
  writes are transitions and checkpoints.
- **Rationale**: doc 04 §1, §3.1 (each segment loses under one nanominor to the floor, the only
  rounding above the ledger); doc 18 (rate × elapsed as the algebra's accrual primitive); balances are
  computed on read.
- **Alternatives considered**: per-second ledger rows or a polled timer (rejected: a million
  flows would cost writes between transitions); decimals (rejected in spec 001 research R2).

## R2. Checkpoints carry the residue; Ever's fee leg is the plug; fractions in parts per million

- **Decision**: a checkpoint books `post = floor(accrued(T) / 10⁹) − settled_minor` and carries
  `residue < 10⁹`; fee legs follow doc 04 §3.4 — the payee leg floored with its own residue, the
  platform's application fee from the gross with its own residue and a `min`, Ever's leg the
  remainder. Fractions are integer **parts per million** (`ppm`), not basis points: `ever-pay-core`
  already exposes `Rate::scale_ppm`/`ppm_of`, every basis-point value is an exact ppm value, and the
  formula stays exact with `10³ × (10⁶ − ppm)` in place of `10⁵ × (10⁴ − bps)`. The worked example
  of doc 04 §3.4 still yields $28.91 / $0.15 and $28.62 / $0.29 / $0.15.
- **Rationale**: doc 04 §3.3–§3.4; doc 05 §9; doc 18 law 4 (the payee never loses a cent to rounding).
- **Alternatives considered**: the payee as the plug (rejected in doc 04 §3.4 because the payee credit
  here is a ledger entry and payouts aggregate); basis points (exact too, but a second fraction unit
  beside the one `core` already has).

## R3. Every computed instant is when money stopped

- **Decision**: exhaustion `t_exhaust = now + floor(available / outflow)` to the whole nanosecond; cap
  `t_cap = from + ceil((cap − accrued_before) × den / num)` rounded **up**; lease expiry at
  `lease_until`; session end at `session_start + max_session`; a late job books the computed instant.
- **Rationale**: doc 04 §1, §6.2, §7; standing test 2 (`0 ≤ available < k¢` after exhaustion).
- **Alternatives considered**: recording job run times (rejected: retries would change what the fact
  is, doc 04 §1).

## R4. Requested versus effective state, seven gates, and `attended`

- **Decision**: store the integrator's `requested` (`running|paused|closed`); derive `effective` from
  seven gates (`funded`, `lease`, `session`, `schedule`, `cap`, `mandate`, `attended`); the pipe
  supplies `funded`; `attended` is cleared by every engine-initiated pause so nothing resumes at a
  funding instant.
- **Rationale**: doc 04 §2.6, §4 (transition table), §6.8 (direct pipes); spec 002 US3 AS-3.
- **Alternatives considered**: one status with ad-hoc resume logic (rejected).

## R5. One lock order, one sharding rule, hot accounts per shard

- **Decision**: payer advisory lock → flow row → ledger shard tail; two payers in ascending payer id;
  relay outflows in a second transaction behind the inflow; entries sharded by payer id, entries with
  no payer on the fixed `platform` shard; `fees:ever`, `fees:app:*`, `rail:R:funds` as per-shard
  sub-accounts summed on read.
- **Rationale**: doc 04 §6.3; doc 05 §6; doc 04 §10 (one tail lock was measured as the throughput
  ceiling).
- **Alternatives considered**: a single chain (rejected, same measurement); optimistic retries
  without an order (rejected: deadlock-prone in the two-payer case).

## R6. Typed posting templates in the ledger are the only path into a payee's `available`

- **Decision**: `ever-pay-ledger::templates` has one constructor per row of doc 05 §4.1 (direct pipes)
  and §4.2 (balance pipes); an entry that credits `payee:*:available:*` can only be built by the eight
  rows doc 15 §2 test 3 names; each template carries its worked example as a unit test.
- **Rationale**: doc 05 §4 (properties 1–3), §10 (a plugin proposes, the engine books); doc 15 §2
  test 3 (the mutation control); the templates cover both pipe classes.
- **Alternatives considered**: free-form postings checked after the fact (rejected: the never-advance
  property must be a construction rule, not an audit).

## R7. Time sources are plugins; the engine books what they prove

- **Decision**: `time-clock` (default; `max_session` 24 h, 1 h–7 d), `time-heartbeat` (lease 60 s,
  5 s–1 h, heartbeat rate-limited to one per `lease / 10`, sweep ends the segment at `lease_until`),
  `time-reported` (intervals inside the 7-day reporting window, `int8range` exclusion, arrears booking,
  late entries signed with their own `effective_at`). A plugin proposes the transition and its
  instant; the engine performs it.
- **Rationale**: doc 04 §5; 24 h / 60 s as the defaults; doc 18 primitive 13; constitution I.
- **Alternatives considered**: time sources inside the engine (rejected: constitution I — a time
  source is a choice that can change).

## R8. Rate models are cumulative and pure

- **Decision**: `RateModel::price(segments, t) -> Accrued` (a total, never an increment); `flat` and
  `scheduled` as features of the one `rate-models` crate; future-dated changes are jobs that open a
  segment at `effective_at`.
- **Rationale**: doc 04 §8 (cumulative is forced under tiered pricing; a pure
  function is a contribution, not a crate).
- **Alternatives considered**: incremental pricing (rejected: checkpoint boundaries would change
  totals).

## R9. The sync and the shared vectors

- **Decision**: the sync carries `settled`, `residue_nano`, `rate {num, den}`, `currency`, `state`,
  `settled_through`, `stops_at`, `server_now` exactly as `specs/004-…/contracts/mvp-surface.md` pins
  it (the field is `rate`, as in doc 04 §9, and `residue_nano` is a decimal string, as every
  amount on the wire); `stops_at` is the earliest of the authorized block's end (direct), `exhausts_at`
  (balance), `t_cap`, `ends_at`, `lease_until` and the session end. One JSON file of 1,000 vectors,
  generated deterministically by the engine, is read by the Rust tests and by
  `packages/runtime/live`'s tests.
- **Rationale**: doc 04 §9; doc 08 §5; spec 002 US7; constitution V.
- **Alternatives considered**: separate hand-written vectors per language (rejected: two sources of
  truth); doc 08 §5's `rate_exact` field name (kept on objects, not on the sync).

## R10. The algebra lives in `engine::math`; its API comes later

- **Decision**: all sixteen primitives of doc 18 §3 and the seven laws of §4 as pure functions and
  property tests now; pools, relays, one-off payments and schedules exposed at the API later with
  specs 009/010 (not built yet). Refused at validation: overflow strategies other than
  `pause|owe|close`, exponential and back-weighted shapes, `zip`/`race`/`combineLatest`-style
  combinators.
- **Rationale**: doc 18 §3–§5; spec 002 FR-019. Where doc 18 §5 differs on when one-off payments
  reach the API, spec 002 FR-019 wins.
- **Alternatives considered**: building composition only when the API needs it (rejected:
  the laws must hold from the first checkpoint).

## R11. Checkpoint cadence

- **Decision**: a periodic checkpoint every 1 h per active flow, plus an on-demand checkpoint before
  any charge, capture or payout and at every transition that doc 04 §4 marks.
- **Rationale**: 1 h as the default; doc 04 §10 (the interval trades write rate
  against how stale a booked balance may be; the displayed balance is never stale).
- **Alternatives considered**: per-minute checkpoints (rejected: 60× the ledger writes for no
  displayed benefit).
