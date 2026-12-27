# Contract: the MCP tools (007)

*Served by `crates/plugins/mcp` at `pay-mcp.ever.co` on MCP spec 2026-07-28 (stateless,
`server/discover`). Every tool calls the same `ever-pay-action` action as its REST twin
(constitution VII); a tool is registered only when its twin exists in the deployment. Doc 08
§8 counts ≈ 16 tools (the test-clock tool not counted); the ≈ 14 core tools are the same set
without `pay_for` and `get_receipts`.*

## Authorization

- Bearer: an OAuth access token from Rauthy (RFC 9728 metadata at
  `/.well-known/oauth-protected-resource`; RFC 8707 `resource` = `https://pay-mcp.ever.co`; `iss`
  validated) **or** an `agent_`-tagged restricted key. `sk_…` and untagged keys are refused from the
  first release.
- Scopes: `read`, `flows:write`, `money:write`, `payouts:write`, `admin`; a missing scope answers
  `insufficient_scope` with the scope hint.
- A key or session bound to a **mandate** passes every call through spec 004's mandate check; a
  revoked mandate refuses the next call at once (`403`).
- Above the mandate (or a default approval rule): `resultType: "input_required"` with the dashboard
  approval URL and the approval id; the client retries with the `approval_token`; one approval
  object, one expiry, used once.

## Tools

| Tool | REST twin | Scope | Approval rule (agent keys) | Availability |
|---|---|---|---|---|
| `ever_pay_search_docs` | the docs site search index; `pay docs <topic>` | `read` | none | MVP |
| `ever_pay_api_read` | any allow-listed `GET /v1/…` | `read` | none | MVP |
| `ever_pay_api_write` | allow-listed `POST/PATCH/DELETE /v1/…` (money routes excluded; they have their own tools) | per route | per route | MVP |
| `ever_pay_create_payee` | `POST /v1/payees` | `flows:write` | none | MVP |
| `ever_pay_get_balance` | `GET /v1/payees/{id}/balance` (payer: `GET /v1/payers/{id}` `charges`) | `read` | none | MVP |
| `ever_pay_get_next_charge` | `GET /v1/payers/{id}` (`charges.next`) / `GET /v1/flows/{id}` (`next_charge`) | `read` | none | MVP |
| `ever_pay_open_flow` | `POST /v1/flows` | `flows:write` | above the mandate (`max_rate`, `max_per_interval`, `max_flow_total`, `requires_confirmation_above`) | MVP |
| `ever_pay_pause_flow` | `POST /v1/flows/{id}/pause` | `flows:write` | none | MVP |
| `ever_pay_resume_flow` | `POST /v1/flows/{id}/resume` | `flows:write` | above the mandate | MVP |
| `ever_pay_set_flow_rate` | `POST /v1/flows/{id}/rate` | `flows:write` | a raise above the mandate | MVP |
| `ever_pay_close_flow` | `POST /v1/flows/{id}/close` | `flows:write` | always when `owed > 0` (balance pipes) | MVP |
| `ever_pay_list_flows` | `GET /v1/flows` | `read` | none | MVP |
| `ever_pay_request_payout` | `POST /v1/payees/{id}/payouts` | `payouts:write` | always (default rule); on `stripe_direct` the answer is that payouts are the payee's own at the provider, with the dashboard link | MVP |
| `ever_pay_advance_test_clock` | `POST /v1/test_clocks/{id}/advance` | `admin` (test mode only) | none | MVP, test mode, via the tasks extension |
| `ever_pay_get_runway` | `GET /v1/payers/{id}/balance` (balance pipes) | `read` | none | later (balance pipes) |
| `ever_pay_fund_payer` | `POST /v1/payers/{id}/fund` (balance pipes) | `money:write` | above a threshold | later (balance pipes) |
| `ever_pay_get_receipts` | `GET /v1/flows/{id}/receipts`, `GET /v1/agents/{id}/receipts` | `read` | none | later |
| `ever_pay_pay_for` | `POST /v1/flows` under an MPP `ever` challenge | `money:write` | above the mandate | later |

**Blocked outright for agent keys** (doc 08 §8): any payout-destination or connected-account change
(`POST /v1/payees/{id}/connect/disconnect` and the later destination routes are not in the
`api_write` allow-list for agent keys); mandate creation or raise needs a human.

## Discovery and listing

`tools/list` is deterministic (sorted by name) with `ttlMs: 3600000` and `cacheScope: "server"`;
descriptions are hand-curated plain English and pass the vocabulary lint. `server.json` for the MCP
Registry entry `co.ever.pay/mcp` (DNS proof for `ever.co`) is kept in `crates/plugins/mcp/`;
publishing it, then the Stripe Directory and AI assistants' connector directories, is a maintainer
step (AGENTS.md §2). Every call is logged to the request-log store with `source = mcp` and appears in
the developer dashboard (spec 006 US3).
