# 18 — The money-streaming algebra: what the core framework provides

> Every primitive of stream processing that makes sense for money streaming is in the Ever Pay core
> framework. This document lists them: the primitives, their mathematics, their laws, where each
> lives, and the public words for them. It is the specification of `ever-pay-core` and
> `ever-pay-engine` as a *framework*; docs 04 and 05 carry the implementation detail of accrual and
> the ledger.

---

## 1. The ideas behind it, in six lines

1. Every streaming library is built from ten ideas — source, sink, transformation, filtering, fan-in,
   fan-out, windowing, time, error handling, flow control. Money needs eight of them and adds two the
   libraries lack: **conservation** and **finality**.
2. The deepest analogue is the **Dataflow Model** of stream processing: event time vs processing time,
   windows, triggers, accumulation modes, watermarks and allowed lateness map one-to-one onto effective
   instants, settlement windows, checkpoint triggers, ledger entries vs displays, finality and hold
   periods.
3. The second is **netflow arithmetic**: `balance = static + netflow × Δt`, where netflow is the
   signed sum of an account's rates. It makes merge, relay and split O(1) and lets an account be payee
   and payer at once.
4. Rust streams are **pull**-based and a bounded channel *is* backpressure: payouts are pulled by the
   payee's policy, funding is pushed by the payer's, and the engine between them is a **conflating**
   operator — many ticks, one entry.
5. Backpressure strategies are exactly `on_underfunded`: *backpressure/suspend* is `pause`, a bounded
   *buffer* is `owe`, *fail* is `close`; *drop*, *latest* and *missing* have no sound money meaning.
6. Payment APIs already compose as splits (Stripe's `transfer_group` and `application_fee_amount`
   among them), and they agree on one rule: **legs sum exactly to the
   total, with a designated remainder leg.**

---

## 2. The model in five definitions

1. **Rate function.** Every flow `f` has `r_f(t)`, a right-continuous **piecewise-constant** function:
   each piece is a segment with a rational rate in nanominor per nanosecond and integer-nanosecond
   breakpoints; a paused segment has rate zero. Nothing else is a rate: no exponentials, no `month`.
2. **Accrual.** `A_f(t₁, t₂) = ∫ r_f dt = Σ_i r_i · |segment_i ∩ [t₁, t₂)|`, exact in `i128`, one floor
   per segment (doc 04 §3).
3. **Account and netflow.** `n_a(t) = Σ_{f into a} r_f(t) − Σ_{f out of a} r_f(t)`, also
   piecewise-constant. `B_a(t) = B_a(t₀) + ∫ n_a dt + Σ impulses in (t₀, t]`. With `t₀` the last
   snapshot this is `static + netflow × Δt`: **O(1) per read, for every account**, not only payers.
4. **Impulse.** A one-off payment `x` at `τ` is a step in balances and no change in rates.
5. **Conservation.** Every ledger entry is zero-sum across its legs. Over all accounts
   `Σ ΔB = funding in − payouts out − fees out`; at one account, Σ inflow rates = Σ outflow rates +
   `dB/dt` — Kirchhoff's law for money.

---

## 3. The sixteen primitives

Each: the plain-English name · the analogue it comes from · what it is · what it costs at the ledger
(always free) and at a rail (a hop may be a transfer) · where it lives.

| # | Primitive | From | What it is | Rail | Lives in |
|---|---|---|---|---|---|
| 1 | **Account** | source/sink | The vertex of the money graph: `available`, `pending`, `owed`, `settled_through`, `final_through`, netflow. Payer and payee are *roles*; one account may hold both (a relay) | a cash balance, a connected account, a wallet — or nothing | core |
| 2 | **Rate and segment** | piecewise-constant signal | `(from, through, rate, state)`; adjacent segments abut; exactly one is open; `set rate` to the same rate is a no-op | — | core |
| 3 | **Flow** | Observable + Subscription; Akka blueprint vs materialization | `(payer, payee, r_f, gates)`; verbs open · pause · resume · set rate · close; cold before `starts_at`, hot after; `requested` vs `effective` state; `open` returns the materialized handle with `runway`, `exhausts_at`, `settled_through` | never — flows are ledger edges | core |
| 4 | **Netflow** | netflow; Kirchhoff; `merge` | **Merge is not an object**: many payers into one payee is the payee's netflow. Linear, commutative, associative. Runway = `available / (−n)` when `n < 0`; a relay "needs funding" iff `n < 0` | — | core |
| 5 | **Accrual** | `scan` | `A_f(t)` through any instant, computed on read; the client extrapolates locally from a sync | — | core |
| 6 | **Checkpoint** | `conflate` with `+`; a Flink checkpoint; Lightning `commitment_signed` | Freezes `[settled_through, T)`, posts one zero-sum entry in cents with residue carry, advances `settled_through` — which **never moves back**: a late interval on a `reported` flow books as a signed late entry with its own `effective_at` (primitive 13). Checkpoints are **discarding panes**: each books its delta; their sum **plus the carried residue** equals the accumulating total exactly, the booked cents alone within one cent. Entries are sharded **by payer id** (an entry with no payer goes to the fixed `platform` shard); the accounts every payer touches — fees, rail funds — are per-shard sub-accounts summed on read (doc 04 §6.3) | the **settlement window** is the checkpoint whose trigger also fires a rail hop: one transfer per window per (payer, payee, currency), `transfer_group` = window id | core (operation) · policy (trigger) |
| 7 | **One-off payment** (impulse) | Dirac delta; instant distribution; a transfer without a charge | One entry of `x` at effective instant `τ`: bonus, expense, refund, adjustment. Commutes with flows; may be split and tapped like a checkpoint amount | rides the pair's next window, or its own transfer if urgent | core |
| 8 | **Pool** (split, shares) | Broadcast/Balance; STREAM shares; a split with a designated remainder | A payee-side account whose members hold **shares** `u_j`; shares may change at any instant. At each checkpoint `post_j = floor(post · u_j / U)` and the remainder goes to the **designated remaining member**, so `Σ post_j = post` exactly; per-member caps fill in order. **The split at the checkpoint is the ledger truth**; the derived per-member rates `r · u_j / U` are display only (a member's ticker) and are never booked. Pools are accounts: they nest and may relay | `k` transfers under one `transfer_group`, or one payment with `k` splits where the rail supports them | core |
| 9 | **Fee** (tap) | `tap`; `application_fee_amount` | A leg at fraction φ of the gross: `r_net = (1 − φ)·r`. Ever's own fee is a **per-second amount per flow** — a fee rate derived from the flow's rate (0.5% of it by default, capped), shown as money per second and per hour ("$0.000167 per second · $0.60 per hour"), never as a percentage. Fees at one hop are legs on the same gross and add; taps stacked across hops multiply; a fee distributes over a split. The payee leg is floored with residue carry and **Ever's fee leg is the plug** that absorbs rounding — the payee never loses a cent to it (doc 04 §3.4) | `application_fee_amount`, or the difference under separate charges and transfers | core |
| 10 | **Relay** | Processor; Akka `Flow` | Account B with inflow `A→B` at `r₁` and outflow `B→C` at `r₂`: `n_B = r₁ − r₂`. Three laws: **relay funding** — the engine refuses an outflow that would make `n_B < 0` unless B has a funding policy; **frontier order** — `settled_through(B→C) ≤ settled_through(A→B)`, so B's booked balance never dips below zero between windows (the outflow is booked in a second transaction behind the inflow, doc 04 §6.3); **upstream gate** — when `A→B` pauses, `B→C` pauses at the same instant unless B has its own runway (a funding policy and `available > 0`), in which case it runs on B's balance. Associativity is free | at Level 0 each party's share lands in its own account under one `transfer_group`; the relay holds only its margin | core |
| 11 | **Runway and exhaustion** | bounded buffer; `OverflowStrategy`; critical and insolvent accounts; uncovered debt | `runway = floor(available / (−n))`, to the whole nanosecond; the engine **books** the exhaustion instant (doc 04 §6); after it `0 ≤ available < k¢`, the sub-cent residues staying with the payer. `on_underfunded` is the backpressure strategy: `pause` = backpressure/suspend; `owe` = bounded buffer up to `owed_limit`; `close` = fail. Drop, latest and missing are **rejected** — dropping accrual forfeits earned work, "latest" means nothing for a sum, "missing" leaves an unmarked gap in the balance. Exhaustion is a **shared kill switch**: every flow of the payer pauses at one instant; mandate revocation is the same switch over the mandate's flows. Resumption needs a signal — a `heartbeat` flow's next heartbeat, a `clock` flow's explicit `resume` — never the funding instant itself (doc 04 §2.6) | — | core (instant, switch) · policy (strategy) |
| 12 | **Limits** | `throttle(cost, per, burst, Enforcing)`; `take*`; `request(n)` | `cap` (take-while; gross of fees; `t_cap` rounded up to the nanosecond so the cap is reached exactly), `ends_at` (take-until), `max_session` (take-within), mandate `max_rate`, `max_per_interval` (a **calendar interval**: at most `amount` in each consecutive span of `interval` — `P1D`, `P1W` — counted from the mandate's anchor instant, the count resetting at each boundary; **not** a token bucket, nothing refills continuously; `P1M` is refused like `per: month`), `max_flow_total` (`request(n)` in money) — each a **computed instant booked in advance**. Enforcing, never shaping: an action over a limit is refused (`403 confirmation_required`), not queued. Payee-side demand is the payout policy: it **pulls** from `available`; the engine never pushes to a rail unasked | — | core (gates) · policy (payout pull) |
| 13 | **Bitemporal instant** | event time vs processing time | Every transition and entry carries `effective_at` (when money stopped or started) and `recorded_at` (when the database learned it). Amounts depend on effective time only. Allowed lateness is explicit: the lease for `heartbeat`, the reporting window for `reported`; later arrivals go to a side output for review | — | core |
| 14 | **Finality and reversal** | watermark; allowed lateness; late firing; accumulating-and-retracting | Each funding has a rail-defined finality horizon; an account's `final_through` is the watermark below which no reversal is expected; `pending` vs `available` is before vs after it. A dispute or return is a **late firing**: a signed reversal entry with the original's `effective_at` and today's `recorded_at`. Within the hold period it reduces `pending`; beyond it the platform's reserve absorbs it | horizons are the rail's | core (reversal, `final_through`) · policy (hold) · rail (horizon) |
| 15 | **Schedule** | cold observable + `concat`; vesting shapes | Segments declared in advance: `starts_at`, pre-dated rate changes, **steps**, and **cliff** ("nothing until"): accrual runs, checkpoints book into `pending`, `available` is released at the cliff — a *hold*, not a rate rule, so never-advance is untouched. A flow closed **before** the cliff did not meet the condition: its `pending` returns to the payer in one entry at close (doc 04 §7). Exponential and back-weighted shapes are **rejected** (payroll is not token vesting) | — | core |
| 16 | **Replay and statements** | ReplaySubject; changelog ↔ table; savepoint; `groupBy`+`reduce` | The ledger is the replayable log, balances its compacted table, a statement a window-and-group over it. Ledger plus formula reproduce every number ever shown. A period close is a user-owned savepoint; checkpoints are engine-owned and frequent | — | core |

**Not core — platform and rails.** `sample`, `debounce`, `audit`, `extrapolate` govern **display**
only: the live stream samples balances, the dashboard debounces edits, the ticker extrapolates; money
never rides the stream. `retry` with backoff and idempotency keys, and **`exhaustMap`-shaped
failover** (one in-flight attempt per settlement window; a new trigger while one is pending is
ignored, never cancelled — `switchMap` would cancel money in flight) belong to **rails**, with
`poll_ready` (rail capacity as backpressure on payouts) and submit-then-reconcile.

**Rejected outright.** `zip`, `race`, `combineLatest`, `expand`, `pairwise`, switch-on-money,
exponential rate shapes, and the drop/latest/missing overflow strategies — none has a sound money
meaning.

---

## 4. The seven laws (each is a property test)

1. **Conservation.** For every account and `t₁ < t₂`: `B(t₂) − B(t₁) = ∫ n dt + Σ impulses + Σ
   reversals`. Every entry sums to zero; the ledger total equals funding in minus payouts and fees out.
   The total is summed **across shards**: entries are sharded by payer id, an entry with no payer
   (fee sweep, adjustment, FX revaluation) goes to the fixed `platform` shard, and the accounts every
   payer touches (fees, rail funds) are per-shard sub-accounts summed on read (doc 04 §6.3) — so
   conservation is a property of the whole ledger and no entry waits on another payer's shard.
2. **Linearity of netflow.** `n_a` is the signed sum of incident rates; open, close and set-rate
   commute; merge is netflow; relays need no brackets.
3. **Split exactness.** `Σ u_j / U = 1`; at every checkpoint `Σ post_j = post`, remainder on the
   designated member; caps fill in order. The checkpoint split is the ledger truth; derived member
   rates are display only.
4. **Fee composition.** Fees at one hop are legs on one gross and add; fees stacked across hops
   multiply; a fee distributes over a split; the payee leg is floored with residue carry and **the Ever
   fee leg is the plug** — one algorithm, doc 04 §3.4, with its worked example; the payee never loses
   a cent to rounding.
5. **Checkpoint invariant and frontier order.** `settled_minor × 10⁹ + residue = accrued(settled_through)`;
   the sum of discarding panes plus the carried residue equals the accumulating total exactly; a relay's
   downstream `settled_through` never exceeds its upstream's, and a downstream flow never accrues while
   its upstream is paused unless the relay has its own runway; `settled_through` never moves back — a
   late interval is a signed late entry.
6. **Effective-time determinism.** Amounts depend on `effective_at` only; `recorded_at` moves nothing;
   accepted lateness is bounded and explicit. Every write takes its instants and ids from one injected
   time-and-id provider (doc 04 §2.1), which is what makes replay byte-identical (doc 15 §2, test 10).
7. **Never advance.** `available ≥ 0` for every account at every instant at every holding level;
   `owed ≤ owed_limit`; exhaustion pauses at the computed instant, floored to the nanosecond, after
   which `0 ≤ available < k¢` for a payer with `k` flows paused there (the sub-cent residues stay with
   the payer). Overdraft exists only for the outside world (funding rails), never for a party.

---

## 5. Where each primitive lives

| Core engine (pure math + ledger) | Policy plugins | Rails | Platform |
|---|---|---|---|
| account · rate/segment · flow · netflow · accrual · checkpoint · one-off payment · pool · fee · relay · runway + exhaustion instant + shared kill switch · limits (cap, ends_at, max_session, mandate gates) · bitemporal instants · finality + reversal · schedule (start, steps, cliff) · replay + statements · conservation checks | checkpoint and settlement **triggers** (`whichever first` of time, amount, transition) · funding policy (a controller: feed-forward plus proportional action with a dead band, leading slow rails by their delay) · payout policy (pull) · `on_underfunded` and `owed_limit` · hold periods · rail routing · default remaining member · display cadence | retry/backoff with idempotency keys · `exhaustMap` failover · `poll_ready` capacity and limits · finality horizons · `transfer_group` and split mapping · fee economics | live-stream sampling · debounced edits · extrapolated local ticker · webhooks |

`engine::math` implements every core primitive as pure functions (cheap, property-tested); the API
exposes flows, one-off payments and limits in the MVP, and pools, relays and schedules later, when
their rail mappings land.

---

## 6. Public vocabulary

**Nouns:** payer, payee, balance (available · pending · owed), flow, rate, pool with shares, relay,
fee, one-off payment (bonus, refund, adjustment), schedule (starts at · ends at · cap · nothing
until · steps), mandate (allowance), runway, settlement window, checkpoint (shown as "booked"), final
after, reversal, statement.
**Verbs:** open, pause, resume, set rate, close, pay once, split, relay, fund, pay out, hold, reverse.
**Banned on the public surface**: source, sink, netflow (say "net rate"), impulse,
tap, window, watermark, buffer, backpressure, frontier, pane, retraction.

---

## 7. Worked examples

**An agency relays a client's stream to three workers with a 15% fee.** Client → Agency at $90/h.
The agency opens a pool with shares 2:1:1 behind a 15% fee leg, fed by a relay flow at
`0.85 × 90 = $76.50/h`. Agency netflow `+90 − 76.5 = +$13.50/h ≥ 0`: no agency funding needed (law
of relay funding). Workers' tickers show $38.25, $19.125, $19.125 per hour — display rates; the ledger
books the split at each checkpoint. A 10-minute window posts $15.00: the gross is whole cents, so the
pool's leg is exactly $12.75 and the fee leg (the plug) exactly $2.25; member legs `floor(12.75 × 2/4)`
= $6.37, $3.18, $3.18 = $12.73; the two remaining cents go to the remaining member: $6.39 + $3.18 +
$3.18 + $2.25 = $15.00 (split exactness). At Level 0 on Stripe: one draw on the client's cash balance,
four transfers under one `transfer_group`; the agency's account only ever receives its margin. If the
client's runway hits zero at 14:07:13.250, the shared kill switch pauses the inflow *and* — the agency
having no runway of its own — the three outflows at that instant (upstream gate).

**An API paid per second by many agents.** An operator holds **one** prefunded balance and grants each
of its fifty agents a mandate (`max_rate` $10/h, `max_per_interval` $50 per `P1D`); the agents are
sub-payees of the operator, never payers. Each opens a `heartbeat` flow to the API's payee at
$0.002/s on its first request (doc 08 §9); the lease pauses it when calls stop. The API's netflow is
$360/h while all are active; no merge object exists. Checkpoint trigger: whichever first of every 10
minutes or accrued ≥ $1.00; payouts pulled nightly. The operator's exhaustion pauses all fifty flows
at one instant (the shared kill switch); an agent over its `max_per_interval` is refused for the rest
of that day, not queued.

**A contractor schedule with a cliff.** $50/h, starts 2027-01-04, nothing until 2027-04-01, raise to
$55/h on 2027-07-01, ends 2027-12-31. Before January the flow is cold. From January accrual runs and
checkpoints book into `pending`; `available` stays zero until April 1, when the pending balance is
released in one step — every window was funded, nothing was advanced. Had the flow closed in March,
the cliff condition would not have been met and the `pending` balance would have returned to the payer
in one entry at close. The raise is a pre-declared segment boundary; the end date a take-until booked
at open; monthly payouts are the payout policy's steps, not the rate's.

**An employer's runway as a setpoint.** Process variable `R = available / (−n)`; actuators: bank debit
(one to four days of dead time, cheap) and card (instant, 2.9% + $0.30). The setpoint `R*` must be at
least the slowest actuator's **replenishment dead time** — doc 07 §1.2's validation rule — so with
bank debits `R* ≥ 4 days`; a 4-hour setpoint is sound only when the sole actuator is instant (card).
The right controller is feed-forward plus proportional action with a dead band and anti-windup: top up
by `(R* − R) × (−n)` when `R < R* − dead band`, cap the daily top-up, lead the slow actuator by its dead
time and let the card cover only the gap. All of it is a funding-policy plugin; the core supplies `R`,
`n`, the exhaustion instant and the booked pause.

**A dispute arrives 30 days later.** A $500 card funding on day 0 fed checkpoints on days 0–7; the
hold was 7 days, so by day 8 the money was `available` and partly paid out. On day 30 a reversal of
−$500 lands with `effective_at` = day 0, `recorded_at` = day 30; `final_through` had passed and
allowed lateness was exceeded, so it debits the platform's reserve, not the payee (laws 6 and 7).
Day-0 statements re-render with the reversal shown as a late entry.
