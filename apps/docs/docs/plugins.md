---
title: Plugin guide
description: Everything a product decision could change is a plugin — rails, funding policies, risk gates, rate models, time sources, notifiers. How to write one.
---

# Plugin guide

## What is core and what is a plugin

*Could a product decision change it?* If yes, it is a plugin. The engine's arithmetic cannot change (it
is mathematics) and the ledger's guarantees cannot change (they are the product); the rails, the
funding policies, the rate models, the time sources, the risk rules, the notifications, the
exporters and the agent surfaces all can.

The crates are tiered and the tiers only point down:

| Tier | Crates |
|---|---|
| T0 foundation | `core` (Money, Rate, ids, errors, events), `test-utils` |
| T1 contracts | `plugin-api`, `contracts/rail`, `contracts/policy`, `contracts/pipe`, `contracts/time`, `contracts/notify` |
| T2 primitives | `db`, `ledger`, `engine`, `auth`, `realtime` |
| T3 | `plugin-host` |
| T4 plugins | `plugins/*` — **never depend on each other** |
| T5 | `action` (the one action layer), `api`, `worker`, `server` (the composition root), `sdk-rust`, `mcp`, `cli` |

A plugin depends on T0 and T1 only. It never receives a database or ledger handle: nothing in the
plugin API exposes one, so a plugin cannot write money by itself.

## The contract

```rust
use ever_pay_plugin_api::{Manifest, Plugin, Registrar};

pub struct Hello;

impl Plugin for Hello {
    fn manifest(&self) -> Manifest {
        Manifest { id: "hello", version: env!("CARGO_PKG_VERSION"), description: "The reference plugin" }
    }
    fn register(&self, r: &mut dyn Registrar) -> Result<(), String> {
        Ok(()) // contribute through r: rails, funding policies, risk gates, rate models, shapes, notifiers
    }
}
```

`register` receives a `Registrar` with one method per kind of contribution:

| Contribution | Trait | Examples in the tree |
|---|---|---|
| `rail(…)` | `MerchantPayeeRail` — connect, save a method, authorize, capture, release, charge, refund, balance, verify a notification; plus `economics(method)` | `rail-fake`, `rail-stripe` |
| `usage_rail(…)` | `UsageMeterRail` — report seconds to a merchant-of-record's meter | `rail-polar` (its pipe, `polar_usage`, is not available yet) |
| `funding_policy(…)` | `FundingPolicy` — plan a cadence (block or window) for an outflow on a rail's economics | `funding-reserve` (cards), `funding-charge` (bank debits) |
| `risk_gate(…)` | `RiskGate` — allow, refuse with a slug, or ask a person to confirm | `risk-basic` |
| `rate_model(…)` | `RateModel` — the rate in force at an instant | `rate-models` (flat, scheduled) |
| `shape(…)` | `FundingShape` — a pipe shape with its plain-English note and the flags it needs | registered by the rail plugins |
| `notifier(…)` | `Notifier` — mail, chat, log | `notify-log` |

A plugin that cannot start (missing configuration) returns an error naming what is missing; a
disabled plugin is simply not constructed. The server's composition root is the only place that
lists plugins, and `GET /v1/meta` shows which ones run and each rail's economics.

## Rules that are defects when broken

- **Rail-neutral contracts.** If a contract mentions a provider's type, status or hold window, it is
  wrong. Two rail implementations always exist (`rail-fake` and `rail-stripe`).
- **Never call a rail inside a database transaction.** A rail call is made, its outcome recorded,
  and the money effect booked by the action layer with its ledger entry and outbox event in one
  commit.
- **Exact arithmetic.** `i128` nanominor and exact rational rates; never a float near money.
- **Plain English.** Notes and errors say what happens to whose money, in words a payee
  understands; none of the jargon of digital-currency systems (the project's naming guide lists
  the words, and CI checks them).
- **Licence-shaped behaviour is a flag**, off by default, that prints the holder at boot.
- **No sibling edges.** Plugins meet through the contracts, never through each other.
- **SPDX headers** on every source file; permissive licences only.

## Writing a rail

1. Implement `MerchantPayeeRail` for your provider, keeping its types inside your crate.
2. Publish its economics per method (`RailEconomics`): the fee on an amount, the authorization
   horizon, the minimum charge — the funding policies size blocks from these.
3. Register the funding shapes it carries with their notes.
4. Make `verify_notification` refuse anything unsigned or outside the tolerance.
5. Run the shared rail tests against it and against `rail-fake`; both must pass.
