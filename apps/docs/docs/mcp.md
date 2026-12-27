---
title: MCP
description: The Ever Pay MCP server — stateless Streamable HTTP on protocol revision 2026-07-28, sixteen curated tools, the caller's agent key forwarded, approvals as input_required.
---

# MCP

Agents use Ever Pay through the **Model Context Protocol** with the same words developers get.

## Connect a client

```json
{
  "mcpServers": {
    "ever-pay": {
      "type": "http",
      "url": "https://pay-mcp.ever.co/mcp",
      "headers": { "Authorization": "Bearer ${EVER_PAY_AGENT_KEY}" }
    }
  }
}
```

Self-hosted: `ever-pay-mcp --api http://localhost:8790 --bind 127.0.0.1:8792` and
`"url": "http://localhost:8792/mcp"`. The server holds no credential of its own: it forwards each
caller's `Authorization` to the REST API, so an [agent key](./mandates-and-agents.md) is held to
its mandate on every call. A live secret key is refused outright.

## Transport

- **Stateless Streamable HTTP**: one JSON-RPC message per `POST /mcp`, answered with one JSON body;
  no session id, no server-initiated stream (`GET /mcp` answers `405`).
- Protocol revision **`2026-07-28`**; `initialize` also answers clients on `2025-11-25`,
  `2025-06-18` and `2025-03-26`. Methods: `server/discover`, `initialize`, `ping`, `tools/list`,
  `tools/call`.
- `tools/list` is deterministic (sorted by name) with `ttlMs: 3600000` and `cacheScope: "server"`.
- A call without a key answers `401` with
  `WWW-Authenticate: Bearer resource_metadata=".../.well-known/oauth-protected-resource/mcp"`. OAuth
  sign-in is not available yet; the credential is an Ever Pay key.

## The tools

| Tool | Does | REST twin |
|---|---|---|
| `ever_pay_list_pipes` | the account's pipes | `GET /v1/pipes` |
| `ever_pay_get_pipe_notes` | a pipe's note per setting | `GET /v1/pipes/{id}/compliance_notes` |
| `ever_pay_create_payee` | a payee | `POST /v1/payees` |
| `ever_pay_connect_payee` | the link a payee uses to connect their own account | `POST /v1/payees/{id}/connect/sessions` |
| `ever_pay_create_payer` | a payer | `POST /v1/payers` |
| `ever_pay_save_payment_method` | the link a payer uses to save a card or bank account | `POST /v1/payers/{id}/payment_methods/setup_session` |
| `ever_pay_quote_flow` | fees per second and per hour, first charge, notes; nothing opens | `POST /v1/flows/quote` |
| `ever_pay_open_flow` | open a flow (under the key's mandate) | `POST /v1/flows` |
| `ever_pay_pause_flow` · `ever_pay_resume_flow` · `ever_pay_close_flow` | the verbs | `POST /v1/flows/{id}/pause` · `/resume` · `/close` |
| `ever_pay_get_flow` | status, accrued, charged, fees, next charge, sync | `GET /v1/flows/{id}` |
| `ever_pay_get_next_charge` | when and up to how much, for a flow or a payer | `GET /v1/flows/{id}` · `GET /v1/payers/{id}` |
| `ever_pay_get_receipts` | a flow's charges and checkpoints | `GET /v1/flows/{id}/charges` + `/checkpoints` |
| `ever_pay_pay_for` | a capped flow for one bounded piece of work, optionally ending by itself | `POST /v1/flows` with `cap`, `ends_at`, `reference` |
| `ever_pay_list_events` | what happened, newest first | `GET /v1/events` |

Writes take an optional `idempotency_key`; send the same one when retrying. Refusals come back as
tool results with `isError: true` and the problem document, so the model can read what fixes them.

## Approvals

Above the mandate's `requires_confirmation_above`, a tool answers:

```json
{ "resultType": "input_required",
  "inputRequests": { "approval": { "method": "elicitation/create",
    "params": { "mode": "url", "url": "https://pay-app.ever.co/approvals/apr_…", "elicitationId": "apr_…",
                "message": "A person must approve this before it runs: …" } } },
  "requestState": "apr_…",
  "structuredContent": { "status": "confirmation_required", "approval": "apr_…", "confirmation_url": "…" },
  "isError": false }
```

Show the person the link. Once they approve, call the same tool with the same arguments plus
`approval_token` — or let the client send it in `inputResponses`. The server sends it as
`Ever-Pay-Approval` under an idempotency key of its own.

`examples/agent-mcp/transcript.md` in the repository is a recorded session: quote, pay for a piece
of work, pause, resume, close, receipts, the approval answer, and a refusal outside the mandate.
