# Ever Pay Platform

[uri_pay]: https://pay.ever.co
[uri_docs]: docs/README.md
[uri_license]: https://www.apache.org/licenses/LICENSE-2.0
[uri_license_image]: https://img.shields.io/badge/License-Apache%202.0-blue.svg

![visitors](https://visitor-badge.laobi.icu/badge?page_id=ever-co.pay-platform)
[![License: Apache 2.0][uri_license_image]][uri_license]
[![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/ever-co/pay)

## 🌟 What is it

[Ever® Pay™][uri_pay] - **Streaming money for time** - open-source infrastructure that lets any product pay anyone
continuously for time.

A payer funds a **flow** to a payee at a rate (`$120 per hour`). Money accrues to the second, the payee watches it tick,
and the payer is charged and the payee is paid on independent cadences. Nobody needs to know anything about
blockchains. Ever Pay is a Rust framework (the flow engine, a double-entry ledger, rail and policy contracts) inside a
platform (API, dashboards, SDKs, an MCP server, a hosted service).

A **pipe** is the configured path a flow runs through: which provider, who holds what, how the payer is charged, how
the payee is paid, and a plain-English note on what each setting means legally. The `stripe_direct` pipe needs no
paperwork: the payee connects their own Stripe account, the payer saves a card or bank account once, and Ever Pay
creates ordinary periodic charges from one to the other for the seconds worked, taking its per-second fee as an
application fee. Money never rests with Ever, and **Ever Pay never advances money**: nobody is paid before a payer has
paid.

```
Payer ──[saved card · bank account]──▶ periodic charge on the payee's own Stripe account ──▶ payee's own payout schedule
        flow @ rate, counted to the second by Ever Pay · Ever's per-second fee as an application fee
```

Ever® Pay™ is a part of [Ever® Platform™](https://ever.co) - The everything platform for businesses™.

## ✨ Features

- **Flow engine** — exact accrual to the second (rational rates, `i128` arithmetic; `f64` never touches money), with
  its laws checked by property tests
- **Ledger** — double-entry, append-only and hash-chained; every domain change, its ledger entry and its outbox event
  commit together
- **Pipes** — each with its compliance note, printed in the API, the dashboard and the docs; risky shapes are flags,
  off by default
- **Rails as plugins** — Stripe (Connect, `stripe_direct`), Polar, and a sandbox rail for tests and local use
- **Funding and payout policies** — charge-as-you-go and reserve funding, rate models, risk gates
- **REST API with OpenAPI** ([`contracts/openapi/ever-pay.v1.json`](contracts/openapi/ever-pay.v1.json)), signed
  webhooks, mandates, idempotency keys and test clocks
- **Live stream** — every balance and flow over server-sent events, and pages that keep working with the stream down
- **Dashboard, admin and hosted pages** — SolidJS apps served by the same binary
- **SDKs and tools** — a TypeScript SDK, a Rust SDK, a live ticker, web-component widgets, the `pay` developer
  tool and an MCP server for agents
- **Self-hostable** — one image plus Postgres, through `docker compose`

Read more in the [documentation][uri_docs].

## 🔗 Links

- **<https://pay.ever.co>** — the Ever Pay website.
- **<https://pay-app.ever.co>** — Ever Pay hosted by Ever (dashboard and API); the docs site is at
  <https://pay-app.ever.co/docs/>.
- **<https://ever.co>** — get more information about our company products.

## 💻 Demo, Testing and Production

### Production (SaaS)

Ever® Pay™ is hosted at <https://pay-app.ever.co> (staff admin: <https://pay-admin.ever.co>). It is in pre-release,
please use it cautiously.

### Staging and Development

- Staging (from the `stage` branch): <https://pay-app-stage.ever.co> (admin: <https://pay-admin-stage.ever.co>).
- Development (from the `develop` branch): <https://pay-app-dev.ever.co> (admin: <https://pay-admin-dev.ever.co>).

Both are used to test changes before they reach production; their data may be reset at any time.

## 🧱 Technology Stack and Requirements

- [Rust](https://www.rust-lang.org) (1.98, pinned in `rust-toolchain.toml`) / [Axum](https://github.com/tokio-rs/axum)
  / [SQLx](https://github.com/launchbadge/sqlx) — the server, the CLI and the MCP server
- [PostgreSQL](https://www.postgresql.org) 17 — the database and the ledger
- [SolidJS](https://www.solidjs.com) / [Kobalte](https://kobalte.dev) / [Tailwind CSS](https://tailwindcss.com) —
  the dashboard, the admin and the kit
- [Docusaurus](https://docusaurus.io) — the docs site
- [TypeScript](https://www.typescriptlang.org), [Node.js](https://nodejs.org) (>= 24) and [pnpm](https://pnpm.io) 10
  — the web workspace and the SDK
- [just](https://just.systems) — the task runner
- [Docker](https://www.docker.com) — the image and the self-host compose file

## 🧰 Apps & Packages

The repository holds a Rust workspace in tiers and a pnpm workspace
([`docs/03-architecture.md`](docs/03-architecture.md)):

- `crates/core` → `crates/{plugin-api,contracts/*}` → `crates/{db,ledger,engine,auth,realtime}` →
  `crates/plugin-host` → `crates/plugins/*` → `crates/{action,api,worker,mcp,server,cli}`. No crate depends upward,
  plugins never depend on each other, and CI refuses a violation (`tools/check-crate-tiers.mjs`).
- `crates/server` — one binary, `ever-pay-server`, with the roles `api,worker,webhooks,live`.
- `crates/plugins/*` — rails (`rail-stripe`, `rail-polar`, `rail-fake`), funding policies, rate models, risk and
  time sources, notifications.
- `apps/dashboard`, `apps/admin`, `apps/docs` — the dashboard and hosted pages, the staff admin, the docs site.
- `packages/*` — the API client and SDK, the kit, the live ticker and the widgets.
- `contracts/` — the committed OpenAPI document and the shared ticker vectors.
- `deploy/` — the one-image Dockerfile and the Ever One app manifest ([`deploy/README.md`](deploy/README.md)).
- `examples/` — self-hosting, an agent over MCP, a contractor timer, connect-and-charge.
- `tools/` — the CI guards (crate tiers, core purity, SPDX headers, vocabulary), each with a self-test.

## 📄 Documentation

Start at [`docs/README.md`](docs/README.md): the design corpus, from the vision and the concepts to the flow engine,
the ledger, the rails, compliance and security. The specs are in [`specs/`](specs/README.md) (Spec Kit), with the
[constitution](specs/constitution.md) that every spec follows. The public docs site is built from
[`apps/docs`](apps/docs).

## 🚀 Quick Start

### With Docker Compose

```sh
docker compose up -d postgres           # Postgres 17 on 127.0.0.1:55490
docker compose --profile app up -d      # the server from the image, on the sandbox rail
```

### Manually

```sh
docker compose up -d postgres
export DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55490/ever_pay
export EVER_PAY_SECRET_KEY=change-me-to-40-random-characters-0000000
export EVER_PAY_PUBLIC_URL=http://localhost:8790
export EVER_PAY_DEV_LOGIN=1                    # sign in to the dashboard by e-mail only (local only)
cargo run -p ever-pay-server -- serve --migrate       # API and dashboard on :8790, admin on :8791
cargo run -p ever-pay-server -- dev-key --name me     # prints a sk_test_ key once
```

The sandbox rail moves no real money. Every setting is an environment variable with the prefix `EVER_PAY_`
([`deploy/README.md`](deploy/README.md)); more in [`examples/self-host`](examples/self-host/README.md).
`just preflight` runs every CI gate locally (format, lints, guards, tests on real Postgres, web and docs checks).

## 💌 Contact Us

- [Ever.co Website Contact Us page](https://ever.co/contacts)
- For business inquiries: <mailto:ever@ever.co>
- Please report security vulnerabilities to <mailto:security@ever.co>

## 🔐 Security

Ever® Pay™ follows good security practices, but 100% security cannot be guaranteed in any software!
Ever® Pay™ is provided AS IS without any warranty. Use at your own risk!
See more details in the [LICENSE](LICENSE).

In a production setup, all client-side to server-side (backend, APIs) communications should be encrypted using
HTTPS/WSS/SSL.

If you discover any issue regarding security, please disclose the information responsibly as described in
[SECURITY.md](SECURITY.md), and not by creating a GitHub issue.

## 🛡️ License

We support the open-source community. If you're building awesome non-profit/open-source projects, we're happy to
help — feel free to contact us at <mailto:ever@ever.co> to make a request.

This software is available under the [Apache License, Version 2.0](https://www.apache.org/licenses/LICENSE-2.0)
(Apache-2.0). Every source file carries an `SPDX-License-Identifier: Apache-2.0` header, and CI refuses files without
one.

#### Please see [LICENSE](LICENSE) and [NOTICE](NOTICE) for more information on licenses

## ™️ Trademarks

**Ever**® is a registered trademark of [Ever Co. LTD](https://ever.co).
**Ever® Pay™**, **Ever® Now™**, **Ever® One™**, **Ever® Ops™** and **Ever® Gauzy™** are all trademarks of
[Ever Co. LTD](https://ever.co).

The code is Apache-2.0; the names are not. The trademarks may only be used with the written permission of Ever Co.
LTD. and may not be used to promote or otherwise market competitive products or services
([TRADEMARKS.md](TRADEMARKS.md)).

All other brand and product names are trademarks, registered trademarks, or service marks of their respective holders.

## 🍺 Contribute

- Please give us a :star: on Github, it **helps**!
- You are more than welcome to submit feature requests and bug reports in the
  [issues](https://github.com/ever-co/pay/issues).
- Pull requests are always welcome! Please base pull requests against the _develop_ branch, read
  [CONTRIBUTING.md](CONTRIBUTING.md), and run `just preflight` before you push.

## 💪 Thanks to our Contributors

You can view the full list of our [contributors tracked by GitHub](https://github.com/ever-co/pay/graphs/contributors).

<img src="https://contributors-img.web.app/image?repo=ever-co/pay" />

## ⭐ Star History

[![Star History Chart](https://stats-github.ever.co/svg?repos=ever-co/pay&type=Date)](https://stats-github.ever.co/#ever-co/pay&Date)

## ©️ Copyright

#### Copyright © 2026-present, Ever Co. LTD. All rights reserved

## 🔥 P.S

- If you are interested in an Open Business Management Platform (ERP/CRM/HRM), check out our open-source
  [Ever Gauzy](https://github.com/ever-co/gauzy) platform.
- Explore the rest of the [Ever Platform](https://ever.co) family of products.
