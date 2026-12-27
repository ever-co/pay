# 04 — The flow engine: exact accrual, checkpoints, runway and the guarantee

> This is the heart of the framework: the part an Ever Now, an Ever Ops or a marketplace would embed
> even if they used none of the rest. It follows Ever Now's metering engine almost unchanged and
> generalises it from "a slot" to "a flow between any payer and any payee". Where this document
> differs from it, it says so (§13).

---

## 1. The design in one page

**The meter does not tick.** Time is continuous, so elapsed time is *derived*, not *reported*: the
amount a flow has earned at any instant is a pure function of its **segments** (spans at one rate in
one state) and the instant you ask about. There is no timer per flow, no row per second, no event
stream to ingest. The only writes are **state transitions** (open, pause, resume, rate change,
close) and **checkpoints** (a ledger entry freezing an interval). A million active flows cost the
database nothing between transitions.

**Arithmetic is exact.** A rate is a rational number of nanominor units per nanosecond (a nanominor
is 10⁻⁹ of one cent, 10⁻¹¹ of a dollar). Accrual is integer arithmetic in `i128`. Cents appear only at
a checkpoint, and the sub-cent remainder is carried, so the sum of every checkpoint over a flow's
life **plus the carried residue** equals the flow's exact accrual, and the booked cents alone are
within one cent of it at every instant — no float, no drift, no "rounding error repeated a million
times".

**Every instant is the instant money stopped, not the instant we noticed.** A lease that expired at
10:00:00.000 ends its segment at 10:00:00.000 even if the worker that records it runs four seconds
late. A payer whose balance ran out at 14:07:13.250 has every flow paused at 14:07:13.250. Retries,
crashes and slow jobs change *when the database learns* a fact, never *what the fact is*.

**The guarantee is a computed instant, not a reaction.** For each payer the engine knows
`t_exhaust = now + floor(available / Σ(active rates))` — floored to the whole nanosecond — and books
the pause there. Nothing accrues past the money.

**The engine is pipe-agnostic.** Every flow references a **pipe** (`pipe_`, defined in doc 02): the
configured path its money travels — funding shape, holder, rails, payout control. The engine never
reads it for arithmetic: accrual, checkpoints and the computed instants depend only on segments and
the clock. What a pipe supplies is the **`funded` gate** (§2.6): a balance pipe derives it from
runway and exhaustion (§6); a direct pipe, where the payer's card or bank is charged on the payee's
own account per block or per settlement window, derives it from "the next block was authorized" or
"the window's charge succeeded" (§6.8). Either way the flow pauses at a computed instant, never at
the instant a job noticed.

---

## 2. Types

### 2.1 Instants
UTC nanoseconds since the Unix epoch, `i64`, stored as `BIGINT` (good until the year 2262). One
clock — the database's `clock_timestamp()` captured at the start of the transaction that records a
transition — so two nodes never disagree about *now*. Observed instants are **microseconds widened to
nanoseconds** (`clock_timestamp()` is microsecond-precise; the engine multiplies by 1 000); computed
instants (`t_exhaust`, `t_cap`, `lease_until`) are genuine nanosecond values. One type carries both.

Every write takes its instants **and its ids** from one injected **time-and-id provider**: `now`
(`effective_at` when the transition is "now", and `recorded_at` always), and the ULIDs of the rows it
creates. In production the provider is the transaction's clock plus a random ULID source; under a test
clock it is the test clock plus a deterministic ULID sequence, and jobs are keyed by `test_clock_id` so
clock time and real time never share a `run_at`. That injection is what makes doc 15's standing test
10 (byte-identical replay) possible. Wall-clock time zones exist only in statements (doc 05 §8) and
never in the engine.

### 2.2 Money
`Money { minor: i64, currency: Currency }` — signed minor units, checked arithmetic, no float
constructor, not `Ord` across currencies. The same type as Ever Now's `ever-now-core::Money`.

### 2.3 Accrued
`Accrued(i128)` — nanominor units: `1 minor unit = 10⁹ nanominor`. Range check: the largest flow we
will ever see — ten years at $10,000 per second — is `10 × 3.15·10⁷ s × 10⁶ ¢/s × 10⁹ = 3.15·10²³`,
against an `i128` max of `1.7·10³⁸`. The intermediate that matters is not the total but the product
`num × Δ` inside one segment (§3.1): with `num ≤ 10¹⁸` (§2.4) and `Δ ≤ Δ_max = 3.16·10¹⁷ ns` (ten
years — a flow lives at most ten years, so no segment is longer; see §2.4) it is at most `3.2·10³⁵`,
below `2¹²⁷ ≈ 1.7·10³⁸` with room to spare. Every multiplication in the accrual path is a **checked**
`i128` multiply anyway; overflow is an error, never a wrap.

### 2.4 Rate
```rust
/// Money per unit of time, as an exact rational: `num` nanominor per `den` nanoseconds.
pub struct Rate {
    num: i128,       // nanominor
    den: u64,        // nanoseconds; never zero
    currency: Currency,
}
```
Construction from the API shape `{ amount: "120.00", currency: "USD", per: "hour" }`:

1. Parse `amount` as a decimal with at most `exponent(currency) + 7` fractional digits (for USD, 9
   decimal places of a dollar). That is the **input precision**: 10⁻⁹ USD, which is 100 nanominor.
   The **internal unit** is the nanominor, 10⁻¹¹ USD — two decimal places finer than any input, so
   every accepted amount is an exact integer of nanominor. More digits are refused, not rounded.
2. `num = amount × 10^(exponent + 9)` — exact, because step 1 bounded the digits.
3. `den` = the period in nanoseconds: `second` 10⁹ · `minute` 6·10¹⁰ · `hour` 3.6·10¹² · `day`
   8.64·10¹³ · `week` 6.048·10¹⁴ · ISO-8601 duration `PTnHnMnS` → ns.
4. Reduce by `gcd(num, den)`.

`$120/hour` → `num = 1.2·10¹³`, `den = 3.6·10¹²` → reduced `10 / 3` nanominor per nanosecond:
exactly 3⅓, which no decimal type can hold and this one holds trivially.

**No `month` or `year` period exists.** A month is 28–31 days and a year 365 or 366; a rate per month
is a *calendar* statement, not a physical one. A salary is expressed as a rate per hour, day or week
against a schedule, or a flow carries a `cap` of the monthly amount. (Ever Now's engine makes the
same choice for the same reason: a type that lists `Month` beside `Second` smuggles a calendar
into a physical quantity, and the first bug is a month that silently prices at 30 days.)

Limits, enforced at construction:

- `amount > 0`; `1 s ≤ per ≤ 1 week`, in whole seconds.
- **Rate bound:** `num / den ≤ 10⁶` nanominor/ns, which is exactly $10 000 per second (10⁴ $/s ×
  10¹¹ nanominor/$ ÷ 10⁹ ns/s). A sanity bound, raised by configuration up to the overflow bound
  below, never silently.
- **Overflow bounds**, checked separately on the reduced rational and never configurable: `num ≤
  10¹⁸` and `den ≤ 10¹⁵`. With `Δ_max` = ten years = `3.16·10¹⁷ ns` this gives `num_max × Δ_max <
  2¹²⁷`, so the product in §3.1 cannot overflow for any segment of any flow. (For every period in
  whole seconds, `den` carries a factor 10⁹ that cancels against `num`'s 10^(exponent+9), so a reduced
  `den` is at most the period in seconds, ≤ 6.05·10⁵, and a reduced `num` at the rate bound is under
  10¹²; the bounds are far from any real rate and exist to make the proof trivial.)
- A flow lives at most ten years: `ends_at − starts_at ≤ 10 y` at validation, and a flow without
  `ends_at` has one implied at `open + 10 y`. No segment can therefore exceed `Δ_max`.

### 2.5 Segment
```rust
pub struct Segment {
    seq: u32,             // gapless per flow
    from_ns: i64,
    through_ns: Option<i64>,   // None = the open segment
    rate: Rate,
    state: SegmentState,       // Accruing | Paused { reason }
}
```
A flow's history is its ordered segments. **Exactly one segment is open** while a flow is not closed.
Adjacent segments abut: `segments[i].through_ns == segments[i+1].from_ns`. Only `Accruing`
segments contribute to accrual; `Paused` segments are kept so that a statement can show *why* the
meter stopped and for how long. Every **stored** segment has `from_ns < through_ns`: a zero-length
segment is legal in the arithmetic (it accrues zero) but is never written — see §4 for how two
transitions at one instant collapse — so the schema may enforce the strict inequality (doc 14).

### 2.6 Flow state
```rust
pub struct FlowState {
    requested: Requested,       // what the integrator asked for: Running | Paused | Closed
    funded: bool,               // payer has runway > 0
    lease_valid: bool,          // heartbeat flows only
    within_session: bool,       // max continuous session not exceeded
    within_schedule: bool,      // starts_at ≤ now < ends_at
    within_cap: bool,           // accrued < cap
    within_mandate: bool,
    attended: bool,             // someone confirmed work is happening since the engine last paused it
}
// effective = Running iff requested == Running && every gate is true
```
Separating **requested** from **effective** state is what keeps resumption honest: when the payer
funds again, `funded` flips to true and the flow resumes as soon as the other gates pass, *because
the integrator never asked it to pause*. The integrator's intent is a stored fact; Ever Pay's gates
are derived facts; no code path has to remember "was it paused by us or by them?".

The `funded` gate is supplied by the flow's pipe (§1): runway for a balance pipe (§6), a successful
authorization or charge for a direct pipe (§6.8). The `attended` gate is what stops idle time being
paid: it is set at `open`, by `resume` and by every `heartbeat`, and **cleared whenever the engine
pauses the flow itself** (`underfunded`, `max_session`). So a `heartbeat` flow whose payer funds
again resumes from its **next heartbeat's arrival**, and a `clock` flow only on an explicit
**`resume`** — nothing resumes at the funding's own instant, and a contractor who stopped working
when the money ran out is not paid for the gap. A `max_session` pause clears the same way: by a
`resume` or a heartbeat, never by itself.

---

## 3. Accrual arithmetic

### 3.1 The formula
For one accruing segment of length `Δ` nanoseconds at rate `num/den`:

```
accrued_nanominor(segment) = floor(num × Δ / den)
```

For the flow through instant `t`:

```
accrued(t) = Σ over accruing segments s:  floor(num_s × (min(through_s, t) − from_s) / den_s)
```

The product is a **checked `i128` multiply, then one integer division** — never divide first, never
a float: `num.checked_mul(Δ)` (an error on overflow, which §2.4's bounds make impossible for a legal
flow) followed by `/ den`, which for non-negative operands is the floor.

Each segment loses strictly less than **one nanominor** to the floor — 10⁻⁹ of a cent — and that is
the **only** rounding anywhere above the ledger. A flow with ten thousand segments is exact to
10⁻⁵ of a cent. The loss is deterministic and favours the payer by a quantity no currency can
express; it is recorded here so nobody later "fixes" it with a float.

### 3.2 Worked example — 14 minutes 32 seconds at $120 per hour
- Rate `$120/h` → `num = 10, den = 3` (after reduction; nanominor per ns).
- Elapsed `14 m 32 s = 872 s = 872 000 000 000 ns`.
- `accrued = floor(10 × 872·10⁹ / 3) = floor(2 906 666 666 666.67) = 2 906 666 666 666` nanominor.
- In cents: `2 906 666 666 666 / 10⁹ = 2906.666 666 666` → **$29.06** plus a residue of
  `666 666 666` nanominor (0.667 ¢) that the next checkpoint carries forward.

The payee's screen shows **earned `$29.06`** ticking — display rounds **down** to the cent, so the
screen never shows a cent the ledger has not earned yet; the sub-cent residue may be shown beside it
(`+0.67¢`) when that helps. The number that ticks is labelled *earned*; **`available` does not
tick** — it steps to `$29.06` when the checkpoint books it. The ledger holds `$29.06` plus the exact
residue; nothing is lost and nothing is invented.

### 3.3 The checkpoint invariant
Each flow stores `settled_minor: i64` (cents already booked) and `residue: i128` (nanominor carried):

```
settled_minor × 10⁹ + residue == accrued(settled_through)      and      0 ≤ residue < 10⁹
```

A checkpoint through instant `T`:
```
total     = accrued(T)                               // i128 nanominor, exact
new_minor = floor(total / 10⁹)
post      = new_minor − settled_minor                // the cents this checkpoint books
residue'  = total − new_minor × 10⁹
```
`post` is what the ledger entry moves. The invariant is re-asserted after every checkpoint by a
database `CHECK`-equivalent trigger on the flow row and by a property test that replays random
segment histories with random checkpoint instants and compares against a single exact evaluation:
**the sum of all checkpoints plus the final residue equals `accrued(T)` exactly**, and the booked
cents alone are within one cent of it. A checkpoint whose `post` is zero writes no ledger entry; it
only advances `settled_through`.

**Where the last residue goes.** When a flow closes — by `close`, `ends_at`, `cap` or exhaustion — the
final sub-cent residue is not booked: that money never left `payer:final` and stays there. It is the
only accrued money a payee does not receive, it is under one cent per flow lifetime, and the
statement shows it. "The payer ends at zero" is therefore stated precisely in §6.2 as
`0 ≤ payer.available < k¢`.

### 3.4 Fees ride the same arithmetic — and the Ever fee leg is the plug
**What the fee is.** Ever's fee is a **per-second amount per flow**: a fee rate fixed at `open` (and
re-derived at every `set_rate`) as a fraction `φ_c` of the flow's rate — default 0.5%, capped per flow
by configuration so the effective fraction never exceeds 0.5%. It is shown to everyone as money per
second and per hour — for the $120/h flow, *"$0.000167 per second · $0.60 per hour"* — and
**never as a percentage** (the Ever-wide rule: show value per second). A platform's application fee
is a second leg at its own fraction `φ_a` of the gross. Both are fractions of the **gross**, never of
each other; at one checkpoint they add (`φ = φ_c + φ_a`). Fees stacked across hops — a relay's fee,
then a pool's — multiply, because each hop's gross is the previous hop's net (doc 18 law 4).

**Who absorbs rounding.** The **payee never loses a cent to rounding**: the payee leg is floored with
its own residue carried, exactly like the gross in §3.3, and **Ever's fee leg is the plug** that takes
what is left. Fractions are held as integer basis points, so every intermediate below is an exact
integer of nanominor. At each checkpoint:
```
gross_minor     = post                                                  // cents, from §3.3
payee_exact     = gross_minor × 10⁵ × (10 000 − bps_c − bps_a) + payee_residue
payee_minor     = floor(payee_exact / 10⁹);     payee_residue'   = payee_exact mod 10⁹
fees_minor      = gross_minor − payee_minor                             // ≥ 0 always
app_fee_exact   = gross_minor × 10⁵ × bps_a + app_fee_residue
app_fee_minor   = min(floor(app_fee_exact / 10⁹), fees_minor)
app_fee_residue'= app_fee_exact − app_fee_minor × 10⁹
ever_fee_minor  = fees_minor − app_fee_minor                            // the plug; ≥ 0 always
```
`payee_minor ≤ gross_minor` because `(1 − φ) ≤ 1` and the residue is under one cent, so the fee total
is never negative; `app_fee_minor ≤ fees_minor` by the `min`, so Ever's leg is never negative either.
The `min` can bind only when Ever's exact share of a checkpoint is under one cent (a gross below $2
at 0.5%) and both residues happen to round up together; the withheld cent then rides in
`app_fee_residue` into the next checkpoint, so the platform's fee is still exact over the flow's
life. Over a flow's life, therefore: `payee = floor(Σgross × (1 − φ))` to the cent, the application
fee equals its fraction to the cent, and Ever's fee is the remainder — its fraction within two cents.

**Worked example** — 14 m 32 s at $120/h, `post = 2906` cents, `bps_c = 50`, no platform
fee: `payee_exact = 2906 × 10⁵ × 9 950 = 2 891 470 000 000` → `payee_minor = 2891`, residue
`470 000 000`; `ever_fee_minor = 2906 − 2891 = 15` (its exact share is 14.53¢; the 0.47¢ the plug took
this time is in the payee's residue and comes back at the next checkpoint). The fee shown is
"$0.000167 per second · $0.60 per hour". With a platform fee of `bps_a = 100` as well: `payee_exact =
2906 × 10⁵ × 9 850 = 2 862 410 000 000` → `2862` (residue `410 000 000`); `fees_minor = 44`;
`app_fee_exact = 2906 × 10⁵ × 100 = 29 060 000 000` → `29` (residue `60 000 000`); `ever_fee_minor =
44 − 29 = 15`; `2862 + 29 + 15 = 2906`.

**Payer-side surcharge leg** (spec 008 FR-083, doc 13 §2). A platform may add a surcharge the *payer* pays on top of the rate (Ever Now's buyer fee). It is a separate leg to `fees:app:{account}`, never part of the payee's gross, and the payer's outflow becomes `rate + surcharge`; runway, `t_exhaust` and the direct pipe's block size are computed on that total outflow, so a surcharge shortens the runway exactly as it spends the money.

This replaces Ever Now's four-leg rule, which made the payee the plug because there each
leg became an external movement per settlement. In Ever Pay the payee's credit is a ledger entry and
payouts aggregate many checkpoints (doc 06), so the payee leg can be exact and Ever — whose fee is
revenue, not someone's wage — absorbs the dust. Doc 05 §9 and doc 18 law 4 state the same rule.

---

## 4. Transitions

Every transition runs in **one database transaction** with the flow row locked (`SELECT … FOR
UPDATE`) and, when it touches a payer's balance commitments, the payer's advisory lock taken first
(§6.3 fixes the order). The transaction records the transition's **effective instant** `t`, closes
the open segment at `t`, opens the next one, writes the outbox event, and — when the transition is a
checkpoint boundary — posts the ledger entry. All of it commits or none of it does.

| Transition | Effective instant `t` | Segment effect | Checkpoint? |
|---|---|---|---|
| `open` (no `starts_at`) | now | first segment `Accruing` from `t` | no |
| `open` with `starts_at` | `starts_at` | first segment `Paused{scheduled}` from now, `Accruing` from `starts_at` | no |
| `pause` (by app) | now | close open → `Paused{by_…}` | **yes** |
| `resume` (by app) | now | close open → `Accruing` (if all gates pass) | no |
| `set_rate` | now (or a future `effective_at`) | close open → `Accruing` at new rate | **yes** (at the boundary) |
| `heartbeat` | now | updates `lease_until`, sets `attended`; if the flow is paused `underfunded`/`max_session` and every gate now passes → `Accruing` from the heartbeat's arrival | no |
| lease expiry | `lease_until` (**past**) | close open at `lease_until` → `Paused{lease_expired}` | **yes** |
| exhaustion (balance pipe) | `t_exhaust` (past or now) | close open at `t_exhaust` → `Paused{underfunded}`; clears `attended` | **yes** |
| authorization or charge failed (direct pipe, §6.8) | block or window end (past or now) | close open at that instant → `Paused{underfunded}`; clears `attended` | **yes** |
| `ends_at` reached | `ends_at` | close at `ends_at` → `closed` | **yes** (final) |
| cap reached | `t_cap` (computed, §7) | close at `t_cap` → `closed` | **yes** (final) |
| `max_session` reached | `session_start + max` | → `Paused{max_session}`; clears `attended` | **yes** |
| `close` (by app) | now | → `closed` | **yes** (final) |
| funding arrives while `underfunded` | now | `funded` flips to true; **no segment change** — the flow resumes at the next `resume` (`clock`) or `heartbeat` (`heartbeat`), from that signal's instant | no |
| periodic checkpoint | now | none | **yes** |

**Two transitions at one instant collapse.** When a transition's effective instant equals the open
segment's `from_ns` (a pause and a rate change in the same millisecond; a pause requested at exactly
`t_exhaust`), the engine does not close a zero-length segment and open another: it rewrites the open
segment's rate and state **in place**, in request order, so the stored history never contains a
segment with `from_ns == through_ns`. Zero-length segments are legal in the arithmetic (they accrue
zero) and are exercised by the property tests, but **never stored**; the checkpoint such a boundary
would post is zero and writes no entry (§3.3).

**Rate changes are consented.** A `set_rate` that *raises* the rate requires the payer's standing
permission (the mandate's maximum, or the payer being the caller); a *lowering* is always allowed.
A platform may change rates under its mandate; a payee may never raise their own rate.

---

## 5. Time sources

### 5.1 `clock`
The integrator owns the timer: `resume` and `pause` are the only signals. Ever Pay adds one safety:
`max_session` (default 24 h, configurable 1 h – 7 d). A `max_session` pause — like an `underfunded`
pause — clears **only on an explicit `resume`**; a `clock` flow never resumes by itself, not on
funding and not on the clock (§2.6). This is the mode Ever Now uses for a running slot.

### 5.2 `heartbeat`
The flow runs only while the integrator keeps renewing a **lease**:

- `lease_ttl` default 60 s, minimum 5 s, maximum 1 h.
- `POST /v1/flows/{id}/heartbeat` sets `lease_until = now + lease_ttl`. It is a cheap write (one
  column) and is rate-limited to one per `lease_ttl / 10`.
- A sweeper job finds flows with `lease_until < now` and ends their segment **at `lease_until`**,
  reason `lease_expired`. The next heartbeat opens a new accruing segment from its own arrival
  instant; the gap is unpaid.
- Recommendation to integrators, stated in the SDK docs: heartbeat every `lease_ttl / 3`.

This is "I pause, the flow pauses; I resume, it resumes" made crash-safe: a tracker
that dies cannot drain a payer, and a payee is paid for every second their tracker was alive.

### 5.3 `reported`
No live accrual. The integrator posts **work intervals** after the fact:
```
POST /v1/flows/{id}/intervals   [{ "from": "...", "to": "..." }, …]
```
Rules: intervals may not overlap each other or earlier reports; may not be in the future; must fall
inside the flow's lifetime and inside the `reporting_window` (default 7 days back); each is priced
at the rate in force at that time (segments still carry the rate schedule). The report is one
checkpoint: the reported time is accrued and booked at once.

A reported interval is money for work already done, so the guarantee of §6 cannot stop the work.
Reported flows therefore run in **arrears** (doc 07 §1.1 and §1.3): if the payer's available balance
covers the report, it is booked payer → payee like any checkpoint; if not, the uncovered part is
booked to the payee's **owed** account, visible to both, and moves to `available` when funding lands.
The flow is marked `underfunded` and no further intervals are accepted while `owed > owed_limit`.

**Intervals may arrive out of order.** An interval that ends before the flow's `settled_through`
(still inside the `reporting_window`) is accepted and booked as a **signed late entry**: its own
`effective_at` (the interval's instant), today's `recorded_at`, priced at the rate in force then. The
flow's `settled_through` **never moves back**; statements for the earlier period re-render with the
late entry shown as such (doc 18 primitive 13).

---

## 6. The guarantee: runway and exhaustion

### 6.1 Net rate and runway — for every account (doc 18)
Every account has a **net rate** `n_a = Σ inflow rates − Σ outflow rates`, piecewise-constant like
the rates themselves, so its balance between checkpoints is `B(t) = B(t₀) + n_a × (t − t₀)` — one
multiplication per read whatever the number of flows. Merge
needs no object: many payers into one payee is the payee's net rate. For an account whose net rate is
negative (a payer, or a relay paying out more than it receives):
```
runway     = floor(available_nanominor / (−n_a))      (whole ns; ∞ if n_a ≥ 0)
t_exhaust  = now + runway
```
The division is **floored to the nanosecond** (`n_a` is a rational, so this is one checked `i128`
multiply by its denominator and one integer division), which is what makes the accrual through
`t_exhaust` never exceed `available`.
Exposed on the party (`GET /v1/payers/{id}` → `runway`, `exhausts_at`; the same fields on a relaying
payee) and in the live stream.

### 6.2 Booking the exhaustion
Whenever a payer's `available` or `outflow` changes (funding succeeded, flow opened/resumed/paused/
closed, rate changed), the engine recomputes `t_exhaust` inside the same transaction and upserts one
**job** for the payer at `run_at = t_exhaust`. The job, when it runs — on time or late — re-derives
`t_exhaust` from the ledger (the money may have moved) and, if it is in the past or now, closes every
accruing segment of that payer **at `t_exhaust`** with reason `underfunded`, posting the final
checkpoints. Because the segments end at the computed, floored instant, those checkpoints never book
more than the payer had — and because each of the `k` flows is floored to cents, they book slightly
less: **after exhaustion `0 ≤ payer.available < k¢`**, the unbooked sub-cent residues staying in
`payer:final` (§3.3). The payees receive everything that was funded, to the cent; nobody receives a
nanominor that was not. Standing test 2 (doc 15 §2) states this as
`Σ payee credits + Σ fee legs = funded − dust`, with the dust under `k` cents.

A late job never creates an unfunded accrual; it only records one late. A funding that lands between
the computation and the job moves `t_exhaust` into the future and the job finds nothing to do.

### 6.3 Lock order, sharding and hot accounts
**Within one payer:** `payer advisory lock → flow row lock → ledger tail` — always in that order,
never partially. Two flows of one payer checkpointing concurrently serialise on the payer lock.

**Across payers:** a transaction that must touch two payers' commitments (a pool whose member is
itself a payer; a relay's inflow and outflow) takes the payer locks in **ascending payer id** — one
global order, so no cycle and no deadlock is possible. The common relay path does not even need two
locks: the inflow's checkpoint commits in its own transaction, and a **second transaction** then books
the outflow checkpoint behind it, never past the inflow's `settled_through` (doc 18 law 5). Two payers
therefore contend only in the rare two-payer transaction, and then in a fixed order.

**One sharding rule.** A ledger entry is sharded **by payer id**; an entry with no payer — a fee
sweep, an adjustment, an FX revaluation — goes to the fixed **`platform`** shard. The hash chain and
the tail lock follow the shard (doc 05 §6), so unrelated payers never serialise on one row.

**Hot accounts.** The accounts every payer's checkpoint touches — `fees:ever`, each platform's
application-fee account, `rail:R:funds` — would otherwise be a global row updated by every entry in
the system. They are **sharded**: each shard carries its own sub-account (`fees:ever:{shard}`), an
entry credits the sub-account of its own shard, and a read **sums the sub-accounts**; where a cached
total is kept, it is applied asynchronously from the committed entries and checked by `verify-ledger`
like every other running total. No entry ever waits on another payer's shard.

These facts are asserted by a concurrency test that races a funding, a checkpoint and an exhaustion
on one payer, and relays between two payers in both directions, and proves the invariant of §6.4
holds in every ordering.

### 6.4 The invariant, as the test states it
> For every payer `P` and every committed database state:
> `Σ accrued-but-unbooked over P's accruing flows ≤ P.available`
> and after exhaustion `0 ≤ P.available < k¢` (k = the flows paused at that instant) and no flow of
> `P` is accruing.

### 6.5 Opening and resuming
A flow may not open or resume unless the payer's runway after the change is at least
`min_runway_to_start` (default 60 s), unless the flow runs in arrears. Refusal is an ordinary
`402`-class API error naming the shortfall and the payer's funding sources — the integrator can
trigger a funding and retry.

### 6.6 Warnings
The funding policy's `runway_min` (doc 07) fires `payer.runway_low` and starts a funding long before
`t_exhaust`. Exhaustion is the backstop, not the mechanism.

---

### 6.7 Composition: pools, fees, relays, one-off payments (doc 18; later at the API)
The engine's pure layer implements the composable primitives; their rail mappings come later.

- **Pool split.** Members hold shares `u_j`, `U = Σ u_j`. At a checkpoint of gross `post`:
  `post_j = floor(post × u_j / U)`, the remainder to the designated **remaining member** (default the
  pool owner); per-member caps fill in declared order, excess to the remaining member. **The split at
  the checkpoint is the ledger truth.** The derived per-member rates `r · u_j / U` exist for display
  only (a member's ticker) and are never booked; a share change is a boundary for the next split, not
  a segment on anything stored. Property: `Σ post_j = post` for every random share vector and amount.
- **Fee legs.** A fee at fraction φ yields `r_net = (1 − φ) r`; fees at one hop are legs on the same
  gross and add, fees stacked across hops multiply; a fee distributes over a split when rounding is
  deferred to the checkpoint; the Ever fee leg is the plug (§3.4).
- **Relay laws.** For account B with inflow `r₁` and outflow `r₂`: (i) *funding* — opening or raising
  an outflow that would make `n_B < 0` is refused unless B has a funding policy with runway; (ii)
  *settled-through order* — B's outflows are checkpointed only behind its inflow (§6.3), so
  `settled_through(out) ≤ settled_through(in)` and B's booked balance never dips below zero between
  windows; (iii) *upstream gate* — when the inflow pauses (by the payer, or by the payer's
  exhaustion), B's outflows pause **at the same instant** unless B has its own runway (a funding
  policy and `available > 0`), in which case they run on B's balance and B's own `t_exhaust`. Without
  (iii) a downstream ticker would show money no one has funded. Property: random relay graphs never
  produce a negative booked balance at any checkpoint, and no downstream flow accrues while its
  upstream is paused and the relay has no runway.
- **One-off payments** are single entries at an effective instant; they commute with flows and are
  split and tapped like a checkpoint amount.
- **Reversals** are signed entries with the original's `effective_at` and today's `recorded_at`;
  inside the hold period they reduce `pending`, outside it the reserve absorbs them (doc 05 §5).

### 6.8 Direct pipes: the same gate from a different fact
In a **direct pipe** (the MVP `stripe_direct`: the payee's own Stripe account, the payer's saved card
or bank charged on it for the seconds worked, Ever's per-second fee taken as an application fee) no
balance sits anywhere Ever controls, so there is no `available` to divide by and no `t_exhaust`. The
pipe supplies the `funded` gate from the rail instead:

- **Cards** — the pipe authorizes a **block** of runway ahead (doc 07 §1.1 `reserve`) and captures what
  accrued at the block's end. The flow is funded through the block's end; if the **next block cannot
  be authorized** (declined, expired instrument, issuer limit), the flow pauses **at the block end**
  with reason `underfunded`, and every segment ends there even when the decline is learned later.
- **Bank** — the pipe charges once per settlement window for what accrued. If the **window's charge
  fails**, the flow pauses **at the window end**; the failed window's accrual is **owed** (§5.3), never
  `available`.

The engine sees exactly what it sees from a balance pipe: a computed instant and a gate. The
`attended` rule (§2.6) applies unchanged — a successful re-authorization flips `funded`, and the flow
resumes at the next `resume` or heartbeat. The payee's `available` in a direct pipe is the provider's
own balance, mirrored, never computed by Ever (doc 15 §2, test 3).

## 7. Caps, schedules and sessions — the other computed instants

Exactly like exhaustion, these are instants the engine computes and books rather than conditions
it polls:

- **`cap`** — `t_cap` solves `accrued(t) = cap` on the open segment: `t_cap = from + ceil((cap_nano −
  accrued_before) × den / num)`. The division is rounded **up** to the whole nanosecond, so
  `accrued(t_cap) ≥ cap` and the cap is reached exactly rather than missed by a fraction; the segment's
  accrual is clamped at `cap` (the clamp is under `num/den` nanominor — a thousandth of a cent even at
  the rate bound). One job at `run_at = t_cap`; at that instant the flow closes with a final checkpoint
  of exactly `cap`. A cap is **gross of fees**: it bounds what the payer pays, so the payee's net at the
  cap is `cap × (1 − φ)` and the fee legs come out of the cap (§3.4).
- **`ends_at`** — one job; closes at `ends_at`.
- **`max_session`** — one job per accruing segment at `from + max_session`; pauses at that instant.
  The pause clears only on an explicit `resume` or, for a `heartbeat` flow, its next heartbeat
  (§2.6) — never by itself.

All three jobs are idempotent: they re-derive the instant from current state and act only if it is
due. A rate change moves `t_cap`; the transition that changes the rate re-schedules the job.

**Schedules** (doc 18 primitive 15) are segments declared in advance: `starts_at` (cold until then),
pre-dated rate changes, steps, and **`nothing_until`** — a cliff under which accrual runs and
checkpoints book into `pending`, with `available` released in one step at the cliff instant. The cliff
is a *hold*, not a rate rule: every window was funded by the payer first, so never-advance is
untouched. **If the flow closes before the cliff** — by `close`, `ends_at`, a cap or the payee's
offboarding — the cliff condition was not met and the `pending` balance is **returned to the payer**
in one entry (`payee:pending → payer:final`) at close; only a flow that reaches `nothing_until`
releases it. A cliff is a condition of earning agreed at `open`, and the flow's terms say so in words.
Cliffs are off by default for individual freelancers (prompt-payment laws) and allowed on
business-to-business and agent pipes (doc 07). Exponential and back-weighted
shapes are refused at validation.

---

## 8. Rate models (pricing plugins)

A **rate model** turns a flow's segments into money. It is a pure plugin — no I/O, no clock, no
randomness — and *cumulative*: `price(segments, t)` returns the total through `t`, never an
increment, so checkpoint boundaries are provably irrelevant to the total (cumulative is forced, not
stylistic: under tiered pricing the 101st minute depends on the first 100).

| Model | When | What it computes |
|---|---|---|
| `flat` | MVP | §3.1 exactly — the segment rates |
| `scheduled` | MVP | Same, with future-dated rate changes ("$100/h until Monday, then $110/h") — just segments opened by a job at `effective_at` |
| `overtime` | Later | A multiplier after `n` hours per day/week in the payee's calendar (US 1.5× after 40 h); the model carries the calendar, the engine does not |
| `tiered` | Later | Volume rungs over the flow's cumulative time |
| `minimum` | Later | "At least N minutes once started" (a flow that closes early still earns the minimum) |

Every model is behind a Cargo feature of one `rate-models` crate rather than a crate each, as in
Ever Now: a pure function with no schema, route or state is a *contribution*, and graduates to its
own crate the day it grows one.

---

## 9. Live display without network traffic

The server never streams ticks. It sends a **sync** whenever the flow's state changes and at most
once a minute otherwise:
```json
{ "flow": "flow_…", "settled": "29.06", "residue_nano": 666666666,
  "rate": { "num": "10", "den": "3" }, "state": "accruing",
  "settled_through": "2026-10-31T14:14:32.000000000Z",
  "stops_at": "2026-10-31T16:02:41.000000000Z",
  "server_now": "2026-10-31T14:14:32.004000000Z" }
```
- **`settled_through`** is the instant of the last checkpoint: `settled` and `residue_nano` are the
  flow's exact accrual *through that instant* and nothing later. (It was once called `since`, and the
  old name invited counting the settled interval twice.)
- **`stops_at`** is the earliest of `exhausts_at`, the cap instant `t_cap`, `ends_at`, `lease_until`
  and the session end `session_start + max_session` — the first instant at which the engine will stop
  this flow if nothing else happens. The client **clamps** to it, so a page whose stream is down
  (constitution V) never ticks past money the engine will not book.

The client computes, every animation frame, with `skew = server_now − client_receive_time` applied
once:
```
t           = min(client_now + skew, stops_at)
earned_nano = settled × 10⁹ + residue_nano + rate × max(0, t − settled_through)
display     = floor(earned_nano / 10⁹) cents, labelled "earned"      // rounds down, never up
```
and shows nothing ticking when `state` is not `accruing`. **Worked:** at `settled_through` the ticker
shows `$29.06`; sixty seconds later `earned_nano = 2 906 666 666 666 + 10/3 × 60·10⁹ =
3 106 666 666 666` → `$31.06`; at `stops_at` (1 h 48 m 09 s on, when this payer's remaining $216.30
runs out: `21 630 000 000 000 × 3/10 = 6 489·10⁹ ns`) it stops at `24 536 666 666 666` → `$245.36`
and stays there until the next sync. `available` is **not** in the
ticker: it is a separate field that steps at each checkpoint, and the payee's page shows the two
numbers with their two labels. A minute of drift between syncs on a $120/h flow is at most the clock
skew of the device — tens of milliseconds, a tenth of a cent — corrected at the next sync. The
displayed number is always derived from the same facts the ledger will book, so the ticker and the
statement never disagree about anything but the sub-cent residue the ticker drops and the ledger
carries. The 1 000 shared test vectors of spec 002 US7 include syncs taken **mid-flow** — a
`settled_through` strictly after the open and before `server_now` — and syncs whose `stops_at` falls
inside the vector's horizon.

This is Ever Now's "meter island": tabular numerals, reserved width, zero layout shift,
zero network.

---

## 10. Performance posture

| Quantity | Design | Budget (to be measured, never assumed — constitution V) |
|---|---|---|
| State per active flow | one row + one open segment, ~300 B | 1 M active flows ≈ 300 MB hot |
| Cost of an active flow between transitions | zero writes, zero timers | — |
| Accrual read | `O(segments)` integer ops | < 50 µs for 1 000 segments |
| Periodic checkpoints | batched per worker tick, per hash-chain shard | 1 M flows / 1 h = 278 entries/s sustained |
| Exhaustion / cap / lease jobs | one `ever_pay_job` row each, `run_at` index, `FOR UPDATE SKIP LOCKED` | 10 k due jobs/s per worker |
| Heartbeats | one column update, rate-limited | 100 k flows × 1/20 s = 5 k writes/s |

The ledger's hash chain is sharded **by payer id** (§6.3; doc 05 §6) because a single tail lock was
measured as the throughput ceiling on Ever Now's ledger, and the accounts every payer touches are
per-shard sub-accounts summed on read for the same reason. The checkpoint interval is the knob that
trades ledger write rate against how stale a *booked* balance may be; the *displayed* balance is
never stale.

---

## 11. Edge cases, decided

| Case | Decision |
|---|---|
| Heartbeat arrives after lease expiry | New accruing segment from the heartbeat's arrival; the gap is unpaid and visible |
| Funding fails while runway remains | Nothing pauses; `funding.failed` and `payer.runway_low` fire; the policy retries |
| Funding lands after exhaustion | `funded` gate flips; nothing resumes at the funding's instant. A `heartbeat` flow with `requested == Running` resumes from its next heartbeat's arrival, a `clock` flow on an explicit `resume`; event `flow.resumed{reason: funded}` carries that instant (§2.6) |
| Payer has two flows and runs out | Both pause at the same `t_exhaust` (floored to the ns); each books its rate × elapsed floored to cents; `0 ≤ payer.available < 2¢`, the residues staying in `payer:final` (§6.2) |
| Flow closes before `nothing_until` | The cliff was not reached: `pending` returns to the payer in one entry at close (§7) |
| Interval reported for a time before `settled_through` | Accepted inside the reporting window as a signed late entry with the interval's `effective_at`; `settled_through` never moves back (§5.3) |
| Direct pipe: the next card block is declined | The flow pauses at the **block end** with reason `underfunded`; segments end there even if the decline is learned later (§6.8) |
| Pause and rate change at the same instant | One stored boundary: the open segment is rewritten in place in request order; no zero-length segment is written (§4) |
| Rate lowered below the mandate | Allowed; mandates bound maxima only |
| Rate raised above the mandate | Refused; `flow.rate_change_refused` |
| `set_rate` with `effective_at` in the past | Refused — history is append-only; use a correcting `adjustment` (doc 05 §5) |
| Clock skew between API nodes | Irrelevant: every effective instant comes from the database transaction's clock |
| Leap second | UTC smear at the OS level; a one-second error on one segment once a decade is accepted and documented |
| Currency with 0 or 3 decimals (JPY, KWD) | `exponent(currency)` is generic; nanominor is 10⁻⁹ of the minor unit whatever it is |
| Flow closed, then intervals reported | Refused; a closed flow is final |
| Pause requested at the exact `t_exhaust` | Both record the same instant; reason recorded as `by_payer` (the explicit request wins in ties) |
| `cap` lower than already accrued (set after the fact) | Refused; a cap may only be set at or above current accrual |
| Payee deleted/offboarded while flows run | Flows pause with reason `payee_unavailable`; funded accrual stays in the payee's balance for payout |

---

## 12. What this engine deliberately does not do

- It does not tick, poll, or keep a timer per flow.
- It does not store accrued totals; it stores facts and derives totals.
- It does not touch floats, ever, including in display helpers (the SDK formats from integers).
- It does not move money at a rail — checkpoints are ledger entries; rails are doc 06's job.
- It does not know a calendar — months, pay periods, overtime days belong to rate models and
  statements.
- It does not advance money — the guarantee of §6 is the whole product.

---

## 13. Differences from Ever Now's metering design

| Ever Now | Ever Pay | Why |
|---|---|---|
| A meter belongs to a slot with a buyer who prepaid the slot | A flow belongs to a payer with a *balance* shared across flows | Employers run many flows; runway is per payer |
| Settlement interval chosen by a `SettlementStrategy` plugin | Checkpoints are internal and lazy; *funding* and *payout* cadences are the policies | In Ever Pay the rail crossing is decoupled from the checkpoint entirely |
| `settle-stream` strategy for native streaming rails | A streaming rail collapses checkpoint + payout clocks (doc 06 §6) | Same idea, placed on the rail where it belongs |
| Buyer-side meter de-emphasised (taxi-meter effect) | Payer dashboards default to *runway* and daily totals; payees see the ticker | The same taxi-meter effect, the same answer |
| Nanominor `i128`, segments, residue, cumulative pricing, no ticks | Identical | It was right |
