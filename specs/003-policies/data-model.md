# Data Model: 003 — Pipes and policies

*Design for [plan.md](plan.md). Source: `docs/14-data-model.md` §1–§3, §5, §6, §8; `docs/08` §2
(objects); `docs/05` §4–§7 (postings, finality, reconciliation); `docs/07` (policy shapes). Doc 14's
DDL is a sketch; the migrations are the truth. Integer widths as in spec 001/002
(money `bigint` minor units; no rate column here is wider than `bigint`).*

## 1. `ever_pay_pipe` (doc 14 §2; settings in [contracts/pipe-settings.md](contracts/pipe-settings.md))

| Column | Type | Rule |
|---|---|---|
| `id` (`pipe_`), `account_id`, `name` | | `unique (account_id, name)` |
| `holding_level` | `text` | `party` default; never wider than the deployment's `EVER_PAY_HOLDING` or the account's |
| `funding_shape` | `text` | a shape registered by a rail plugin (`stripe_direct`, `polar_usage`, `fake_direct`, `fake_balance`, the balance shapes of doc 08 §2, plugin shapes) |
| `funding_rail`, `payout_rail` | `text` | rail ids |
| `funding_modes` | `text[]` | ⊆ the shape's allowed modes; direct shapes `{reserve, charge}` |
| `rail_cost_payer` | `text` | `payee` default · `payer` · `platform` |
| `payout_control` | `text` | `rail_schedule` default · `ever_triggered` (balance shapes only; flag) |
| `fx_point` | `text` | `transfer` default · `payout` (Level 1 only) |
| `release_policy` | `text` | `tiered_at_risk` default · `finality_wait` (balance pipes) |
| `cooling_hours`, `free_payout_schedule` | `jsonb`, `text` | `ever_triggered` only (`{t0:72, t1:48, t2:24}`; `P1W`) |
| `compliance_notes` | `jsonb` | `[{setting, value, note_id, text, flags_required}]`, rendered at write time |
| `compliance_notes_version` | `int` | catalogue version the notes were rendered from (doc 14 has no column for it) |
| `flags_required` | `text[]` | derived from the settings; the pipe is refused while any is off |
| `currency` | `text` | `USD` only; other currencies later |
| `created_at`, `updated_at` | | |

`ever_pay_account.default_pipe_id` and `ever_pay_payer.default_pipe_id` gain their FK here (the
tables are spec 002's); `ever_pay_flow.pipe_id` gains its FK here. **Resolution order** of a
flow's pipe: the request's `pipe` → the payer's default → the account's default (doc 08 §2).

### `ever_pay_pipe_party` — a payer–payee pair on a direct pipe
`id`, `account_id`, `pipe_id`, `payer_id`, `payee_id`, `provider_customer_ref` (the payer as a customer
on the payee's account), `cloned_payment_method_refs jsonb` (`{pm_id: provider ref}`; a clone is consumed
by one charge, so the job re-clones per block or window), `status`; `unique (pipe_id, payer_id,
payee_id)`. Created by `share_source` when the pair's first flow opens.

## 2. Money movements

| Table | Pipe class | Key columns | States |
|---|---|---|---|
| `ever_pay_payment_method` | direct | `payer_id`, `rail`, `kind` (`card`/`us_bank_account`), `rail_ref`, `brand`, `last4`, `expires_at`, `funding`, `regulated_status`, `issuer_country`, `mandate_accepted_at`, `mandate_text` | `active → removed` |
| `ever_pay_charge` | direct | `flow_id`, `payer_id`, `payee_id`, `pipe_id`, `pipe_party_id`, `kind` (`authorize/capture/charge/refund`), `amount_minor`, `application_fee_minor`, `rail_cost_minor`, `rail_cost_paid_by`, `block_from_ns`, `block_through_ns`, `reservation_id`, `payment_method_id`, `provider_ref`, `failure_code`, `next_action_url`, `idempotency_key` unique | `pending → succeeded \| failed \| canceled` |
| `ever_pay_reservation` | both | `payer_id`, `payee_id`, `pipe_id`, `rail`, `rail_ref`, `amount_minor`, `authorized_at`, `expires_at`, `captured_minor`, `adopted_from`, `idempotency_key` | `authorized → captured (once, ≤ amount; remainder released) \| released \| declined \| expired` |
| `ever_pay_funding` | balance | `payer_id`, `rail`, `kind` (`charge/deposit/draw/capture`), `amount_minor`, `finality`, `final_at`, `release_at`, `reservation_id`, `source_id`, `rail_fee_minor`, `idempotency_key` | `pending → succeeded → finalized \| failed \| disputed` |
| `ever_pay_funding_source` | balance | `payer_id`, `rail`, `kind`, `scheme`, `beneficiary_name`, `rail_ref`, `mit_terms_accepted_at` | `active → removed` |
| `ever_pay_settlement` / `_credit` | balance | one per `(payer, pipe, window_start)`: `gross_minor`, `funding_id`, `deferred_until`, `fee_minor`, `withheld_minor`; credits per payee `net_minor`, `rail_ref` | `open → drawn → credited \| deferred \| failed (retried 3 windows, then the payer's flows pause)` |
| `ever_pay_payout` | both | `payee_id`, `destination_id`, `rail`, `amount_minor`, `fee_minor`, `speed`, `mirrored` (true on direct pipes), `arrives_by` | `created → in_transit → paid \| failed \| reversed` (mirror: as the holder reports) |
| `ever_pay_refund` | both | `payer_id`, `charge_id` \| `funding_id`, `amount_minor`, `rail_ref` | `pending → succeeded \| failed` |
| `ever_pay_dispute` | both | `charge_id` \| `funding_id`, `payee_id`, `amount_minor`, `opened_at`, `evidence_due_at`, `outcome`, `recovery jsonb` (balance: the recovery chain; direct: the payee is merchant of record) | `opened → won \| lost` |

**Idempotency keys** (rail-namespaced by `IdempotencyKey::scoped`): block `blk:{flow}:{block}`, window
`win:{pipe_party}:{window}`, settlement `stl:{payer}:{pipe}:{window}`, payout `po:{payee}:{schedule
instant}`, refund `rf:{charge|funding}:{n}`.

**The charge's application fee** = the sum of the fee legs of the checkpoints it carries (Ever's leg +
the platform's leg + any surcharge leg owed to the platform), which equals `per_second × seconds`
within the residues spec 002 carries; the rail reports the truth, booked by the `charge_captured`
template.

## 3. Trust tiers, reserve, cases, audit

### `ever_pay_trust_tier` (configuration rows; `account_id` null = deployment default)
`side` (`payer`/`payee`), `tier`, `release_delay` (payer: `P7D`/`P2D`/`PT0S`), `instant_cap_minor`,
`cooling`, `rolling_reserve_bp`, `rolling_reserve_days`, `promote_after_settled_minor`, `demote_on`;
`primary key (account_id, side, tier)`. Seeded defaults: payer tiers 0/1/2 (7 d / 2 d / on capture;
$2,000 and $10,000 settled); payee tiers T0–T3 + demotion (72/48/24/24 h cooling; $0 / $1,000 /
$5,000 / $9,999 instant per day; release 7 d / 2 d / on capture / on capture; **no reserve at T0**;
30% for 60 days only on demotion, flag `PAYEE_RESERVES`; doc 07 §3.3).

**`release_at`** (balance pipes) = the **later** of the payer-tier and payee-tier instants; equal to
`final_at` under `finality_wait`; a release before `final_at` posts *Released at risk* and fires
`payee.released_at_risk`; `final_at` derives from `economics(method).reversal` only.

### `ever_pay_loss_reserve`
`as_of`, `currency`, `released_at_risk_minor`, `reserve_minor`, `reserve_bp` (default 100 = 1%),
`losses_minor`, `review_note`; `unique (as_of, currency)`. Monthly set-aside, quarterly
review row.

### `ever_pay_reconciliation_case`
`rail`, `position` (doc 05 §7's positions: platform funds; each payee's own balance and charges due vs
created on direct pipes; each payee and payer position on balance pipes), `as_of`, `ledger_minor`,
`rail_minor`, `currency`, `status` (`open → resolved`), `resolution jsonb`. A mismatch above one minor
unit opens a case; a case closes by a rail event, an adjustment entry or an operator finding, never by
editing.

### `ever_pay_audit` (append-only)
`actor jsonb`, `action`, `object_type`, `object_id`, `decision`, `detail jsonb` (the view the decision
was made on: balances, runway, rail economics, policy version), `at`. Every policy and cadence decision
writes one (FR-025); spec 004's mandate decisions use the same table.

## 4. Policy documents (stored on the party, validated against the plugin's JSON schema)

```jsonc
// payer.funding_policy: one per pipe (doc 07 §1: one per currency per pipe; one currency per pipe)
{ "pipe_…": { "mode": "reserve", "block": "PT1H", "max_per_day": "2000.00", "on_underfunded": "pause" } }
{ "pipe_…": { "mode": "charge", "every": "P1D", "at": "02:00", "tz": "America/New_York", "on_underfunded": "pause" } }
{ "pipe_…": { "mode": "prefund", "runway_min": "PT8H", "runway_target": "P2D",
              "replenish": { "method": "charge", "source": "fs_…", "max_per_day": "5000.00" }, "on_underfunded": "pause" } }
// payee.payout_policy (ever_triggered pipes only; on rail_schedule pipes it is ignored and the holder's schedule rules)
{ "schedule": { "every": "P1W", "at": "18:00", "tz": "America/New_York", "weekday": "friday" },
  "min_amount": "20.00", "destination": "pd_…", "instant": { "allowed": true, "fee_payer": "payee" }, "hold_back": "0.00" }
```

## 5. Decisions (the contract between policies and the money jobs)

| Decision | From | Performed by |
|---|---|---|
| `Wait { until }` | any funding policy | — |
| `Reserve { amount, block }` · `Capture { reservation, amount }` | `funding-reserve` | `worker::jobs::direct_block` → `MerchantPayeeRail::{capture_on, reserve_on}` |
| `Charge { amount, window }` | `funding-charge`, `funding-arrears` | `worker::jobs::direct_window` → `charge_on` / balance `FundingRail::charge` |
| `RequestFunding { amount, instructions }` · `Alert { kind }` | `funding-prefund`, `funding-manual` | outbox `payer.runway_low` / replenishment pull |
| `Payout { amount, speed }` | `payout-schedule` (`ever_triggered`) | `worker::jobs::payout_execute` → `PayoutRail::payout` |
| `Allow` · `Refuse { reason }` · `Confirm { approval }` | `risk-basic` | the action layer (spec 004) |

A decision is a proposal; the job calls the rail outside the deciding transaction; the rail's report is
booked through spec 002's templates. Every decision writes an audit row.
