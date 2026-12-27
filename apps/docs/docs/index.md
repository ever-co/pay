---
slug: /
title: Ever Pay
description: Pay people and services by the second. What Ever Pay is, what it guarantees, and where to start.
sidebar_label: Overview
---

# Ever Pay

Ever Pay pays people and services **by the second**. A payer saves a card or a bank account once; a
payee connects their **own** Stripe account; a **flow** pays the payee at a rate while time passes,
and the payer is charged for exactly the time that ran. The payee watches the money tick up live.

On the default pipe, `stripe_direct`, **every second is billed to the payer and lands in the payee's
own Stripe account**. The payee is the merchant on their own account; Ever instructs the charges and
takes its fee as an application fee on each one. Nobody is shown money a payer has not paid or
committed: if a charge fails, the flow pauses at once.

## Start here

| If you want to… | Read |
|---|---|
| See the whole money path in ten minutes, on the fake rail | [Quickstart](./quickstart.md) |
| Understand flows, pipes and the five clocks | [Concepts](./concepts.md) |
| Know who holds what, setting by setting | [Pipes](./pipes.md) and [Compliance for integrators](./compliance.md) |
| React to what happens | [Webhooks](./webhooks.md) and the [live stream](./live.md) |
| Test a month in ten seconds | [Test clocks](./test-clocks.md) |
| Let an agent pay under limits a person set | [Mandates and agents](./mandates-and-agents.md) and [MCP](./mcp.md) |
| Use a library | [SDKs](./sdks.md) (TypeScript `@ever-pay/sdk`, Rust `ever-pay-client`) and the [CLI](./cli.md) |
| Run it yourself | [Self-hosting](./self-hosting.md) and the [plugin guide](./plugins.md) |
| See it inside a product | [Ever Now on Ever Pay](./ever-now.md) |

The full reference is generated from the committed OpenAPI document:
[API reference](pathname:///docs/api/). Every page here is also served as Markdown (add `.md` to its
URL), and [`llms.txt`](pathname:///docs/llms.txt) lists them for agents.

## Conventions in one table

| | |
|---|---|
| Base URL | `https://pay-api.ever.co/v1` hosted; `/v1` on any self-hosted origin |
| Keys | `Authorization: Bearer sk_test_…` (secret), `rk_test_…` (restricted; agent keys are restricted keys bound to a mandate), `pk_test_…` (publishable). Live keys say `_live_` |
| Version | `Ever-Pay-Version: 2026-10-31` |
| Money | `{"amount":"29.06","currency":"USD","minor":2906}` — decimal strings, never floats |
| Rates | in: `{"amount":"120.00","currency":"USD","per":"hour"}` (`second`, `minute`, `hour`, `day`, `week`; never `month`); out: the same plus `rate_exact` |
| Fees | an amount **per second** and **per hour**; never a percentage, in any field or any string |
| Writes | JSON bodies; every `POST` takes an `Idempotency-Key` (replayed for 24 hours) |
| Errors | RFC 9457 problem documents with a stable `slug` ([Errors](./errors.md)) |
| Lists | `{"object":"list","data":[…],"has_more":…,"next_cursor":…}`, `?limit=&cursor=` |
