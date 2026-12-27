# Ever Pay Constitution

The rules below are not preferences. Every specification, plan and change in this repository is
checked against these principles.

---

## I. Everything is a plugin (NON-NEGOTIABLE)

The core is the flow engine's arithmetic, the ledger's guarantees, the plugin host, identity, the
event bus and the action layer. **Anything a product decision could still change is a plugin**:
every rail, every funding and payout policy, every rate model, every time source, every risk gate,
notifications, exporters, the KYC hand-off, the MCP server, the 402 method. Backend plugins are 100%
Rust; frontend plugins 100% TypeScript. No crate depends upward; plugins never depend on each other;
same-tier edges among non-plugin crates stay acyclic; CI enforces all three. A disabled plugin ships
zero bytes to the browser and does not break boot; a standing test deletes a plugin and expects a
green build.

## II. Permissive licences only (NON-NEGOTIABLE)

Every dependency is MIT or Apache-2.0 (plus the narrow, named exceptions in `deny.toml`). No AGPL,
GPL, SSPL, BSL or source-available code in the product path. Our own code is Apache-2.0 with SPDX
headers. Prefer the best existing permissive package over writing our own; writing our own needs a
stated reason.

## III. The money path is privileged (NON-NEGOTIABLE)

**Accrue continuously; settle periodically; every interval is a parameter.** The meter does not
tick. A rate is money per unit of time, as an exact rational; accrual is `i128` nanominor; cents
appear only at checkpoints with the residue carried; `f64` never touches money. Money is `i64` minor
units in Postgres with `Decimal` only for fee and FX intermediates through one named rounding step.

**The guarantee.** Nobody is ever paid before a payer has paid. On the default pipe (`stripe_direct`:
the payee is the merchant on their own provider account) the promise is **"every second is billed to
the payer and lands in your own account"**; a card block is authorized before it runs and a failed
charge pauses the flow at once. On a balance pipe a payee's `available` has exactly **two ledger
states**: **`final`** — payer money that has reached the holder and is rail-irreversible or past the
scheme's reversal window — and **`released_at_risk`** — money a trust tier released before finality,
at Ever's or the platform's risk, marked so in the ledger and **never clawed back from the payee**;
nothing else may raise `available`. When a payer's balance reaches
zero, every flow of that payer pauses at the computed exhaustion instant. **Ever Pay never advances
money.** Its default shape is the lightest one with its note, never a claim: on `stripe_direct` Ever
instructs charges and possesses no funds; every other pipe prints what it changes about who holds
what, and the balance pipes, Ever-triggered payouts, payers prepaying Ever, payee reserves, cliffs
into pending, evaluator-gated release, escrow, withholding custody, W-2 payroll, Ever's own accounts
and digital-dollar custody are **licence-shaped flags, off by default** (doc 11 §1.1), enabled only
with a legal review's view and any required licences.

A domain change, its ledger entry and its outbox event commit in one transaction or not at all. The
ledger is append-only and hash-chained per shard; corrections are compensating entries, never edits.
Only the engine and rail event handlers post entries; a plugin may *request* a money command and can
never *perform* one. Rails are never called inside a database transaction. `clippy::unwrap_used` is
denied workspace-wide because a panic in the money path is a financial event.

## IV. Rail-neutral by construction

The rail contracts name no provider. The test is a property: if the contract mentions a provider's
type, a provider's status value or a fixed hold window, it is wrong. Every rail declares its
economics; policies derive floors from them and hard-code none. At least two rail implementations
exist at all times. References a rail hands back are opaque; idempotency keys are namespaced by rail.

## V. Real-time is required; the stream is never a dependency

Every balance and flow page is live over SSE; the client ticks accrual locally from a sync; values
patch in place; fan-out is bounded and coalesced; the stream carries public fields only. Every page
works fully with the stream down and shows "as of" rather than a stale number as current. **Money
actions never ride the stream**; they are idempotent HTTPS requests. Events are published from the
transactional outbox after commit, never before.

## VI. Plain English on every public surface

No crypto vocabulary in the API, the SDKs, the dashboards, the docs or the MCP tools: a stablecoin
is a digital dollar on a rail; a wallet address is a payout destination; a blockchain is a rail. A
banned-words lint in CI makes this checkable.

## VII. Developer experience, for people and for agents

Prefixed ids, decimal-string money, idempotency keys, date versioning, RFC 9457 errors, thin events,
signed webhooks with retries and replay, a live stream, test clocks that fire real webhooks,
simulations, generated SDKs pinned to the API version, a curated MCP server bound to mandates, every
docs page as Markdown, `llms.txt`. One action layer powers the API, the dashboard, MCP and the CLI;
a capability reachable in one and not another is a bug.

## VIII. Measured performance, not intended performance

UI/UX is goal one; measured performance goal two. Lighthouse gated at ≥ 0.98; byte budgets in CI;
every performance claim names the seeded corpus it was measured on (100k+ flows, power-law rates); a
measurement on an empty database is not a measurement.

## IX. Spec first; done means spec + docs + tests

**Research precedes design, and design precedes code**: a question the design depends on is answered
before the design is fixed, and the answer's consequences land in the docs and specs in the same
change. Work goes spec → plan → code through Spec Kit; an ambiguous spec is a question to settle in
the spec, never a decision made silently in the code. A unit of work is done only with its
specification, documentation and tests. Money paths require deterministic ledger tests, idempotency
tests and concurrency tests; every absence assertion has a known-dirty control; tests run on real
Postgres. The ten standing tests of `docs/15` §2 are never deleted.

## X. Trivially self-hostable; compliant by default

`docker compose up` = the server plus Postgres, nothing else required. Configuration is environment
variables with one prefix and safe defaults; a real rail without a named operator entity refuses to
boot. The default configuration is the lightest funds flow — the `stripe_direct` pipe: payees on
their own provider accounts, direct charges, no operator-held balances — and every pipe prints its
compliance note; the heavier shapes are behind the **licence-shaped flags**, each with a boot-time
warning (there is no monolithic "custodial mode"). The operator of a deployment is the platform of
record and the software says so.

## XI. Honesty in the artefact

Documentation describes what exists; ambition is marked as future. Every number quoted from outside
carries its date and source, and what could not be verified says so.

---

## Development workflow

`/speckit.specify` (with a **Plugin surface** section) → `/speckit.plan` → implementation → CI gates
(fmt, clippy `-D warnings`, `cargo deny`, tier/purity/vocabulary/OpenAPI guards, unit, Postgres
integration, E2E on the fake rail, size budgets, Lighthouse; nightly Stripe TEST E2E and scale
measurement). Branches cascade `develop → stage → main`; never cherry-pick.

## Governance

This constitution takes precedence over other engineering practice in this repository. An amendment
changes this file together with every spec and doc it affects, in the same change. Complexity that
violates a principle is justified in the specification, not explained afterwards in review.
