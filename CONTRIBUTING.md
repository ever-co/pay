# Contributing to Ever Pay

Thank you for helping. Ever Pay moves money, so the bar for the money path is high; everything else follows the usual
open-source flow.

1. Read [`AGENTS.md`](AGENTS.md) (the rules every change keeps), [`docs/README.md`](docs/README.md) and the spec in
   [`specs/`](specs/README.md) your change belongs to. An ambiguous spec is a question: open an issue rather than
   deciding it in code.
2. Open an issue first for anything larger than a fix, so the design can be agreed before you build it.
3. Branch from `develop` and open the pull request against `develop`. Branches cascade `develop → stage → main`;
   nothing is cherry-picked and nothing is force-pushed.
4. Every source file carries `SPDX-License-Identifier: Apache-2.0` in its first lines; dependencies must be MIT or
   Apache-2.0 compatible (`cargo deny`, see `deny.toml`).
5. Run `just preflight` before you push: it is what CI runs (format, lints, guards with their self-tests, tests on real
   Postgres, the web and docs checks). Database tests need `just db`.
6. Money-path changes (accrual, checkpoints, the ledger, fundings, reservations, settlements, payouts, refunds,
   disputes) need deterministic ledger tests, idempotency tests and concurrency tests, and keep the standing tests of
   [`docs/15-testing-and-quality.md`](docs/15-testing-and-quality.md) §2 green.
7. Docs describe what exists. When a change alters behaviour, change the doc or spec that describes it in the same
   pull request.

Please report security issues privately as described in [SECURITY.md](SECURITY.md), never in an issue.

By contributing you agree that your contribution is licensed under the Apache License, Version 2.0.
