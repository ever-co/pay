# Specs — Spec Kit for Ever Pay

Work goes **constitution → spec → plan → code** (constitution IX). This directory holds the
constitution and one folder per feature. Each `spec.md` follows the Ever Spec Kit template:
prioritised, independently testable user stories with acceptance scenarios; functional requirements;
the **plugin surface** (which crates and contracts the feature touches); edge cases; and what is
explicitly out of scope. The specs of built features (001–008 and 013) also carry `plan.md` (the
technical approach and the constitution check), `research.md` (the decisions, why, and what was
rejected), `data-model.md`, `quickstart.md` (how to run and verify it) and `contracts/`. The outlines
(009–012) are one `spec.md` each.

The built product is the `stripe_direct` pipe (the payee is the merchant on their own Stripe
account) with a dashboard, the TypeScript SDK, the MCP server, the docs site and the Ever Now
integration, on an engine and ledger that serve both pipe classes. The `polar_usage` pipe is the
second direct pipe. The balance pipes (prefund, runway, Ever-triggered payouts, trust tiers), more
rails, FX, W-2 payroll, composition at the API and digital-dollar rails are later and sit behind
flags (doc 11 §1.1).

| # | Spec | Covers | Status |
|---|---|---|---|
| — | [Constitution](constitution.md) | the eleven principles every spec is checked against | — |
| 001 | [Foundations](001-foundations/spec.md) | repository, core types, ledger, database layer, plugin host | built |
| 002 | [Flow engine](002-flow-engine/spec.md) | accrual, transitions, runway, time sources | built |
| 003 | [Pipes and policies](003-policies/spec.md) | charge cadences, funding, payout, trust tiers, risk gates | built (direct pipes; balance pipes later) |
| 004 | [API and developer surface](004-api-and-developer-surface/spec.md) | API, events, live stream, test clocks, mandates | built |
| 005 | [Stripe rail](005-stripe-rail/spec.md) | the `stripe_direct` pipe | built |
| 006 | [Dashboard and widgets](006-dashboard-and-widgets/spec.md) | dashboard, hosted pages, widgets, admin | built (balance-pipe views later) |
| 007 | [SDKs, CLI, MCP, docs site](007-sdks-cli-mcp-docs/spec.md) | TypeScript and Rust SDKs, CLI, MCP server, docs site | built (Python and Go SDKs later) |
| 008 | [Ever Now integration](008-ever-now-integration/spec.md) | Ever Now's slots as flows on `stripe_direct` | built |
| 009 | [Direct mode for platforms](009-platform-direct-mode/spec.md) | bring-your-own rails, platform fees and risk, composition at the API | outline, not built |
| 010 | [Balance pipes, more rails, multi-currency](010-more-rails-and-fx/spec.md) | prefund and runway, EU/UK, further rails, FX, tax forms | outline, not built |
| 011 | [Digital dollars, streaming rails, 402](011-tier5-rails-and-402/spec.md) | digital-dollar and native streaming rails, the 402 method | outline, not built |
| 012 | [W-2 wages through a payroll partner](012-w2-payroll-partner/spec.md) | Shape A: Ever as the hours source for a licensed payroll partner | outline, not built |
| 013 | [The `polar_usage` pipe](013-polar-usage-pipe/spec.md) | software, API and agent payees billed through Polar as merchant of record | built |

Conventions: FR-nnn functional requirements; AS-n acceptance scenarios in Given/When/Then; every
spec names its standing tests (`docs/15` §2).

**FR numbering: each spec owns a block of ten and never writes outside it.** 001 → FR-001–009;
002 → FR-010–019; 003 → FR-020–029; 004 → FR-030–039; 007 → FR-040–049; 005 → FR-050–059;
006 → FR-060–069; FR-070–079 reserved; 008 → FR-080–089; 009 → FR-090–099; 010 → FR-100–109;
011 → FR-110–119; 012 → FR-120–129; 013 → FR-130–139. A spec that runs out of numbers merges
requirements; it does not borrow a neighbour's block.
