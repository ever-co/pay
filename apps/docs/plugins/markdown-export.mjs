// SPDX-License-Identifier: Apache-2.0
// Every page is also served as Markdown, and the site lists itself for agents (doc 08 §10):
//   /docs/<page>.md            the page's source, verbatim (front matter included)
//   /docs/llms.txt             title, summary, instructions for agents, one link per page
//   /docs/llms-full.txt        every page, concatenated
//   /docs/.well-known/skills/index.json  and  /docs/skills/ever-pay-integrate/SKILL.md

import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";

function frontMatter(text) {
  const m = /^---\r?\n([\s\S]*?)\r?\n---\r?\n/.exec(text);
  const fm = {};
  if (m) {
    for (const line of m[1].split(/\r?\n/)) {
      const kv = /^([A-Za-z_]+):\s*(.*)$/.exec(line);
      if (kv) fm[kv[1]] = kv[2].replace(/^"(.*)"$/, "$1");
    }
  }
  return { fm, body: m ? text.slice(m[0].length) : text };
}

function* walk(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) yield* walk(p);
    else if (/\.md$/.test(e.name)) yield p;
  }
}

const INSTRUCTIONS = `## Instructions for agents

- Send \`Ever-Pay-Version: 2026-10-31\`, the version these docs describe.
- Use a restricted agent key bound to a mandate. Never ask a person for a secret key (\`sk_…\`), and never put one in a prompt, a log or a URL.
- Every \`POST\` takes an \`Idempotency-Key\`; retry a failure with the same key, and use a new key when the request changes (for example when retrying with an approval).
- Amounts are decimal strings in major units; never compute money with floating point.
- Fees are amounts per second and per hour; never describe a fee as a percentage.
- Quote before you open (\`POST /v1/flows/quote\`), set a \`cap\`, pause when work stops and close when it is done.
- A \`403 confirmation_required\` means a person must approve: show them \`confirmation_url\`, wait, then retry with \`Ever-Pay-Approval\`.
- Events are thin: after an event, read the object at \`related_object.url\` for its current state.
- Read a refusal's \`slug\` and the fields beside it: they say what fixes it.
`;

const SKILL = `---
name: ever-pay-integrate
description: Integrate Ever Pay — pay people and services by the second. Use when connecting payees, saving payer payment methods, opening, pausing and closing flows, verifying webhooks, or ticking live earnings.
---

# Ever Pay integration

1. Read https://pay-app.ever.co/docs/llms.txt and follow its instructions for agents.
2. The quickstart (https://pay-app.ever.co/docs/quickstart.md) is the whole money path on the fake rail.
3. Use @ever-pay/sdk (TypeScript) or ever-pay-client (Rust); both send idempotency keys and retry safely.
4. The API reference is generated from https://pay-app.ever.co/docs/openapi/ever-pay.v1.json.
`;

/** @type {import('@docusaurus/types').PluginModule} */
export default function markdownExport(context) {
  return {
    name: "ever-pay-markdown-export",
    async postBuild({ outDir }) {
      const docsDir = join(context.siteDir, "docs");
      const site = `${context.siteConfig.url}${context.siteConfig.baseUrl}`.replace(/\/$/, "");
      const pages = [];
      for (const file of walk(docsDir)) {
        const text = readFileSync(file, "utf8");
        const { fm, body } = frontMatter(text);
        const rel = relative(docsDir, file).replace(/\\/g, "/").replace(/\.md$/, "");
        const slug = fm.slug ?? `/${rel.replace(/(^|\/)index$/, "")}`;
        const mdPath =
          slug === "/" ? "index.md" : `${slug.replace(/^\//, "").replace(/\/$/, "")}.md`;
        mkdirSync(dirname(join(outDir, mdPath)), { recursive: true });
        writeFileSync(join(outDir, mdPath), text);
        pages.push({
          title: fm.title ?? rel,
          description: fm.description ?? "",
          mdPath,
          slug,
          body,
        });
      }
      const order = ["/", "/quickstart", "/concepts"];
      pages.sort((a, b) => {
        const ia = order.indexOf(a.slug);
        const ib = order.indexOf(b.slug);
        return (ia < 0 ? 99 : ia) - (ib < 0 ? 99 : ib) || a.title.localeCompare(b.title);
      });

      const llms = [
        "# Ever Pay",
        "",
        "> Ever Pay pays people and services by the second. A payer saves a card or bank account once, a payee connects their own Stripe account, and a flow pays the payee at a rate while time passes; the payer is charged for exactly the time that ran. On the launch pipe, stripe_direct, every second is billed to the payer and lands in the payee's own Stripe account.",
        "",
        INSTRUCTIONS,
        "## Docs",
        "",
        ...pages.map((p) => `- [${p.title}](${site}/${p.mdPath}): ${p.description}`),
        "",
        "## Reference",
        "",
        `- [OpenAPI document](${site}/openapi/ever-pay.v1.json): every route and schema, generated from the server`,
        `- [API reference](${site}/api/): the same, browsable`,
        `- [All pages in one file](${site}/llms-full.txt)`,
        "",
      ].join("\n");
      writeFileSync(join(outDir, "llms.txt"), llms);
      writeFileSync(
        join(outDir, "llms-full.txt"),
        pages.map((p) => `<!-- ${site}/${p.mdPath} -->\n\n${p.body.trim()}\n`).join("\n\n---\n\n"),
      );

      mkdirSync(join(outDir, "skills", "ever-pay-integrate"), { recursive: true });
      writeFileSync(join(outDir, "skills", "ever-pay-integrate", "SKILL.md"), SKILL);
      mkdirSync(join(outDir, ".well-known", "skills"), { recursive: true });
      writeFileSync(
        join(outDir, ".well-known", "skills", "index.json"),
        `${JSON.stringify(
          {
            skills: [
              {
                name: "ever-pay-integrate",
                description:
                  "Integrate Ever Pay: connect payees, save payment methods, run flows, verify webhooks, tick live earnings.",
                url: `${site}/skills/ever-pay-integrate/SKILL.md`,
              },
            ],
          },
          null,
          2,
        )}\n`,
      );
    },
  };
}
