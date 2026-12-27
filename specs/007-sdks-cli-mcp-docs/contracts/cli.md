# Contract: the `pay` command line (007)

*Two binaries (doc 09 §5). The developer commands are `pay` (`crates/cli`, crate `ever-pay-cli`), also
installed as `ever-pay` and, for older scripts, as `ever-pay-cli`. The server and the operator commands are
`ever-pay-server` (`crates/server`). Global flags: `--api-base <url>` (env `EVER_PAY_API_BASE`, default
`https://pay-api.ever.co`), `--key <key>` (env `EVER_PAY_KEY`), `--profile <name>`, `--json`
(machine output), `--version`. Exit codes: 0 ok, 1 a refused or failed operation (the RFC 9457 slug
printed), 2 usage error.*

## Developer commands (this feature)

| Command | Flags | Does |
|---|---|---|
| `pay login` | `--key <rk_test_…>` (or prompt), `--profile` | stores the key reference in the profile (OS keychain when available); no browser pairing in the MVP |
| `pay listen` | `--forward-to <url>` (required), `--events <type,…>`, `--print-secret` | subscribes to `/v1/live?topics=account`; forwards each event to the URL with Standard Webhooks headers signed by a per-session secret printed at start; prints status per delivery |
| `pay trigger <event-type>` | `--flow <flow_…>`, `--payer`, `--payee`, `--keep` | performs the REST sequence that produces a real test-mode event (e.g. `flow.paused` = create or reuse a fake-rail pair and flow, then pause it); test keys only |
| `pay fixtures <file.json>` | `--dry-run` | creates objects in order, resolving `${name:path}` references to earlier responses |
| `pay clock create` | `--frozen-time <RFC 3339>`, `--name` | `POST /v1/test_clocks` |
| `pay clock advance <tc_…>` | `--to <RFC 3339>` | `POST /v1/test_clocks/{id}/advance` (≤ 90 days per advance; forward only) |
| `pay flows open` | `--payer --payee --rate "120.00 USD/hour" [--pipe] [--cap] [--heartbeat PT60S]` | `POST /v1/flows` |
| `pay flows pause\|resume\|close <flow_…>` | `--reason` | the matching `POST /v1/flows/{id}/…` |
| `pay flows rate <flow_…> "130.00 USD/hour"` | `--effective-at` | `POST /v1/flows/{id}/rate` |
| `pay pipes list` | — | `GET /v1/pipes` |
| `pay pipes notes <pipe_…>` | — | `GET /v1/pipes/{id}/compliance_notes`, one note per setting |
| `pay docs <topic>` | `--open` | prints `https://pay-app.ever.co/docs/<topic>.md` in the terminal (or opens the page) |
| `pay agent setup` | `--agents claude-code,cursor,vscode`, `--key <agent_…>` | writes the MCP server entry (`https://pay-mcp.ever.co`, the agent key) into each installed coding agent's MCP config; never writes an `sk_` key |

Every command that writes sends an `Idempotency-Key` (generated, printed with `--json`).

## Operator commands (owned by other specs, in the server binary)

| Command | Spec |
|---|---|
| `ever-pay-server serve [--roles api,worker,webhooks,live,mcp]` | spec 004 (role `mcp`: this feature) |
| `ever-pay-server migrate` | spec 001 |
| `ever-pay-server verify-ledger [--shard <s>]` | spec 001 |
| `ever-pay-server plugins dump` | spec 001 |
| `ever-pay-server openapi [--asyncapi] [--check]` | spec 004 (OpenAPI), this feature (`--asyncapi`) |
| `ever-pay-server dev-key` | spec 004 |
| `ever-pay-server pipes …` (operator view of the catalogue) | spec 003 |
| `ever-pay-server reconcile --rail <id> --date <YYYY-MM-DD>` | spec 005 |

## Later

`pay sandbox create <name>` (needs a sandbox route; doc 09 §5) and
`pay validate-402 <url>` (spec 011).
