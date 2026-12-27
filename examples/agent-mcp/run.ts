// SPDX-License-Identifier: Apache-2.0
// agent-mcp — an agent paying for work over MCP, under a mandate (doc 08 §7–8, spec 007 US3).
//
// The integrator (secret key) sets the stage: a connected payee, a payer with a saved card, a
// mandate over the payer's money, and a restricted agent key bound to that mandate. The agent then
// talks to the MCP server with ONLY the agent key and prints the transcript (Markdown).
//
//   EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_… \
//   EVER_PAY_MCP_URL=http://localhost:8792/mcp node run.ts > transcript.md

import EverPay from "@ever-pay/sdk";

const api = process.env.EVER_PAY_URL ?? "http://localhost:8790";
const mcpUrl = process.env.EVER_PAY_MCP_URL ?? "http://localhost:8792/mcp";
const secret = process.env.EVER_PAY_KEY;
if (!secret) throw new Error("set EVER_PAY_KEY (a test secret key) to set the stage");

const out: string[] = [];
const say = (s = "") => out.push(s);

const pay = new EverPay(secret, { baseUrl: api });

// ── the stage (the integrator's server, with its secret key) ────────────────────────────────────
const payee = await pay.payees.create({
  name: "Translator Bot Ltd",
  kind: "software",
  country: "US",
});
await pay.sessions.complete((await pay.payees.connectSession(payee.id)).id, {});
const payer = await pay.payers.create({ name: "Acme Research", email: "ops@acme.example" });
await pay.sessions.complete((await pay.payers.setupPaymentMethod(payer.id, { kind: "card" })).id, {
  card: { number: "4242424242424242", exp_month: 12, exp_year: 2030, cvc: "123" },
});
const mandate = await pay.mandates.create({
  payer: payer.id,
  allowed_payees: [payee.id],
  max_rate: { amount: "200.00", currency: "USD", per: "hour" },
  max_flow_total: { amount: "500.00", currency: "USD" },
  requires_confirmation_above: { amount: "50.00", currency: "USD" },
});
const agentKey = await pay.apiKeys.create({
  kind: "restricted",
  name: "research agent",
  agent: true,
  mandate: mandate.id,
  scopes: ["*"],
});

say("# agent-mcp transcript");
say();
say(
  `Recorded against \`${api}\` (fake rail) and \`${mcpUrl}\` on ${new Date().toISOString().slice(0, 10)}.`,
);
say();
say("The integrator's server set the stage with its secret key:");
say();
say(`- payee \`${payee.id}\` (connected), payer \`${payer.id}\` (card saved)`);
say(
  `- mandate \`${mandate.id}\`: only that payee, at most 200.00 USD per hour, at most 500.00 USD per flow, a person approves anything above 50.00 USD`,
);
say(
  `- agent key \`${agentKey.redacted}\` (restricted, bound to the mandate). The agent never sees the secret key.`,
);
say();

// ── the agent (MCP, agent key only) ─────────────────────────────────────────────────────────────
let id = 0;
async function rpc(method: string, params?: unknown) {
  const res = await fetch(mcpUrl, {
    method: "POST",
    headers: {
      authorization: `Bearer ${agentKey.secret}`,
      "content-type": "application/json",
      accept: "application/json, text/event-stream",
      "mcp-protocol-version": "2026-07-28",
    },
    body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method, ...(params ? { params } : {}) }),
  });
  return (await res.json()) as {
    result?: Record<string, unknown>;
    error?: { code: number; message: string };
  };
}

async function tool(
  name: string,
  args: Record<string, unknown>,
  extra: Record<string, unknown> = {},
) {
  const r = await rpc("tools/call", { name, arguments: args, ...extra });
  const result = r.result ?? {};
  const text = (
    (result.content as Array<{ text: string }> | undefined)?.[0]?.text ?? JSON.stringify(r.error)
  )
    .split("\n\n")[0]
    ?.replace(/\n/g, " ");
  say(`**→ \`${name}\`** \`${JSON.stringify(args)}\``);
  say();
  say(
    `> ${text}${result.resultType ? `  _(resultType: ${String(result.resultType)})_` : ""}${result.isError ? "  _(isError)_" : ""}`,
  );
  say();
  return result;
}

const init = await rpc("initialize", {
  protocolVersion: "2026-07-28",
  capabilities: {},
  clientInfo: { name: "agent-mcp-example", version: "0.1.0" },
});
say(
  `**initialize** → protocol \`${String(init.result?.protocolVersion)}\`, server \`${String((init.result?.serverInfo as { name?: string })?.name)}\``,
);
say();
const list = await rpc("tools/list");
const names = ((list.result?.tools as Array<{ name: string }>) ?? []).map((t) => t.name);
say(`**tools/list** → ${names.length} tools: ${names.map((n) => `\`${n}\``).join(", ")}`);
say();

const rate = { amount: "90.00", currency: "USD", per: "hour" };
await tool("ever_pay_quote_flow", { payer: payer.id, payee: payee.id, rate });
const job = await tool("ever_pay_pay_for", {
  payer: payer.id,
  payee: payee.id,
  rate,
  max_amount: { amount: "45.00", currency: "USD" },
  description: "translate the Q3 report",
  for: "PT30M",
  idempotency_key: `job-${Date.now()}`,
});
const flowId = (job.structuredContent as { id?: string } | undefined)?.id ?? "";
await tool("ever_pay_get_next_charge", { flow: flowId });
await new Promise((r) => setTimeout(r, 1500));
await tool("ever_pay_pause_flow", { flow: flowId });
await tool("ever_pay_resume_flow", { flow: flowId });
await tool("ever_pay_close_flow", { flow: flowId });
await tool("ever_pay_get_receipts", { flow: flowId });

say("Above the mandate's threshold, a person must approve:");
say();
const big = {
  payer: payer.id,
  payee: payee.id,
  rate,
  cap: { amount: "120.00", currency: "USD" },
  idempotency_key: `big-${Date.now()}`,
};
const asked = await tool("ever_pay_open_flow", big);
const sc = asked.structuredContent as { approval?: string; confirmation_url?: string } | undefined;
say(
  `The client shows the person \`${sc?.confirmation_url}\`. Once they approve in the dashboard, the approval returns a one-time value and the agent calls again with the same arguments plus \`approval_token\` (or the client sends it in \`inputResponses\`).`,
);
say();
say("Outside the mandate the API refuses outright, and the tool says why:");
say();
await tool("ever_pay_open_flow", {
  payer: payer.id,
  payee: payee.id,
  rate: { amount: "250.00", currency: "USD", per: "hour" },
  cap: { amount: "20.00", currency: "USD" },
});

process.stdout.write(`${out.join("\n")}\n`);
