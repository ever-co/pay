# Data Model: 001 — Foundations

*Source: `docs/14-data-model.md` §6–§7 (tables), `docs/04` §2 (types), `docs/05` §1–§5 (ledger
rules). Doc 14's DDL is a sketch; the migrations in `crates/db/migrations/` are the truth.*

**Integer widths.** Doc 14 writes rate numerators and nanominor
residues as `numeric(39,0)` because sqlx has no `i128` mapping. The migrations store them as `bigint`:
doc 04 §2.4 bounds a reduced numerator at `num ≤ 10¹⁸ < 2⁶³ − 1 ≈ 9.22·10¹⁸` and a residue at
`0 ≤ residue < 10⁹`, so `i64` holds both exactly. `i128` exists only in memory, inside the accrual
product `num × Δ` (doc 04 §2.3). The tables in this feature carry no rate column; specs 002–004 apply
the rule (`rate_num`, `residue`, `ever_fee_rate_num`, `max_rate_num` are `bigint`).

## 1. Core types (`crates/core`, T0)

| Type | Fields | Rules | Where |
|---|---|---|---|
| `Currency` | ISO 4217 code, `exponent()`, `launch_allowed()` | USD launch-allowed; EUR, GBP known codes; exponent generic — JPY 0, KWD 3 in tests | `currency.rs` |
| `Money` | `minor: i64`, `currency` | `from_minor` only (no float constructor); `checked_add`/`checked_sub` error across currencies and on overflow; decimal-string I/O | `money.rs` |
| `RateSpec` | `amount: String`, `currency`, `per: String` | the API input shape `{amount, currency, per}` | `rate.rs` |
| `Rate` | `num: i128`, `den: u64`, `currency` | reduced by gcd; input precision `exponent + 7` places; `per` ∈ `second·minute·hour·day·week·PTnHnMnS`, `1 s ≤ per ≤ 1 week`, no `month`/`year`; rate `≤ 10⁶` nanominor/ns ($10,000/s); `num ≤ 10¹⁸`, `den ≤ 10¹⁵` | `rate.rs` (constants `MAX_RATE_NANOMINOR_PER_NS`, `MAX_NUM`, `MAX_DEN`) |
| `Accrued` | `i128` nanominor (`1 minor = 10⁹`) | `num.checked_mul(Δ) / den`, never divide-first; overflow is an error; `to_money_floor()` returns `(Money, residue)` with `0 ≤ residue < 10⁹` | `i128` in `crates/engine/src/math.rs` |
| `Segment` | `seq: u32`, `from_ns: i64`, `through_ns: Option<i64>`, `rate`, `state: Accruing \| Paused{reason}` | adjacency `through[i] == from[i+1]`; zero-length legal in arithmetic, never stored | `Seg` in `crates/engine/src/math.rs` |
| `Instant` / `Duration` | `i64` ns since epoch / `i64` ns | RFC 3339 with nanoseconds; ISO-8601 durations | `instant.rs` |
| `Id` / `IdKind` | ULID as `uuid`; kind → prefix (`flow_`, `pyr_`, `pye_`, `pipe_`, `chk_`, `chg_`, `cs_`, …) | parse refuses a wrong prefix | `id.rs` |
| `EventEnvelope` / `EventType` | id, type, created, livemode, related object, data | `object.verb_in_past_tense` with the documented exceptions | `event.rs` |
| `EverPayError` | slug, status, detail, param, extra | maps to RFC 9457 in spec 004 | `error.rs` |
| `TimeIdProvider` | `now_ns()`, `next_id()` | `SystemProvider` (production), `FixedProvider` (tests) | `provider.rs` |
| `MoneyCommand` | closed enum, one variant per row of doc 05 §4's mapping table that a plugin may request (e.g. authorize / capture / release a reservation, charge, refund, payout request) | a plugin *proposes* one through `Effects`; only the engine and the rail event handlers *book*, and they book what the boundary computed or the rail reported (doc 05 §10, constitution III); adding a variant is a spec change | not built yet |

## 2. Ledger (`crates/ledger`, T2; tables in `crates/db/migrations/`)

### `ever_pay_ledger_account`
| Column | Type | Rule |
|---|---|---|
| `key` | `text` PK | e.g. `payer:{id}:final`, `payee:{id}:available:final`, `fees:ever:{shard}` (doc 05 §3) |
| `kind` | `text` | `asset·liability·revenue·expense·clearing·pnl·memo` |
| `currency` | `text` | one currency per account |
| `shard` | `text` | payer id, payee id, or `platform` |
| `posted_minor`, `pending_debit_minor`, `pending_credit_minor` | `bigint` | running totals, updated in the posting transaction; rebuilt by `verify-ledger` |
| `version` | `bigint` | optimistic concurrency |

### `ever_pay_ledger_entry` (append-only)
| Column | Type | Rule |
|---|---|---|
| `id` | `uuid` PK | ULID from the provider |
| `shard`, `seq` | `text`, `bigint` | `unique (shard, seq)`, gapless per shard |
| `kind`, `reference` | `text` | posting template name; external reference |
| `idempotency_key` | `text unique` | rail-namespaced where a rail is involved |
| `occurred_at_ns` | `bigint` | effective instant (may be in the past) |
| `recorded_at` | `timestamptz` | from the provider, never `now()` |
| `corrects_entry_id` | `uuid` FK self | a compensating entry names what it corrects; never an edit |
| `released_at_risk` | `boolean` | balance pipes (spec 003 FR-022) |
| `prev_hash`, `hash` | `bytea` | SHA-256 over `(prev_hash, shard, seq, kind, occurred_at_ns, postings…)` |
| `note`, `two_person_ok` | `text`, `boolean` | adjustments only |

### `ever_pay_ledger_posting` (append-only; partitioned monthly by `recorded_at`)
`entry_id` FK · `account_key` FK · `amount_minor bigint` signed (debit +, credit −) · `currency` ·
`funding_ref uuid` (which funding or charge a provisional/pending leg draws on) · `recorded_at`.

### `ever_pay_ledger_hold` (two-phase)
`id` · `shard` · `debit_key` · `credit_key` · `amount_minor` · `currency` · `state` · `expires_at` ·
`posted_minor` · `idempotency_key unique` · `created_at`.

**Triggers and constraints**
- `BEFORE UPDATE OR DELETE` on entry and posting → raise (US3 AS-1).
- Deferred constraint trigger per entry: `sum(amount_minor) = 0` and one currency (US3 AS-2).
- The hash and `seq` are written by the single committer holding
  `pg_advisory_xact_lock(hashtext('ledger:' || shard))`.

**Hold state transitions** (US3 AS-5):

```text
pending ──post(amount ≤ held)──▶ posted     (one-shot; the remainder is released)
pending ──void──────────────────▶ voided
pending ──expires_at passed─────▶ expired   (the expiry job; same effect as void)
posted | voided | expired: terminal — a second post/void is refused
```

## 3. Database layer (`crates/db`, T2)

### `ever_pay_outbox`
`id uuid` · `topic text` · `seq bigint` (gapless per topic, assigned in the fact's transaction) ·
`type text` · `payload jsonb` · `public_payload jsonb` (the `PublicProjection`, spec 004) ·
`created_at` · `dispatched_at`; `unique (topic, seq)`.
Transitions: *written* (in the fact's transaction) → *dispatched* (`dispatched_at` set by the
publisher after commit). A rolled-back transaction leaves no row (US4).

### `ever_pay_job`
`id` · `kind` · `subject` · `run_at timestamptz` · `test_clock_id uuid` (null = real time) ·
`payload jsonb` · `claimed_at` · `attempts int` · `last_error`; `unique (kind, subject)`;
partial indexes on `run_at` for real-time jobs and on `(test_clock_id, run_at)` for clock-bound ones.
Transitions: *due* → *claimed* (`FOR UPDATE SKIP LOCKED`, `claimed_at` set) → *done* (row deleted) or
*retry* (`attempts + 1`, `run_at` pushed back, `claimed_at` cleared). An upsert on `(kind, subject)`
re-derives `run_at`, so there is at most one job per subject.

### `ever_pay_migration` (migrations as data)
`set text` (core, ledger, or `p_<plugin>`) · `version bigint` · `name text` · `checksum bytea` ·
`applied_at`; `primary key (set, version)`. A disabled plugin's applied migrations stay; nothing is
dropped (spec edge case).

## 4. Plugin host (`crates/plugin-api`, T1; `crates/plugin-host`, T3)

| Entity | Fields | Rules |
|---|---|---|
| `Plugin` (trait) | `id()`, `version()`, `depends_on()`, `register(&mut Registrar)` | no sibling-plugin dependency (tier guard) |
| `Registrar` | routes, migrations (`MigrationSet`), job kinds, event types, services, capabilities | contributions are data; activation is topological |
| `Capability` | named permissions a plugin asks for | no ledger capability exists for plugins — a plugin cannot obtain a ledger connection (compile-time) |
| `Effects` | `{Money: Vec<MoneyCommand>, Event: Vec<EventEnvelope>, Job: Vec<JobSpec>}` | applied all-or-nothing by the host inside the caller's transaction |
| `ServiceRegistry` | typed lookup by trait | the composition root (`crates/server`) is the only place that wires plugins |

## 5. Test utilities (`crates/test-utils`, T0)

`FixedProvider` · `usd_rate()` · builders for payers, payees, flows (filled as
specs 002–004 add the types) · `corpus::Spec { flows: 100_000, payers: 10_000, rate_min: $5/h,
rate_max: $1,000/h, distribution: power_law }` — the scale corpus skeleton of doc 15 §3.
