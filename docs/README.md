# Ever Pay — the design corpus

Read in this order if you have an hour; read **00, 02, 04, 07, 11** if you have twenty minutes.

| # | Document | What it decides |
|---|---|---|
| 00 | [Vision](00-vision.md) | What Ever Pay is, the approach, who it is for, the principles that do not move |
| 01 | [Naming](01-naming.md) | `flow` as the primitive; repository, hosts, crates, packages, image, env prefix, database; banned words |
| 02 | [Concepts](02-concepts.md) | The vocabulary: payer, payee, flow, rate, accrual, checkpoint, balance, runway, funding, payout, mandate; the five clocks; the guarantee |
| 03 | [Architecture](03-architecture.md) | Framework vs platform; tiered crates; the action layer; data flow; frontend packages; deployment |
| 04 | [Flow engine](04-flow-engine.md) | Exact accrual arithmetic, segments, checkpoints, time sources, runway and exhaustion, caps, rate models, live display |
| 05 | [Ledger and money](05-ledger-and-money.md) | Guarantees, chart of accounts, every mapping, finality, sharded hash chain, reconciliation, statements |
| 06 | [Rails and connectors](06-rails-and-connectors.md) | The rail contracts and economics; fee math; tiers; the Stripe mapping; native streaming rails |
| 07 | [Funding and payout policies](07-funding-and-payout-policies.md) | Prefund / reserve / arrears; replenishment; underfunding; payout schedules; trust tiers; disputes |
| 08 | [API](08-api.md) | Conventions, objects, endpoints, events and webhooks, SSE, test clocks, mandates, MCP, the 402 pattern, examples |
| 09 | [SDKs, CLI, widgets](09-sdks-cli-widgets.md) | Generation plan, SDK surface, the live ticker, web components, CLI, docs site |
| 10 | [Platform and UI](10-platform-and-ui.md) | Dashboard, admin, hosted pages, real-time rules, shell and kit |
| 11 | [Compliance and risk](11-compliance-and-risk.md) | Who holds what per mode; money transmission; not-EWA; contractors vs employees; EU/UK; digital dollars; KYC/PCI; the ladder; self-hosters; counsel questions |
| 12 | [Security](12-security.md) | Keys and authority, money-path controls, webhooks, data, fraud patterns |
| 13 | [Ever family integration](13-ever-family-integration.md) | Ever Now, Ever Ops, Ever One, $EVER as a rail, marketplace platforms |
| 14 | [Data model](14-data-model.md) | PostgreSQL schema sketch |
| 15 | [Testing and quality](15-testing-and-quality.md) | The pyramid, the ten standing tests, budgets, CI gates |
| 18 | [Money-streaming algebra](18-money-streaming-algebra.md) | The core framework: sixteen primitives, seven laws, where each lives, the public words, worked examples |

**Specs** (Spec Kit): [`../specs/`](../specs/README.md).
