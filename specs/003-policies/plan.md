# Implementation Plan: 003 — Pipes and policies

**Branch**: `003-policies` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/003-policies/spec.md`. The Stripe wiring of the balance
shapes comes later (spec 010).

## Summary

Make the **pipe** — the configured path a flow's money travels — a configuration row with a
generated compliance note per setting and the deployment flags it needs, and attach the policies
that decide **when and how much** money moves on it: `funding-reserve` (cards, block by block on the
payee's own account), `funding-charge` (one direct charge per window), and for the balance pipes
`funding-prefund`, `funding-arrears`, `funding-manual`, `payout-schedule`, plus the `risk-basic` gates.
Policies decide; only the engine and the rail event handlers book (doc 05 §10).
The rail contracts of doc 06 §1 (`MerchantPayeeRail`, `FundingRail` with `adopt_reservation`,
`PayoutRail`, `PartyAccountRail`, `RailEconomics` per method, `RailEvents`) and the second
implementation, `rail-fake`, scripting both pipe classes, land here so the feature runs end to end
without Stripe. The money jobs — the direct-pipe block and window charges, the balance pipes'
settlement window, payout mirroring and execution, trust-tier releases, dispute recovery, the loss
reserve and daily reconciliation — run against the fake rail. Every balance-pipe behaviour stays
behind `BALANCE_PIPES` (off by default).

## Technical Context

**Language/Version**: Rust 1.98, edition 2024.

**Primary Dependencies**: `ever-pay-core`, `-ledger` (the posting templates of spec 002),
`-engine` (pipe store, `funded` gate, `checkpoint_now`), `-db` (jobs, outbox, audit), `-plugin-api`
(registrar contributions), `async-trait`, `serde`/`serde_json`, `schemars` for the policies' JSON
schemas (MIT/Apache-2.0, added to `[workspace.dependencies]`), `toml` for the notes catalogue
(MIT/Apache-2.0), `sqlx` 0.9 runtime queries. The rail contract depends on `ever-pay-core`, `serde`,
`async-trait` and `time` only (doc 06 §1).

**Storage**: PostgreSQL 17 — `ever_pay_pipe`, `ever_pay_pipe_party`, `ever_pay_payment_method`,
`ever_pay_charge`, `ever_pay_reservation`, the balance-pipe tables (`funding`, `funding_source`,
`settlement(_credit)`, `payout`, `refund`, `dispute`), `ever_pay_trust_tier`, `ever_pay_loss_reserve`,
`ever_pay_reconciliation_case`, `ever_pay_audit` (doc 14 §2, §3, §5, §6, §8, §1). Balance-pipe tables
stay empty until a balance pipe is used (doc 14 header).

**Testing**: real-Postgres integration tests on the fake rail for every story; the rail conformance
suite (doc 06 §7) against `rail-fake`; standing tests 6 (rail neutrality) and 8 (reconciliation
control) owned here, 3 (never advance) shared with spec 002; `trybuild` compile-fail for "no gate
has a ledger capability"; known-dirty controls for the flag refusal and reconciliation.

**Target Platform**: Linux server (the `ever-pay-server` binary, roles `api` + `worker`).

**Project Type**: Rust contracts (T1), engine store additions (T2), plugins (T4), worker jobs (T5).

**Performance Goals**: none new; the block job must capture within 60 s of its boundary at p99 (doc
12 §7 SLO) — measured in spec 005 on Stripe TEST; the fake rail honours the 25 req/s TEST budget
in its script (doc 06 §3.1).

**Constraints**: one authorization per block, one capture, the remainder released, never two open
authorizations on one card; a block ≥ 1 h and ≤ the rail's authorization horizon;
rails never called inside a transaction; every fee a plugin shows is a rate (`per_second`,
`per_hour`) or an amount per event, never a percentage; a pipe whose `flags_required` is off is refused
`409 pipe_requires_flag`; nothing raises `available` but the named posting rows.

**Scale/Scope**: 3 contract crates filled, 9 plugins, ≈ 9 job kinds, ≈ 16 tables,
1 notes catalogue (≈ 40 entries).

## Constitution Check

*GATE: passed before research; re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | Every funding and payout policy, the risk gates and both rails are T4 plugins; shapes are registered by rail plugins; no plugin depends on another (the charge jobs reach policies and rails through the host) | PASS |
| II. Permissive licences only | Adds `schemars` and `toml` (both MIT/Apache-2.0) | PASS |
| III. The money path is privileged | Policies return decisions and can never post; rail calls happen in jobs after commit; the rail's report is booked through spec 002's templates; never-advance guarded; one authorization per block; refunds of unspent prefund limited to `final − exposure`; there is no advance flag | PASS |
| IV. Rail-neutral by construction | Contracts name no provider type, status or hold window; economics are declared per method and policies derive floors from them; `rail-fake` passes the same conformance suite; references opaque; idempotency keys namespaced by rail; standing test 6 | PASS |
| V. Real-time; the stream is never a dependency | `pipe.*`, `charge.*`, `reservation.*`, `payer.funded`, `payee.released_at_risk` written to the outbox in the fact's transaction | PASS |
| VI. Plain English | Notes, refusal reasons and policy forms in plain words; the vocabulary guard covers the catalogue file | PASS |
| VII. Developer experience | Stable refusal slugs with *why* and *what fixes it*; JSON schemas for every policy form; deterministic idempotency keys `blk:{flow}:{block}`, `win:{pipe_party}:{window}` | PASS |
| VIII. Measured performance | No claim made; the block-job SLO is measured in spec 005 | PASS |
| IX. Spec first; done means spec + docs + tests | Every story has a fake-rail integration test; standing tests 6 and 8 here, 3 with spec 002 | PASS |
| X. Self-hostable; compliant by default | The default pipe is the lightest shape (`stripe_direct`, or `fake_direct` without Stripe); every licence-shaped behaviour is a flag, off, printed at boot with its holder; a pipe prints its notes and checks its flags at boot | PASS |
| XI. Honesty in the artefact | Note texts carry dated wording; Stripe-specific numbers live in spec 005's dated pricing fixture, not here | PASS |

**Post-design re-check**: PASS. The pipe registry's split between `ever-pay-pipe-api` (types and the
notes catalogue) and the engine's store (rows) is a placement decision, not a principle
change. No complexity entry.

## Project Structure

### Documentation (this feature)

```text
specs/003-policies/
├── spec.md              # the feature specification
├── plan.md              # this file
├── research.md          # decisions R1–R12
├── data-model.md        # pipes, money movements, tiers, reserve, cases, audit; state machines
├── quickstart.md        # how to run and verify
└── contracts/
    ├── pipe-settings.md          # settings, values, defaults, notes keys, flags, refusal slugs
    └── rail-and-policy-traits.md # the rail and policy contracts
```

### Source Code (repository root)

```text
crates/
├── contracts/rail/src/        # T1 ever-pay-rail-api: economics merchant funding payout party streaming events refs capabilities; conformance/ (feature)
├── contracts/pipe/            # T1 ever-pay-pipe-api: settings shapes flags notes; notes/catalogue.v1.toml
├── contracts/policy/src/      # T1 ever-pay-policy-api: funding payout risk (+ rate_model from spec 002)
├── plugin-api/src/registrar.rs           # shape, policy, gate and rail contributions
├── db/migrations/<ts>_{pipes,money,trust_tier_seed}.sql
├── db/src/audit.rs
├── engine/src/pg/pipe.rs                 # the pipe store; flows copy settings at open
├── engine/src/{release.rs,jobs/release.rs}
├── plugins/
│   ├── rail-fake/src/                    # merchant (direct) + funding/payout/party (balance), scripted outcomes
│   ├── rail-stripe/src/shapes.rs         # shape registration only (wiring: specs 005 and 010)
│   ├── funding-reserve/  funding-charge/
│   ├── funding-prefund/  funding-arrears/  funding-manual/  payout-schedule/
│   └── risk-basic/
├── worker/src/jobs/                      # direct_block direct_window settlement payout_mirror payout_execute loss_reserve reconcile notes_rerender
├── worker/src/rail_events/               # direct.rs balance.rs dispute.rs
├── server/src/config.rs                  # EVER_PAY_HOLDING and the flags, printed at boot
└── integration-tests/tests/              # pipes_notes direct_reserve direct_charge_window balance_* payouts trust_tiers risk_gates
                                          # standing_06_rail_neutrality standing_08_reconciliation policy_edge_cases
```

**Structure Decision**: the root `Cargo.toml` names `ever-pay-pipe-api` as "Pipe settings, funding
shapes, compliance-notes catalogue, flags" — so the types, the catalogue and the flag enum live there
(T1, pure), rail plugins register shapes against it through the registrar, and the rows are stored by
the engine (T2), which already copies pipe settings into each flow at open; there is no separate
`plugins/pipes` crate (doc 03 §2 lists one). The jobs that call rails live in `crates/worker`
(T5) because a rail is never called inside the transaction that decided the call (doc 03 §3).

## Complexity Tracking

No constitution violation to justify.
