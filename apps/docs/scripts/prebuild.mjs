#!/usr/bin/env node
// SPDX-License-Identifier: Apache-2.0
// Before every docs build:
//   1. the vocabulary lint (docs/01 §5) and the no-percentage-fee rule over every page;
//   2. docs/pipes.md must match the notes catalogue (scripts/gen-pipes.mjs --check);
//   3. the committed OpenAPI document and the Scalar reference page go into static/.
// `--check` runs 1 and 2 only.

import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, "..");
const root = join(app, "..", "..");
const checkOnly = process.argv.includes("--check");
let failed = false;

// ── 1. vocabulary and fees ──────────────────────────────────────────────────────────────────────
// The full list of docs/01 §5 with word boundaries and plurals — the same regex as tools/docs-check.sh.
const banned =
  /\b(blockchains?|chains?|wallets?|tokens?|gas|on-chain|off-chain|mints?|burns?|smart contracts?|address(es)?|crypto)\b/i;
// A fee is never a percentage: a number followed by "%" or "percent" is refused on a public page.
const percent = /(\d\s?%|\d\s?per ?cent)/i;
// Text from the notes catalogue is the catalogue's to fix; it is reported, not failed, here.
const generated = new Set(["pipes.md"]);

function* pages(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) yield* pages(p);
    else if (/\.mdx?$/.test(e.name)) yield p;
  }
}

for (const file of pages(join(app, "docs"))) {
  const rel = relative(join(app, "docs"), file).replace(/\\/g, "/");
  let fenced = false;
  readFileSync(file, "utf8")
    .split(/\r?\n/)
    .forEach((line, i) => {
      if (/^\s*(```|~~~)/.test(line)) {
        fenced = !fenced;
        return;
      }
      if (line.includes("vocab-ok")) return;
      // identifiers in code (`moov_wallet`, `approval_token`) are names, not prose
      const prose = fenced ? "" : line.replace(/`[^`]*`/g, "");
      const where = `docs/${rel}:${i + 1}`;
      const v = banned.exec(prose);
      if (v) {
        if (generated.has(rel)) {
          process.stderr.write(
            `warning: ${where}: "${v[0]}" comes from the notes catalogue (crates/contracts/pipe); fix it there\n`,
          );
        } else {
          process.stderr.write(
            `error: ${where}: "${v[0]}" is not used on a public surface (docs/01 §5)\n`,
          );
          failed = true;
        }
      }
      const pc = percent.exec(fenced ? line : prose);
      if (pc && !generated.has(rel)) {
        process.stderr.write(
          `error: ${where}: "${pc[0]}" — fees are amounts per second and per hour, never a percentage\n`,
        );
        failed = true;
      }
    });
}

// ── 2. the Pipes page is current ────────────────────────────────────────────────────────────────
try {
  execFileSync(process.execPath, [join(here, "gen-pipes.mjs"), "--check"], { stdio: "inherit" });
} catch {
  failed = true;
}

if (failed) {
  process.stderr.write("docs prebuild: failed\n");
  process.exit(1);
}
if (checkOnly) process.exit(0);

// ── 3. the API reference ────────────────────────────────────────────────────────────────────────
const openapi = join(root, "contracts", "openapi", "ever-pay.v1.json");
mkdirSync(join(app, "static", "openapi"), { recursive: true });
copyFileSync(openapi, join(app, "static", "openapi", "ever-pay.v1.json"));

const require = createRequire(import.meta.url);
// the package does not export ./package.json: find its folder from its main entry
let scalarPkg = join(app, "node_modules", "@scalar", "api-reference");
if (!existsSync(join(scalarPkg, "package.json"))) {
  scalarPkg = dirname(require.resolve("@scalar/api-reference"));
  while (!existsSync(join(scalarPkg, "package.json")) && dirname(scalarPkg) !== scalarPkg)
    scalarPkg = dirname(scalarPkg);
}
const standalone = ["dist/browser/standalone.js", "dist/browser/standalone.min.js"]
  .map((p) => join(scalarPkg, p))
  .find(existsSync);
if (!standalone)
  throw new Error("docs prebuild: @scalar/api-reference has no browser standalone bundle");
mkdirSync(join(app, "static", "api"), { recursive: true });
copyFileSync(standalone, join(app, "static", "api", "scalar.js"));
const version = JSON.parse(readFileSync(openapi, "utf8"))?.info?.version ?? "";
// absolute paths: the page is reached both as /docs/api and /docs/api/ (keep in step with baseUrl)
const base = (process.env.EVER_PAY_DOCS_BASE_URL ?? "/docs/").replace(/\/?$/, "/");
writeFileSync(
  join(app, "static", "api", "index.html"),
  `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>API reference — Ever Pay</title>
    <meta name="description" content="The Ever Pay API ${version}, generated from the committed OpenAPI document." />
    <link rel="icon" href="${base}img/favicon.svg" />
  </head>
  <body>
    <script id="api-reference" data-url="${base}openapi/ever-pay.v1.json"></script>
    <script>
      document.getElementById("api-reference").dataset.configuration = JSON.stringify({
        hideDownloadButton: false,
        hideClientButton: true,
        showDeveloperTools: "never",
        showToolbar: "never",
        agent: { disabled: true },
        mcp: { disabled: true },
        defaultHttpClient: { targetKey: "shell", clientKey: "curl" },
        metaData: { title: "Ever Pay API reference" },
      });
    </script>
    <script src="${base}api/scalar.js"></script>
  </body>
</html>
`,
);
process.stdout.write("docs prebuild: vocabulary ok, pipes current, API reference staged\n");
