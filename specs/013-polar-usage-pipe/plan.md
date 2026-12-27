# Implementation Plan: 013 — The `polar_usage` pipe

**Branch**: `013-polar-usage-pipe` | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/013-polar-usage-pipe/spec.md`; this plan expands its
four stories into US1–US4 and keeps FR-130–FR-139. Source facts: Polar's product, API and webhook
documentation, and Polar's Terms of 2026-03-25 and Acceptable Use Policy of 2026-10-01.

## Summary

The second direct pipe. The payee is a **Polar seller** of software or a digital service; Polar is the
merchant of record. Ever Pay connects the payee's Polar organisation by OAuth, sends Polar's usage
meter the seconds each flow accrues — one event per checkpoint, idempotent by `external_id` — and
mirrors what Polar reports back: the orders Polar bills on its own cycle (*charged so far*) and, where
Polar's API exposes it, the payee's Polar balance (*in your Polar balance*). Ever holds nothing, sends
no charge and takes no fee from money moving through Polar. The pipe is refused for human services
(`payee.kind = human`), because Polar's AUP prohibits them. The
approach: `rail-polar` implements `MerchantPayeeRail`'s connect and mirror methods plus the
`UsageMeterRail` extension in place of direct charges, and registers the `polar_usage` shape with its notes in the pipe registry.

## Technical Context

**Language/Version**: Rust 1.98, edition 2024; TypeScript / SolidJS 1.9 + Vite 8 for the dashboard
and widget changes.

**Primary Dependencies**: `ever-pay-rail-api` (`crates/contracts/rail`: `MerchantPayeeRail`,
`RailEvents`, `UsageMeterRail`), `ever-pay-pipe-api` (`crates/contracts/pipe`: shapes, notes,
flags), `reqwest` 0.12 (rustls) against Polar's REST API `https://api.polar.sh/v1` and the sandbox
`https://sandbox-api.polar.sh/v1`, API version pinned to `2026-10`; Standard
Webhooks verification with the workspace's `hmac`/`sha2`/`base64` (Polar's secrets created on or after
2026-09-08 are Standard Webhooks). No Polar SDK: Polar's docs list TypeScript and
Python SDKs only and its Go SDK repository was archived on 2026-07-22, so there is
no Rust SDK to wrap.

**Storage**: Postgres 17. Core: `ever_pay_payee.connect_provider = 'polar'`,
`polar_organization_id`, the `kind` column, `ever_pay_pipe_party.provider_customer_ref`
(the Polar customer); plugin schema `p_rail_polar` for the encrypted OAuth grant, the product/price
mapping, the subscription, sent usage events and mirrored orders (data-model §3). `bigint` minor for
money; no rate numerator is stored by the plugin.

**Testing**: unit tests on the plugin's mapping; `cargo test -p ever-pay-plugin-rail-polar` against a
recorded sandbox (fixtures) on every PR; the usage-meter half of the rail conformance suite against
Polar's sandbox nightly; the four standing tests of the spec as Postgres integration tests
(`crates/integration-tests/tests/polar_usage_*.rs`), each absence assertion with a known-dirty
control.

**Target Platform**: the server, `ever-pay-server` (Linux containers); Polar's sandbox for every rehearsal.

**Project Type**: a rail plugin plus small additions to the API, the pipe registry, the dashboard and
one widget.

**Performance Goals**: usage reporting fits Polar's published limits — 500 requests/min in production,
100/min in the sandbox — by batching a sweep's checkpoints per organisation; a
checkpoint's usage event leaves within one job cycle of the checkpoint's commit.

**Constraints**: never a Polar type in a `pub` item outside `rail-polar` (neutrality grep, FR-137);
rails never called inside a transaction (the usage event is a job after commit); no fee taken on this
pipe (`fees.ever` = 0, spec Scope); events are immutable at Polar once ingested and billed in the
period Polar *receives* them — so Ever never sends a correction event, it
sends late seconds as their own event and labels them; software and digital services only.

**Scale/Scope**: one plugin (≈ 8 source files), one contract extension, one pipe shape with ≈ 10
notes, one core column, a dashboard card and a widget attribute.

## Constitution Check

*GATE: passed before research; re-checked after design (below).*

| Principle | How this plan complies | Gate |
|---|---|---|
| I. Everything is a plugin | `rail-polar` is a T4 plugin; it registers its pipe shape and notes; disabling it removes the shape and boots (standing test 7) | PASS |
| II. Permissive licences only | No Polar code is used; HTTP client and crypto crates already in the workspace | PASS |
| III. The money path is privileged | Ever moves no money on this pipe; the engine books checkpoints as memo (`due` / `earned`) and the mirror books only what Polar reported (standing test "the mirror never credits anything Polar did not report"); usage events leave by job after commit | PASS |
| IV. Rail-neutral by construction | `UsageMeterRail` names no provider (seconds, an opaque price reference, an `external_id`); the neutrality grep extends to "polar" | PASS |
| V. Real-time; stream never a dependency | The ticker shows *earned* from `sync` as on every pipe; *charged so far* steps when Polar reports an order; "as of" fallback | PASS |
| VI. Plain English | The pipe note is the spec's text verbatim; no crypto vocabulary | PASS |
| VII. Developer experience | Connect via the same `POST /v1/payees/{id}/connect/sessions` with `{provider: "polar"}`; Polar webhooks at `POST /hooks/polar` (mvp-surface); every capability on the API, dashboard and CLI | PASS |
| VIII. Measured performance | The batching budget is checked against Polar's published limits in the sandbox run, with the date | PASS |
| IX. Spec first; done means spec + docs + tests | Standing tests with known-dirty controls | PASS |
| X. Self-hostable; compliant by default | The pipe needs no flag (`flags_required: []`) but is refused for human services; it prints its note; a self-hoster without Polar credentials simply has no `polar_usage` shape | PASS |
| XI. Honesty in the artefact | Polar facts not confirmed against Polar's API (sub-cycle billing, the balance API under OAuth, the event-name list) are marked `[unverified]` | PASS |

**Post-design re-check**: PASS. The spec says "the organisation id is all Ever stores"; ingesting
usage into the payee's organisation needs an OAuth grant, which the plan stores encrypted in the
plugin's schema. That narrows the spec's sentence to *the core* (which stores only the
organisation id), not a principle change.

## Project Structure

### Documentation (this feature)

```text
specs/013-polar-usage-pipe/
├── spec.md              # the feature specification
├── plan.md              # this file
├── research.md          # decisions R1–R8
├── data-model.md
├── quickstart.md
└── contracts/
    └── polar-mapping.md # Polar objects, calls and webhooks ↔ Ever Pay objects and events; the pipe and its note
```

### Source Code (repository root)

```text
crates/contracts/rail/src/usage_meter.rs     # UsageMeterRail (extension trait)
crates/plugins/rail-polar/
├── Cargo.toml
├── src/lib.rs                               # Plugin: registers the rail, the shape, the webhook route, jobs
├── src/client.rs                            # Polar REST client (sandbox/production, version 2026-10)
├── src/connect.rs                           # OAuth connect, grant storage, standing
├── src/pipe.rs                              # the polar_usage shape and its notes (into the crates/contracts/pipe catalogue)
├── src/pricing.rs                           # product / metered price mapping and the rate check
├── src/usage.rs                             # UsageMeterRail: events per checkpoint, batching, external_id
├── src/webhook.rs                           # Standard Webhooks verification, event mapping
├── src/mirror.rs                            # orders → charged so far; balance mirror
├── migrations/                              # schema p_rail_polar
└── tests/{mapping,conformance}.rs
crates/action/src/payees.rs                  # `kind`; connect {provider: polar}
crates/api/src/routes/{payees,hooks,payers}.rs
crates/db/migrations/<ts>_payee_kind.sql
crates/integration-tests/tests/polar_usage_{neutrality,human_refused,idempotent_usage,mirror}.rs
apps/dashboard/src/…                         # payee "in your Polar balance", payer "billed by Polar"
packages/widgets/src/connect/                # <ever-pay-connect provider="polar">
```

**Structure Decision**: everything Polar-specific is inside `crates/plugins/rail-polar`; the core
gains one column (`payee.kind`), one contract extension and one connect parameter. The UI work lives
in the paths spec 006 owns.

## Complexity Tracking

No constitution violation to justify.
