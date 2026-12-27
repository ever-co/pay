# 01 — Naming: identifiers and words

Ever Pay's primitive is called a **`flow`**: "Open a flow from Acme to Alice at $120 an hour." A flow
is open-ended and rate-based. The code, the API (`/v1/flows`), the `flow_` ids, the SDKs and the MCP
tools use the word. This document lists the identifiers the product uses (§4) and the words it keeps
off every public surface (§5).

---

## 4. Hosts, packages, identifiers

| Thing | Name |
|---|---|
| Repository | `ever-co/pay` (Apache-2.0) |
| Hosts | `pay.ever.co` (website), `pay-app.ever.co` (dashboard, `/v1` API, `/docs`, `/mcp`), `pay-admin.ever.co`; each with `-dev` and `-stage` variants (`pay-app-dev.ever.co`, `pay-admin-stage.ever.co`, …) |
| API base | `https://pay-app.ever.co/v1` (a self-hosted deployment uses its own origin) |
| Rust crates | `ever-pay-*` (`ever-pay-core`, `ever-pay-engine`, `ever-pay-ledger`, `ever-pay-plugin-api`, …); server binary `ever-pay-server` (`crates/server`); CLI crate `ever-pay-cli` (`crates/cli`), installed as `pay` and `ever-pay` (the old command `ever-pay-cli` still works); Rust client `ever-pay-client` |
| npm | `@ever-pay/*`: `@ever-pay/sdk` (SDK), `@ever-pay/widgets`, `@ever-pay/api-client`, `@ever-pay/live`, `@ever-pay/kit` (each marked `private` in its `package.json`) |
| Image | `ghcr.io/ever-co/ever-pay-server` (the `ever-pay-server` binary plus the built dashboard, admin and docs) |
| Env prefix | `EVER_PAY_` |
| Postgres | database `ever_pay`; tables `ever_pay_*` |
| Trademarks | Ever® and Ever Pay™ — see [`TRADEMARKS.md`](../TRADEMARKS.md): the licence does not grant the marks; a self-hosted deployment uses its own brand |

## 5. Words we do not use on any public surface

blockchain · chain · wallet (we say *balance*, *funding source*, *payout destination*) · token
(we say *digital dollar* for a stablecoin, *API key* for a credential) · gas · on-chain/off-chain ·
mint/burn · smart contract · address (we say *destination*) · crypto. A rail plugin's internal code
may use whatever its provider uses; the contract and everything above it may not.
