# agent-mcp

An agent pays for work by the second over MCP, under a mandate, with only a restricted agent key.

1. Run the API and the MCP server:
   `ever-pay-server serve` (port 8790) and `ever-pay-mcp --api http://localhost:8790 --bind 127.0.0.1:8792`.
2. Give your MCP client `mcp.json` (Claude Code, Cursor and most clients read this shape) with
   `EVER_PAY_AGENT_KEY` set to an agent key: a restricted key created with
   `POST /v1/api_keys {"kind":"restricted","agent":true,"mandate":"mnd_…"}`. Never give an agent a
   secret key; the server refuses live secret keys outright.
3. Or run the scripted agent, which sets the stage with your test secret key and then talks to MCP
   with the agent key only:

   ```sh
   EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_… \
   EVER_PAY_MCP_URL=http://localhost:8792/mcp pnpm --filter @ever-pay/example-agent-mcp start
   ```

`transcript.md` is one such run, recorded on the fake rail. Above the mandate's
`requires_confirmation_above`, a tool answers `resultType: "input_required"` with the approval link;
a person approves in the dashboard and the agent calls again with `approval_token`.
