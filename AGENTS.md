# AGENTS.md — rules of engagement for humans and agents in `ever-co/pay`

Read this before changing the repository. [`CONTRIBUTING.md`](CONTRIBUTING.md) has the workflow; this file has the
rules every change keeps.

## 1. What this repository is

Ever Pay, the streaming-money engine and platform of the Ever family: the flow engine, the ledger, the rail and policy
plugins, the API, the dashboards, the SDKs and the MCP server. The design corpus is in [`docs/`](docs/README.md), the
specs in [`specs/`](specs/README.md), and [`specs/constitution.md`](specs/constitution.md) is the rule set the specs
follow.

## 2. Non-negotiables (defects if broken)

1. **Spec first, then build.** A change of behaviour starts in the spec or the design doc it belongs to, and the doc
   changes in the same pull request. An ambiguous spec is a question (open an issue), never a decision for the
   implementer.
2. **The money path is privileged.** Exact arithmetic (`i128` nanominor, rational rates, `i64` minor units in
   Postgres); `f64` never touches money; the ledger is append-only, zero-sum and hash-chained; a domain change, its
   ledger entry and its outbox event commit together; rails are never called inside a transaction;
   `clippy::unwrap_used` is denied.
3. **The guarantee, the one never, and the flags.** Nobody is paid before a payer has paid; Ever Pay **never
   advances** money (no advance flag exists). On the `stripe_direct` pipe (the payee is the merchant on their own
   Stripe account) every second is billed to the payer and lands in the payee's own account, and Ever holds nothing;
   the docs state this as the lightest shape with its note, never as a claim that Ever needs no licence. On a balance
   pipe a payee's `available` is only payer money that reached the holder and finality, or money a trust tier
   released early **at Ever's risk and marked `released_at_risk`** (never clawed back from the payee). Every pipe
   prints its compliance note. `BALANCE_PIPES`, `EVER_TRIGGERED_PAYOUTS`, `EVER_PAY_HOLDING=platform`,
   `PREPAY_TO_EVER`, `PAYEE_RESERVES`, `CLIFFS_PENDING`, `EVALUATOR_RELEASE`, `ESCROW`, `WITHHOLD_FILER`,
   `W2_PAYROLL`, `OWN_ACCOUNTS` and `DIGITAL_DOLLAR_CUSTODY` are flags, **off by default**, each printing the holder at
   boot when on ([`docs/11-compliance-and-risk.md`](docs/11-compliance-and-risk.md) §1.1). Any change that lets
   `available` rise from anything but `payer:final`, a finalized `pending` release or a marked at-risk release is a
   defect; so is a flag that defaults to on, and so is an entitlement or plan that turns one on.
4. **Everything a decision could change is a plugin.** Tiered crates; no upward edge; plugins never depend on each
   other; CI enforces it. Rails, policies, rate models, time sources, risk gates, notifications, exporters, KYC
   hand-off, MCP and the 402 pattern are plugins or sit behind contracts.
5. **Rail-neutral by construction.** If a contract mentions a provider's type, status or hold window, it is wrong.
   Two rail implementations always exist (`rail-stripe`, `rail-fake`).
6. **Plain English on every public surface.** No crypto vocabulary
   ([`docs/01-naming.md`](docs/01-naming.md) §5); the CI lint (`tools/check-vocabulary.mjs`) is the judge.
7. **Permissive licences only** (MIT / Apache-2.0; named exceptions in `deny.toml`); SPDX headers on every source
   file; our code is Apache-2.0.
8. **Applied migrations never change.** A migration that has run anywhere is immutable: add a new one. The one
   exception is a comment-only rewording pinned with both checksums in `crates/db/src/migrations.rs`.
9. **Cascade `develop → stage → main`; never cherry-pick; never force-push.** The default branch is `develop`.
10. **No silent removal.** Do not remove code, workflows, config or docs as a side effect; propose it in its own pull
    request, or gate the feature instead.
11. **Honesty in the artefact.** Docs describe what exists; what is not built is marked so; every number carries its
    source.
12. **Review threads are resolved before merging.** Every reviewer's and review bot's thread is answered or fixed.

## 3. Working here

- Read [`docs/README.md`](docs/README.md), then the spec you are implementing, then the constitution.
- `just preflight` is what CI runs. The toolchain and formatter files (`rust-toolchain.toml`, `rustfmt.toml`,
  `clippy.toml`, `deny.toml`, `biome.json`, `.editorconfig`) are shared with the other Ever Rust repositories: change
  them deliberately.
- Tests run on real Postgres (`just db`); a skipped database test is a failure in CI.
- Keep the standing tests ([`docs/15-testing-and-quality.md`](docs/15-testing-and-quality.md) §2) green; never delete
  one.
- Write back what you learned: a runbook in [`docs/runbooks/`](docs/runbooks/) or a note in the spec.

## 4. Where things are

| | |
|---|---|
| Vision, concepts, engine, ledger, rails, policies, API | [`docs/00`](docs/00-vision.md) … [`docs/08`](docs/08-api.md) |
| Compliance posture: who holds what, per pipe and flag | [`docs/11-compliance-and-risk.md`](docs/11-compliance-and-risk.md) |
| Security model | [`docs/12-security.md`](docs/12-security.md) |
| Testing, the standing tests and the CI gates | [`docs/15-testing-and-quality.md`](docs/15-testing-and-quality.md) |
| Specs and the constitution | [`specs/`](specs/README.md) |
| Deployment and environment variables | [`deploy/README.md`](deploy/README.md) |

`CLAUDE.md` points here; it is not a second rule set.
