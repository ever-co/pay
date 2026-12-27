# 09 — SDKs, CLI, embeddable widgets and the docs site

*Marks as in doc 08: unmarked is the MVP; "later" marks what comes after the MVP.*

---

## 1. One contract, every surface

```
crates/api (axum + utoipa)  ──generates──▶  contracts/openapi/ever-pay.v1.json   (committed; CI fails on drift)
crates/core event enums     ──generates──▶  contracts/asyncapi/ever-pay.v1.yaml  (webhooks + SSE message schemas)
                                                   │
          ┌────────────────┬────────────────┬──────┴─────────┬─────────────────┬───────────────┐
      @ever-pay/sdk (TS)   ever-pay (Python)   pay-go (Go)   ever-pay-client (Rust)   MCP server   ever-pay-mock
       MVP              later              later          MVP                      MVP          later
```

- **Rust** is first-party: `ever-pay-client` shares the serde models of `ever-pay-core` (a
  `ever-pay-types` crate) and generates only the HTTP layer; `progenitor` (Apache-2.0) is the
  generator.
- **TypeScript, Python, Go** (then Java/Kotlin, Ruby, PHP, .NET by demand) are generated from the
  OpenAPI document with an **open-source generator** — **`perseid`** (Apache-2.0; produces
  Node/Python/Go/Java/C# SDKs for a Rust/utoipa API). **The generated code is committed** to this repo, reviewed,
  published from here and pinned to the monthly API version it was generated for, with the version
  in the import path (`@ever-pay/sdk/2026-10`) — so a contributor to an Apache-2.0 project never needs a
  commercial generator licence to build, test or change the SDKs; regeneration is a maintainer step.
  `openapi-generator` templates serve community languages.
- **Release train**: SDKs, the MCP package, `ever-pay-mock` and fixtures ship together with each
  monthly API version.

## 2. The SDK surface (TypeScript shown; identical nouns everywhere, mirroring doc 08 §3)

```ts
const pay = new EverPay(key, { version: "2026-10-31", testClock?: "tc_…" });
pay.pipes.{create, retrieve, list, update, complianceNotes}
pay.payers.{create, retrieve, list, update, setupPaymentMethod, paymentMethods, removePaymentMethod, charges, state, offboard}
pay.payees.{create, retrieve, list, update, connectSession, disconnect, standing, balance, charges, payouts, statements, receipts, state, offboard}
pay.flows.{quote, open, retrieve, list, pause, resume, setRate, close, heartbeat, reportIntervals, segments, checkpoints, charges, receipts}
pay.charges.{retrieve, list, refund}      pay.refunds.{retrieve}      pay.disputes.{retrieve, list, evidence}
pay.reservations.{retrieve, list, release, adopt}
pay.agents.{create, retrieve, list, update, receipts}    pay.receipts.{retrieve}
pay.mandates.{create, retrieve, list, revoke}             pay.approvals.{retrieve}
pay.apiKeys.{create, retrieve, list, update, roll, revoke}
pay.events.{list, retrieve, redeliver}   pay.webhookEndpoints.{create, retrieve, list, update, delete, rotateSecret, deliveries}
pay.live.subscribe(topics, handler)             // SSE with local ticking (see §3)
pay.testClocks.{create, advance, delete}         // test mode
pay.simulations.{charge, reservation, funding, payout}   // test mode
pay.meta.retrieve()
EverPay.webhooks.verify(headers, body, secret)   // Standard Webhooks + Ever-Pay-Signature
// later: balance pipes and composition
pay.payers.{setupFundingSource, fundingSources, removeFundingSource, fundingInstructions, fund, fundings, balance, refund, statements}
pay.payees.{onboardingSession, setupPayoutDestination, payoutDestinations, removePayoutDestination, payout, quotePayout, taxIdentitySession, taxIdentity}
pay.pools.{create, retrieve, list, addMember, updateMember, removeMember}   pay.payments.{create, retrieve, list}
pay.fxQuotes.{create, retrieve}   pay.payPeriods.{list, retrieve, close}
```

Every method takes `{ idempotencyKey }`; `open`, `pause`, `resume`, `setRate`, `close` are also
idempotent by state. Amounts are strings; the SDK never exposes a float. Fees are typed as rates
(`{ perSecond, perHour, currency, rateExact }`) and the SDK has **no percentage field** for a fee.
Errors are typed from the RFC 9457 slugs (`PayeeNotConnectedError` carries the connect url;
`FlowPausedChargeFailedError` carries the failed charge and the payer's next-action url;
`InsufficientRunwayError` — balance pipes — carries the shortfall and the funding instructions).

## 3. `@ever-pay/live` — the ticker without network traffic

The live client subscribes to `/v1/live`, keeps the last `sync` per topic, and exposes a signal /
callback that recomputes `accrued = settled×10⁹ + residue + rate_exact × (min(now, stops_at) −
settled_through + skew)` every animation frame — the engine's arithmetic ported to TypeScript
(`BigInt`) and tested against the same vectors the Rust engine uses, so the ticker and the ledger
never disagree beyond the displayed rounding. `settled_through` is the last checkpoint instant (what
`settled` and `residue` already contain), and `stops_at` is the earliest instant the flow can stop
accruing (block end, exhaustion, cap, `ends_at`, lease, session): the client clamps to it, so a
ticker with the stream down never shows money that was not earned. **Display rounds down** to the
cent. Formats with `Intl.NumberFormat`, `font-variant-numeric: tabular-nums`, reserved width;
degrades to *"as of 14:32"* when the stream is down; never shows a stale number as current.

## 4. Widgets — `<ever-pay-*>` web components

Built once in SolidJS and published both as Solid components and as framework-agnostic custom
elements via `solid-element` (Shadow DOM), so a React, Vue or plain-HTML host embeds them with a
tag. Each takes a publishable key and a short-lived `client_secret` minted by the integrator's
server; the sensitive steps (card or bank-account entry,
identity documents) happen inside the rail's hosted iframe, never in Ever Pay's DOM. The list is the
one spec 006 US5 builds:

| Widget | Shows / does | Scope |
|---|---|---|
| `<ever-pay-ticker flow="flow_…">` / `payee="pye_…"` | **Earned**, ticking and rounded down, for one flow or a payee's total; state and reason (*paused — card declined*); the pipe's mode label in words (*charged hourly to Acme's card* · *charged daily by bank debit* · later: *funded ahead*, *paid in arrears, $42 owed*) | MVP |
| `<ever-pay-connect payee="pye_…">` | The *Connect your Stripe account* button (Connect Standard OAuth; later: Polar), then the connect status and a link to the payee's own Stripe dashboard | MVP |
| `<ever-pay-save-method payer="pyr_…">` | Save a card or a US bank account once (the rail's hosted fields; the ACH mandate text shown verbatim); the saved methods with remove | MVP |
| `<ever-pay-charges party="…">` | A payer's *next charge: $X at hh:mm · charged today / this week* card, or a payee's *charged so far · in your Stripe balance (as of …)* with the list of charges | MVP |
| `<ever-pay-statement party="…" window="2026-10">` | Hours by flow and rate for a window, with download | MVP |
| `<ever-pay-runway payer="pyr_…">` | Runway, exhaustion time, next top-up, outflow per week (balance pipes) | later |
| `<ever-pay-fund payer="pyr_…">` | Bank-transfer instructions, card/bank-debit setup via the rail's hosted session, top-up suggestions to reach `runway_target` (balance pipes) | later |
| `<ever-pay-withdraw payee="pye_…">` | Available / unsettled / pending / owed, destination picker, the free row first then the paid rows with the fee as an amount and the net, "Withdraw" (balance pipes) | later |
| `<ever-pay-onboard payee="pye_…">` | Launches the rail's hosted identity verification for an Ever-created connected account; shows standing (balance pipes) | later |

Theming: CSS custom properties from the Ever kit's design variables; light and dark; no host CSS
leaks in.

## 5. CLI — `pay`

The developer commands are one Rust program, installed as `pay` and as `ever-pay` (the name `ever pay`
starts); `ever-pay-cli` is the *crate* name, and it still works as a command. The operator commands are
subcommands of the server binary, `ever-pay-server`:

```
ever-pay login | sandbox create <name>
ever-pay listen --forward-to localhost:4242/webhooks        tail events to a local endpoint, with signatures
ever-pay trigger flow.paused [--flow flow_…]                 fire a real event in test mode
ever-pay fixtures flows.json                                 create objects from a fixture file (${name:path} refs)
ever-pay clock create | advance --to 2026-11-30T00:00Z        test clocks
ever-pay flows open|pause|resume|rate|close                  the five verbs
ever-pay pipes list | notes <pipe_…>                         the pipes and their compliance notes
ever-pay docs <topic>                                        docs in the terminal
ever-pay agent setup                                         configure MCP + skills for installed coding agents

ever-pay-server migrate | verify-ledger | openapi | plugins dump | dev-key | reconcile --rail stripe --date 2026-10-30
```

The development credential command is `dev-key`: a credential is a *key* on every Ever surface
(doc 01 §5); doc 03's crate and command tree uses the same name.

## 6. Docs site

`pay-app.ever.co/docs` (Docusaurus 3 like Ever One; Scalar for the reference, MIT): three columns,
language switcher, task quickstarts, a *Concepts* section that is doc 02 of this corpus edited for
the public, a *Pipes* page that renders every pipe setting with its compliance note, a *Compliance
for integrators* page distilled from doc 11, and the full plugin-author guide. Every page is also
served as Markdown; `/llms.txt` with agent instructions; `/.well-known/skills/index.json`; the
OpenAPI and AsyncAPI documents at stable URLs; a changelog per API version with migration guides.

## 7. Examples that ship in the repo

`examples/` carries runnable, CI-tested integrations: *contractor-timer* (TypeScript, heartbeat
flow from a desktop timer on `stripe_direct`), *connect-and-charge* (a payee connects Stripe, a payer
saves a card, a flow runs for an hour on the fake rail and on Stripe TEST), *agent-mcp* (an agent
opening a flow under a mandate), *self-host* (`docker compose`), the Ever Now rail plugin (doc 13),
and, later, *marketplace-direct* (platform with mandates and application fees) and
*pay-per-second-api* (a 402-gated HTTP service). Each example is an end-to-end test against
the fake rail in CI and a quickstart in the docs.
