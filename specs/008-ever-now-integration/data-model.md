# Data Model: 008 — Ever Now integration on `stripe_direct`

*Source: `docs/14-data-model.md` §2, §4, §5 (Ever Pay tables),
`docs/04-flow-engine.md` §3.4 (the surcharge leg), `docs/13` §2, and Ever Now's contract
(`ever-co/now` `crates/contracts/payments/src/lib.rs`, `crates/core/src/ports.rs`). Integer widths
follow the build rule of spec 001's data model: rate numerators and residues `bigint`; caps
`cap_minor bigint`.*

## 1. Ever Pay objects this feature uses (owned by specs 002–005)

| Object | Fields this feature relies on | Spec |
|---|---|---|
| Payee `pye_` | `connect.{provider: stripe, account_id, status}`, `standing` | 004 / 005 |
| Payer `pyr_` | `payment_methods[]`, `default_pipe`, `charges.next` | 004 / 005 |
| Pipe `pipe_` | `stripe_direct`, `funding_modes: [reserve, charge]`, `rail_cost_payer: payee` | 003 |
| Flow `flow_` | `payer`, `payee`, `pipe`, `rate`, `cap`, `starts_at`, `ends_at`, `time_source: {kind: clock}`, `fees.{ever, application, surcharge, rail[]}`, `next_charge`, `reference` (= Ever Now slot id), `metadata.ever_now_sale` | 002 / 004 |
| Reservation `rsv_` | `amount`, `expires_at`, `captured`, `status`, `adopted_from` | 003 / 005 |
| Charge `chg_` | `kind`, `amount`, `application_fee`, `rail_cost`, `rail_cost_paid_by`, `block{from, through}`, `status`, `failure` | 005 |
| Checkpoint `chk_` | `gross`, `fees{ever, application, surcharge}`, `net`, `charge` | 002 |

## 2. Fields this feature adds to Ever Pay

### 2.1 The payer-surcharge leg on `ever_pay_flow` (migration `crates/db/migrations/<ts>_flow_surcharge.sql`)

Doc 14 §4 has the Ever fee and application fee as rates but no surcharge columns; doc 04 §3.4 defines
the leg. Added beside them, same shape:

| Column | Type | Rule |
|---|---|---|
| `surcharge_rate_num` | `bigint not null default 0` | nanominor numerator of the payer-side rate (bounded by doc 04 §2.4) |
| `surcharge_rate_den` | `bigint not null default 1` | nanoseconds |
| `surcharge_to_account_id` | `uuid` | the platform account the leg is booked to (`fees:app:{account}`) |
| `surcharge_residue` | `bigint not null default 0` | `0 ≤ r < 10⁹`, carried between checkpoints |

`ever_pay_checkpoint` gains `surcharge_minor bigint not null default 0`. The payer's outflow is
`rate + surcharge`; the block amount, `next_charge.amount` and (balance pipes) runway use the sum
(doc 07 §1.4). The payee's gross never includes the surcharge.

### 2.2 Adoption on `ever_pay_reservation` (doc 14 §5, columns exist)

`adopted_from text` = the rail reference of the adopted authorization (opaque); `rail_ref` = the same;
`expires_at` = the rail's reported expiry (never recomputed); `payee_id`, `pipe_id` set at adoption;
new `consumed_by_flow_id uuid` — the flow whose first block it became (null until consumed).

**Reservation state transitions** (adopted):

```text
adopted ──first flow for the pair opens──▶ active (consumed_by_flow_id set)
active ──block end / flow close: capture(accrued)──▶ captured (remainder released by the rail)
adopted|active ──expires_at − grace reached──▶ re-authorized on the saved card (new rsv_), old one captured for what accrued or released
adopted ──slot cancelled / POST /v1/reservations/{id}/release──▶ released
adopted|active ──rail reports expiry/decline──▶ expired | declined (flow pauses at the block end, `charge_failed`)
```

### 2.3 Ledger accounts (doc 05 §3; doc 14 §6)

`fees:app:{ever_now_account}` receives both Ever Now legs (application and surcharge);
`fees:ever:{shard}` receives nothing on an Ever product flow except, never, a plug (on a flow
whose Ever fee rate is zero the plug is booked to the application leg); `due:{payer}:{payee}` and
`earned:{payee}` as for every direct-pipe flow; `mirror:stripe:{payee}` for the seller's own balance.

## 3. Ever Now side — schema `p_payments_ever_pay` (in `ever-co/now`, plugin migrations)

### `p_payments_ever_pay.party`
| Column | Type | Rule |
|---|---|---|
| `account_id` | `uuid` PK | Ever Now's `AccountId` |
| `ever_pay_payer_id` | `text` | `pyr_…`, created on the account's first purchase |
| `ever_pay_payee_id` | `text` | `pye_…`, created when the account first lists a slot |
| `created_at` | `timestamptz` | |

### `p_payments_ever_pay.slot_flow`
| Column | Type | Rule |
|---|---|---|
| `slot_id` | `uuid` PK | Ever Now's slot |
| `flow_id` | `text unique` | `flow_…` |
| `reservation_id` | `text` | `rsv_…` (adopted or the cadence's own) |
| `hold_ref` | `text` | the `RailRef.id` Ever Now's `RailHold` carries (= `rsv_…`) |
| `state` | `text` | `opened · running · ended · cancelled` |
| `last_event_seq` | `bigint` | the Ever Now outbox `seq` last applied (idempotent replay) |
| `idempotency_prefix` | `text` | `now:{slot_id}` — every Ever Pay call's `Idempotency-Key` starts with it |

No amount is stored on the Ever Now side; every amount is read from Ever Pay.

**Slot → flow state transitions**:

```text
time.slot_won (sale)      → POST /v1/flows {starts_at, ends_at, cap, fees}  (status scheduled; the block = the slot,
                            authorized at once when the slot starts within the horizon, else at slot start)
time.slot_started         → GET /v1/flows/{id}: the schedule gate opened it at starts_at; if it is not active,
                            POST /v1/flows/{id}/resume   (sets the attended gate)
time.slot_ended           → POST /v1/flows/{id}/close    (final checkpoint; capture = accrued; remainder released)
time.slot_cancelled       → POST /v1/reservations/{id}/release, then close at zero
(pause / resume of a running slot: mapped when Ever Now emits such events; it has none yet)
```

## 4. Ever Now contract change (in `ever-co/now`)

`AuthorizeRequest` and `CaptureRequest` (`crates/contracts/payments/src/lib.rs`) gain
`#[serde(default)] pub payee: Option<PayeeRef>` — additive, like `existing_hold` and `existing`
before it; existing rails ignore it; `payments-ever-pay` answers `RailError::Permanent` when it is
`None`, because a direct charge is made on the payee's account.
