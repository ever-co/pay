# Data Model: 002 — Flow engine

*Design for [plan.md](plan.md). Source: `docs/14-data-model.md` §1, §3, §4, §6, §7 (tables),
`docs/04` §2, §4, §6, §7 (types, transitions, instants), `docs/05` §3–§4 (accounts and posting
rows), `docs/18` §3 (primitives). Doc 14's DDL is a sketch; the migrations in `crates/db/migrations/`
are the truth.*

**Integer widths** (spec 001 data-model): rate numerators, fee-rate numerators and nanominor residues
are `bigint` — doc 04 §2.4 bounds a reduced numerator at `num ≤ 10¹⁸ < 2⁶³ − 1` and a residue at
`< 10⁹`; denominators are `bigint` (`den ≤ 10¹⁵`). The cap is **`cap_minor bigint`** (whole minor
units, as the API's `cap` is). `i128` exists only in memory, inside `num × Δ`.

## 1. Parties referenced by flows (created here, extended by spec 004)

Spec 004 owns the API objects; the engine needs the rows to exist first, so this feature's
migration creates them with doc 14's columns and spec 004 adds keys, mandates and sessions.

| Table | Columns used by the engine | Rule |
|---|---|---|
| `ever_pay_account` | `id`, `name`, `mode` (`test`/`live`), `live_twin`, `holding_level` (`party` default; may only narrow the deployment's), `flags jsonb` (never wider than the deployment's), `default_pipe_id` (FK added by spec 003), `fee_ppm int` | `fee_ppm` ≤ 5 000 (0.5%); 0 for Ever product accounts; never shown as a percentage |
| `ever_pay_payer` | `id`, `account_id`, `name`, `email`, `external_id`, `tier`, `country`, `funding_policy jsonb`, `default_pipe_id`, `standing`, `metadata` | `unique (account_id, external_id)`; `funding_policy` holds one policy per pipe (doc 07 §1: one per currency per pipe, one currency per pipe) |
| `ever_pay_payee` | `id`, `account_id`, `name`, `standing`, `connect_status`, `tier`, `payout_policy jsonb`, `metadata` (the connect columns of doc 14 §3 are spec 004/005's) | an offboarded payee pauses its flows with `payee_unavailable` |

## 2. `ever_pay_flow`

| Column | Type | Rule |
|---|---|---|
| `id`, `account_id`, `payer_id`, `payee_id`, `pipe_id` | `uuid` | `pipe_id` FK added by spec 003; settings copied from the pipe at open (spec 003 US1 AS-4) |
| `mandate_id`, `agent_id` | `uuid` null | `mandate_id` FK added by spec 004; `agent_id` later |
| `currency` | `text` | one currency per flow |
| `requested` | `text` | `running · paused · closed` — the integrator's intent |
| `status` | `text` | `scheduled · active · paused · frozen · closed` — the effective state |
| `paused_reason` | `text` null | `requested · charge_failed · underfunded · lease_expired · max_session · scheduled · payee_unavailable · cap_reached · mandate` (the wire list of `mvp-surface.md`; a declined direct-pipe charge pauses with `charge_failed`) |
| `underfunded`, `attended` | `boolean` | gates stored because they are facts, not derivations (doc 04 §2.6) |
| `frozen_at`, `frozen_case_id` | | sanctions hit (spec 005); cleared by two-person review |
| `time_source` | `jsonb` | `{kind: clock}` default · `{kind: heartbeat, lease}` · `{kind: reported, reporting_window}` |
| `lease_until_ns`, `session_started_ns`, `max_session_ns` | `bigint` | heartbeat lease; session start; `max_session` default 24 h |
| `starts_at_ns`, `ends_at_ns` | `bigint` | `ends_at − starts_at ≤ 10 y`; no `ends_at` ⇒ `open + 10 y` implied (doc 04 §2.4) |
| `cap_minor` | `bigint` null | gross of fees; may only be set at or above current accrual |
| `owed_limit_minor` | `bigint` null | `on_underfunded: owe` (balance pipes) |
| `rate_num`, `rate_den` | `bigint` | the open segment's rate, denormalised |
| `settled_through_ns`, `settled_minor`, `residue` | `bigint` | `settled_minor × 10⁹ + residue == accrued(settled_through)`, `0 ≤ residue < 10⁹` (CHECK on the bound; equality by trigger-equivalent test) |
| `ever_fee_rate_num/_den`, `ever_fee_residue` | `bigint` | Ever's fee **as a rate** (`Rate::scale_ppm(account.fee_ppm)` at open and every `set_rate`); never a percentage column |
| `app_fee_rate_num/_den`, `app_fee_to_account_id`, `app_fee_residue` | `bigint`, `uuid` | the platform's application fee as a rate |
| `surcharge_rate_num/_den`, `surcharge_to_account_id`, `surcharge_residue` | `bigint`, `uuid` | the payer-side surcharge leg (spec 008 FR-083; `mvp-surface.md` `fees.surcharge`; not in doc 14) — outflow = rate + surcharge for runway and block size |
| `rail_cost_payer` | `text` | copied from the pipe at open |
| `charged_minor`, `charged_through_ns` | `bigint` | direct pipes: what has been charged so far |
| `rate_model`, `rate_model_params` | `text`, `jsonb` | `flat` default; `scheduled` |
| `relay`, `schedule_id` | `boolean`, `uuid` | composition (in the engine; API later) |
| `reference`, `metadata`, `test_clock_id`, `opened_at`, `closed_at`, `version` | | `version` for optimistic concurrency at the API |

**Indexes** (doc 14 §4): active by payer; active/paused by payee and by pipe; `lease_until_ns` where
active.

### Flow states and transitions (doc 04 §4; doc 02 §4)

```text
open ──(starts_at)──▶ scheduled ──starts_at──▶ active ◀──resume / heartbeat (all gates pass)──┐
open ──(no starts_at)────────────────────────▶ active ──pause · lease expiry · exhaustion ──▶ paused
                                               active ──block or window charge fails (direct)─▶ paused
                                               active | paused ──sanctions hit──▶ frozen ──two-person clear──▶ previous state
                                               active | paused ──close · ends_at · cap──▶ closed (final checkpoint; immutable)
```
- A pause, exhaustion, lease expiry, session end, rate change, close and cap post a checkpoint; a
  resume, heartbeat and funding arrival do not (doc 04 §4).
- Two transitions at one instant rewrite the open segment in place, in request order; no zero-length
  segment is stored.
- Funding after `underfunded` flips `funded` only; the flow resumes at the next explicit `resume`
  (`clock`) or heartbeat (`heartbeat`), from that signal's instant.

### The seven gates (doc 04 §2.6; FR-012)

| Gate | Supplied by | False when |
|---|---|---|
| `funded` | the pipe: runway > 0 (balance) · the current block authorized or the window charged (direct) | exhaustion; a declined block authorization; a failed window charge |
| `lease` | `time-heartbeat` | `now > lease_until` |
| `session` | engine | `now ≥ session_start + max_session` |
| `schedule` | engine | outside `starts_at ≤ now < ends_at` |
| `cap` | engine | `accrued ≥ cap` |
| `mandate` | spec 004's mandate check | the mandate is revoked or its limit is reached |
| `attended` | engine | cleared by every engine-initiated pause; set by `open`, `resume`, `heartbeat` |

`effective = running ⇔ requested = running ∧ all seven gates`.

## 3. `ever_pay_segment`

`flow_id`, `seq` (gapless per flow) · `from_ns`, `through_ns` (null = open) · `rate_num`, `rate_den`
(`bigint`) · `state` (`accruing|paused`) · `reason`; `primary key (flow_id, seq)`;
`check (through_ns is null or from_ns < through_ns)`; one open segment per flow (unique partial
index). Adjacency (`through[i] = from[i+1]`) is asserted by a test, not a constraint.

## 4. `ever_pay_checkpoint`

`id` (`chk_`) · `flow_id`, `seq` · `from_ns`, `through_ns` · `gross_minor`, `ever_fee_minor`,
`app_fee_minor`, `surcharge_minor`, `net_minor` · `from_final_minor`, `from_provisional_minor`
(balance pipes) · `charge_id` (direct pipes, set when a charge carries it — spec 003/005) ·
`ledger_entry_id` · `reason` · `cost_minor`, `cost_currency` · `attestation`, `receipt_id` (later) ·
`created_at`; `unique (flow_id, seq)`.
Rule: `gross = net + ever_fee + app_fee` (the surcharge is the payer's extra leg, outside the gross);
a checkpoint whose `gross` is zero writes no ledger entry and only advances `settled_through`.

## 5. `ever_pay_interval_report` (time source `reported`)

`id` · `flow_id` · `from_ns`, `to_ns` · `span int8range generated always as (int8range(from_ns, to_ns,
'[)')) stored` · `reported_at` · `checkpoint_id` · `late boolean`;
`exclude using gist (flow_id with =, span with &&)` (`btree_gist`). Refused: overlap, future, outside
the flow's lifetime, outside `reporting_window` (default `P7D`), on a closed flow. An interval before
`settled_through` is accepted as a **signed late entry** (`late = true`, its own `effective_at`).

## 6. Composition tables (in the engine; API later)

| Table | Key columns | Rule |
|---|---|---|
| `ever_pay_schedule` / `_step` | `starts_at_ns`, `nothing_until_ns`, `ends_at_ns`; steps `(seq, at_ns, rate_num, rate_den)` | cliff books into `pending`; a close before the cliff returns `pending` to the payer in one entry |
| `ever_pay_pool` / `_member` | `owner_payee_id`, `remaining_member_payee_id`, fee rate; members `(payee_id, shares > 0, from_ns, through_ns)` | `post_j = floor(post × u_j / U)`, remainder to the remaining member, caps in order |
| `ever_pay_payment` | `payer_id`, `payee_id` xor `pool_id`, `amount_minor`, `effective_at_ns`, `idempotency_key` | a one-off entry at an effective instant |

## 7. Ledger chart and posting templates (`crates/ledger`)

**Chart** (doc 05 §3), keys built only by `chart.rs` constructors: direct pipes `due:{payer}:{payee}`,
`earned:{payee}`, `mirror:{rail}:{payee}`; both `fees:ever@{shard}`, `fees:ever:receivable@{shard}`,
`fees:app:{account}@{shard}`, `rail:{rail}:funds@{shard}`, `rail_costs:{rail}`; balance pipes
`payer:{payer}:final|provisional|owes`, `payee:{payee}:unsettled|available:final|available:at_risk|
pending|owed|in_transit`, `rail:{rail}:cash_balance:{payer}`, `rail:{rail}:connected:{payee}`,
`relay:{account}:balance`, `refunds:pending:{payer}`, `disputes:receivable:{payer}`, `reserve:losses`,
`losses:reserve_expense`, `losses:disputes`, `adjustments:{reason}`.

**Templates** — one typed constructor per doc 05 §4 row. This feature builds the engine-posted rows
and the guard; spec 003 builds the rail-event rows.

| Template | Doc 05 row | Class | Posted by |
|---|---|---|---|
| `checkpoint_direct` | §4.1 *Checkpoint* | direct | engine (002) |
| `checkpoint_balance` (final first, then provisional, tagged by funding) | §4.2 *Checkpoint* | balance | engine (002) |
| `checkpoint_pool`, `checkpoint_relay_in`, `checkpoint_relay_out` | §4.2 | balance | engine (002) |
| `checkpoint_arrears` (uncovered → `owes`/`owed` memo) | §4.2 *Checkpoint in arrears* | balance | engine (002) |
| `owed_settled`, `owed_settled_provisional` | §4.2 | balance | engine (002) |
| `cliff` (payee leg into `pending` tagged `cliff`), `cliff_returned` | §4.2 *Cliff*; doc 04 §7 | balance | engine (002) |
| `one_off_payment`, `reversal` (signed, original `effective_at`), `adjustment` (paired, two-person) | doc 05 §5 | both | engine / operator |
| `charge_captured`, `partial_capture`, `bank_debit_returned`, `payout_mirrored`, `dispute_direct`, `integrator_fee_transfer` | §4.1 | direct | rail handlers (003/005) |
| `funding_*`, `settled`, `finality_reached`, `released_at_risk`, `at_risk_final`, `payout_*`, `refund_*`, `dispute_*`, `fee_reversal_on_clawback`, `loss_reserve_set_aside`, `window_below_min_draw` | §4.2 | balance | rail handlers / jobs (003) |

**Never-advance guard** (standing test 3): only the rows doc 15 §2 test 3 names may credit
`payee:*:available:*` — `checkpoint_balance` (only at Level 1, where the checkpoint credits
`available`/`pending` directly against `rail:R:funds`; at Level 0 it credits `unsettled`), `settled`,
`finality_reached`, `released_at_risk`, `payout_failed`, `owed_settled`, `dispute_won`,
`payout_reversed` — plus `at_risk_final`, which doc 05 §4.2 defines and doc 15's list omits (it moves
money from `available:at_risk` to `available:final`, so `available` is unchanged). Any other construction is refused (known-dirty control), and a
second control checks that each named row still posts.

## 8. Jobs this feature owns (`ever_pay_job`, keyed `(kind, subject)`, `test_clock_id` honoured)

| Kind | Subject | `run_at` | Effect |
|---|---|---|---|
| `engine.exhaustion` | payer | `t_exhaust` | re-derive from the ledger; pause every accruing flow of the payer at `t_exhaust` (`underfunded`) |
| `engine.cap` | flow | `t_cap` | close with a final checkpoint of exactly the cap |
| `engine.ends_at` | flow | `ends_at` | close |
| `engine.session` | flow | `session_start + max_session` | pause (`max_session`), clear `attended` |
| `engine.periodic_checkpoint` | flow | `settled_through + 1 h` | checkpoint |
| `engine.rate_step` | flow | `effective_at` | open a segment at the scheduled rate |
| `engine.cliff` | flow | `nothing_until` | release `pending` in one step |
| `engine.mandate_revoked` | mandate | now | shared kill switch over the mandate's flows |
| `time.lease_sweep` | shard | every lease/2 | end segments at `lease_until` (`lease_expired`) |

Every job re-derives its instant from current state and acts only if it is due (idempotent).

## 9. The sync (wire shape pinned in `specs/004-…/contracts/mvp-surface.md`)

`{flow, settled, residue_nano, rate{num, den}, currency, state, settled_through, stops_at, server_now}`
— `stops_at` = min(block end (direct), `exhausts_at` (balance), `t_cap`, `ends_at`, `lease_until`,
session end); emitted to the outbox on every transition (spec 004's realtime hub adds the at-most-once-a-
minute re-sync). See [contracts/engine-math.md](contracts/engine-math.md).
