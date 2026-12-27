# 15 — Testing, quality gates and performance measurement

> Done means spec + docs + tests (constitution IX). Money paths need deterministic ledger
> tests, idempotency tests and concurrency tests; every absence assertion needs a known-good control;
> tests run against real Postgres, never SQLite; performance is measured against a seeded corpus,
> never an empty database.

---

## 1. The pyramid

| Layer | What | Where | Runs |
|---|---|---|---|
| **Property tests** (proptest) | `engine::math`: random segment histories × random checkpoint instants ⇒ Σ checkpoints + final residue == single exact evaluation; residue bounds; the fee algorithm of doc 04 §3.4 (payee leg floored with carry, Ever fee leg the plug, no negative leg, legs sum to gross); exhaustion instant correctness (floored to the ns, `0 ≤ available < k¢` after); cap instant rounded up; rate parse/print round-trip; overflow refusal at the `num`/`den` bounds; mid-flow sync vectors (ticker == engine, clamped at `stops_at`) | `crates/engine` | every PR, seconds |
| **Unit tests** | every crate; ledger triggers (append-only, zero-sum, one currency, hash chain) with **known-dirty controls** that must fail | all crates | every PR |
| **Postgres integration** | transitions, checkpoints, jobs, outbox, policies, rails against the fake rail; a throwaway database per test (`ever_pay_test_<ulid>`) so tests run in parallel; CI sets `EVER_PAY_REQUIRE_DB_TESTS=1` so a skipped DB test fails | `crates/integration-tests` | every PR |
| **Concurrency tests** | races: funding vs checkpoint vs exhaustion on one payer; two workers checkpointing one flow; duplicate rail events; heartbeat at lease expiry | `crates/integration-tests` | every PR |
| **Contract conformance** | every rail plugin against its sandbox (idempotency, economics honesty, neutrality, finality reporting, event replay) | per plugin | nightly + on plugin change |
| **E2E** (Playwright) | the dashboards and widgets on the fake rail: open → pause → resume → close; fund → runway → exhaustion → funding → explicit resume (a `clock` flow never resumes on funding alone; a `heartbeat` flow resumes at its next heartbeat); withdraw standard/instant; onboarding; developer keys and webhooks; a test clock advancing a month | `apps/*/e2e` | every PR |
| **Stripe TEST E2E** | the full money path on Stripe TEST: cash-balance prefund (test bank transfer), card reserve/capture, Connect onboarding, transfer, standard and instant payout, dispute simulation | `tests/stripe-test/` | nightly and before release |
| **Architecture guards** | tier check, core purity (no sqlx/axum in contracts), disabled-plugin build, plain-English lint on public surfaces (banned words list), OpenAPI drift, licence gate (`cargo deny` + JS gate), SPDX headers, no-float lint | `tools/*.mjs`, each with `--self-test` | every PR |
| **Performance** | corpus of 100k+ flows, 10k payers, power-law rates; checkpoint sweep throughput; runway computation; SSE fan-out; API p99 | `just scale`, `just measure` | nightly; gated before release |

## 2. The standing tests (exist from the start, never deleted)

1. **Accrual exactness**: the worked example (14 m 32 s at $120/h = 2,906,666,666,666 nanominor;
   $29.06 + residue 666,666,666) and a thousand random cousins.
2. **The guarantee**: after exhaustion `0 ≤ payer.available < k¢` (k = the flows paused at that
   instant), no flow accruing, and **`Σ payee credits + Σ fee legs = funded − dust`**, where the dust
   is the unbooked sub-cent residues that stayed in `payer:final` (under one cent per flow; doc 04
   §3.3, §6.2) — in every interleaving the race test can produce.
3. **Never advance**: in a **balance pipe** no code path can increase `payee:available` except these,
   each one named row of doc 05 §4's mapping table and posted only by the engine or a rail event
   handler:
   - a checkpoint funded from `payer:final` (row *Checkpoint*);
   - the settlement transfer that moves `payee:unsettled` ("arriving") to `available` once the money
     has reached the payee's holder (row *Settled*);
   - a release of `payee:pending` whose funding reached finality (row *Finality reached*);
   - a tier release before finality, marked **`released_at_risk`** in the entry — Ever underwrites it
     and it is never clawed back from the payee (row *Released at risk*);
   - a failed payout returning its money (row *Payout failed*);
   - owed accrual settled by a funding (row *Owed settled*);
   - a dispute won (row *Dispute won*);
   - a payout reversed by the rail (row *Payout reversed*).

   A mutation test that posts any other debit/credit pair into `payee:available` is refused by the
   ledger's posting templates (known-dirty control), and a second control checks that every row above
   still posts. In a **direct pipe** (`stripe_direct`) `available` is the provider's own balance,
   mirrored from the rail — Ever never computes it, so this test has nothing to guard there.
4. **Ledger guarantees** with controls: an `UPDATE` on an entry raises; an unbalanced entry fails at
   commit; two currencies in one entry fail; a tampered row breaks `verify-ledger`.
5. **Idempotency**: same key same params → same response; same key different params → 409; rail
   idempotency namespaced by rail.
6. **Rail neutrality**: the contract crate's dependency list; a grep over `pub` items for provider
   names; the fake rail passes the same conformance suite as Stripe.
7. **Disabled plugin build**: delete `rail-stripe`; everything compiles and boots on the fake rail.
8. **Reconciliation control**: a deliberately wrong fixture opens a case; the right one does not.
9. **Public-surface vocabulary**: the banned-words lint over API descriptions, UI strings and docs.
10. **Test-clock parity**: every write takes its instants and its ids from **one injected time-and-id
    provider** — deterministic ULIDs, an injected `recorded_at`, per-clock `now` (production: the
    transaction's `clock_timestamp()` widened to nanoseconds; test: the test clock), and jobs keyed by
    `test_clock_id` so clock time and real time never share a `run_at` (doc 04 §2.1). With that in
    place, a scenario run under a test clock produces byte-identical ledger entries to the same
    scenario run in real time with a deterministic clock; a control that lets any write reach
    `now()` or a random ULID directly must break the parity.

## 3. Fixtures and the corpus

`crates/test-utils` ships deterministic clocks, ULID generators, party and flow builders, scripted
fake-rail outcomes and the **scale corpus** generator (100k flows across 10k payers, rates drawn from
a power law between $5/h and $1,000/h, segment histories with realistic pause patterns). Every
performance claim in this corpus names the corpus it was measured on; a number without one is not a
claim (constitution VIII).

## 4. Budgets to measure (not promises)

| Measure | Budget | Method |
|---|---|---|
| Accrual read, 1,000 segments | < 50 µs | criterion benchmark |
| Periodic checkpoint sweep | ≥ 300 entries/s per worker, linear in workers (shards) | scale corpus, 1 h interval |
| Exhaustion job latency | pause booked ≤ 2 s after `t_exhaust` at 10k due/s | scale corpus |
| `GET /v1/flows/{id}` p99 | < 20 ms | k6 against the corpus |
| SSE sync fan-out | 10k subscribers on one hot payer topic, coalesced ≤ 1 msg/s each | hub benchmark |
| Dashboard Lighthouse | ≥ 0.98, target 1.00 | `just measure` |
| Widget bundle | `<ever-pay-ticker>` ≤ 12 KB gzipped | size-limit |

## 5. CI gates (`just preflight` = what CI runs)

`cargo fmt --check` · `cargo clippy --workspace --all-targets -- -D warnings` · `cargo deny check
licenses bans sources advisories` · `cargo test --workspace` (with Postgres) · tier / purity /
disabled-plugin / vocabulary / OpenAPI-drift / SPDX guards · `pnpm biome check` · `pnpm typecheck` ·
web unit tests · Playwright E2E on the fake rail · size-limit · Lighthouse on the dashboard's main
routes · `cargo audit` · `cargo auditable` build with a CycloneDX SBOM · secret scan · the hosted-page
CSP/SRI template check. Release adds cosign signing of every image. Nightly adds the
Stripe TEST E2E, the scale measurement, rail conformance against sandboxes, the fuzz corpus on the
money parsers and the **weekly hosted-page integrity job** (headers and content of every page that
embeds a provider's fields, the 11.6.1-style control that keeps SAQ A).

## 6. Review rules

Every PR: the AI-review rule (read and resolve every bot's threads before merge), the spec it
implements, the tests it adds, and — for anything on the money path — a reviewer who is not the
author. Branches cascade `develop → stage → main`; never cherry-pick.

## 7. Validating the experience, not just the code

The product claims — payees want a live number, payers accept prefunding, instant stays occasional —
are hypotheses with thresholds, tested with real use:

1. **A/B tests in order of information value**: payee headline (ticker vs today-so-far vs both); payer
   headline (runway time vs dollar balance); default schedule (daily vs weekly vs manual) on instant
   uptake; fee presentation (absolute vs absolute + net vs percent); mode-sentence wording on
   comprehension; `runway_low` lead (2× vs 4× settlement time) on top-up compliance.
2. **Pilot metrics** (admin dashboard, MVP): live-view opens per payee-day; payout schedule kept
   at day 30; instant-rail share and fees per payee-month; median payout and refusals below
   `min_amount`; `runway_low` resolved before `t_exhaust`; pauses per payer-month and payee-visible
   paused minutes; tickets per 100 parties by tag; comprehension accuracy (H5) on the live cohort at day 7; 60-day
   retention; notification opt-outs.

| # | Hypothesis | Pass | Fail → consequence |
|---|---|---|---|
| H1 | The live view is used regularly, not compulsively | median 1–4 opens/day; < 5% over 20/day | median > 8 or > 15% over 20 → drop the per-second animation |
| H2 | The weekly free default satisfies most payees (daily carries the rail's own cost) | ≥ 70% keep it at day 30; instant < 25% of payouts | < 50% keep it or instant > 40% → revisit the default |
| H3 | Instant fees are occasional, not habitual | < 10% of payees pay ≥ 4/month; mean < $5/payee-month | ≥ 20% pay ≥ 4/month (CFPB's pattern mirrored) → raise `min_amount`, add friction |
| H4 | Payers comply with runway warnings | ≥ 90% `runway_low` resolved before `t_exhaust`; < 0.1 pauses/payer-month | < 75% or > 0.5 → longer lead, auto-top-up by default |
| H5 | Mode sentences are understood | ≥ 85% correct on "withdraw now?" and "at zero?" | < 70% on either → rewrite copy |
| H6 | The guarantee lowers payment anxiety | worry down ≥ 1 point (7-pt) at day 30, p < 0.05 | no change → the guarantee is not landing in the UI |
| H7 | Payers accept prefunding | ≥ 60% of SMB payers choose `prefund`/`reserve`; median runway ≥ 1 day | < 40% → arrears pressure; revisit the funding defaults |
| H8 | Support load is comprehension-light | < 3 "where is my money" tickets per 100 payees/month | > 8 → the three numbers are not clear |
| H9 | Runway-first beats balance-first | +5 pts top-up compliance, lower pause rate | no difference → simplify to balance |
| H10 | The ticker does not raise regretted draws | set-aside used by ≥ 15%; instant frequency equal across ticker and daily-total arms | ticker arm ≥ 1.5× instant frequency → daily-total headline by default |

A failed hypothesis changes a default in doc 07 or doc 10 through a recorded design decision, not a
hot-fix; H1, H3 and H10 are the kill switches for the per-second animation (doc 10 §2.1).
