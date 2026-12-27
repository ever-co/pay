#!/usr/bin/env node
// SPDX-License-Identifier: Apache-2.0
/**
 * Plain English on every public surface (constitution VI, docs/01 §5): no crypto vocabulary in the
 * Rust crates' documentation comments, in user-facing strings of the apps and packages, or in the
 * public docs. A rail plugin's internals may use its provider's words; the contracts and everything
 * above them may not. A line that names a banned word on purpose carries `vocab-ok` (with a reason).
 * `--self-test` proves it fails on a known-dirty line.
 *
 * Credentials: "token" is banned as a name for money or balances; session and approval credentials
 * in the auth layer are named by the API contract (`approval_token`) and are allowed there only.
 */
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const BANNED =
  /\b(blockchains?|on-chain|off-chain|wallets?|gas fees?|smart contracts?|crypto(currenc(y|ies))?|stablecoins?|mint(ed|ing)?|burn(ed|ing)?)\b/i;
const SKIP_DIR = new Set([
  "node_modules",
  "dist",
  "target",
  ".turbo",
  "build",
  ".docusaurus",
  "coverage",
  "fixtures",
]);
const ALLOW_PATH = [
  // test files are not a public surface (they may name banned words to assert their absence)
  /\.test\.tsx?$/,
  /crates[\\/]plugins[\\/]rail-/,
  /crates[\\/]auth[\\/]/,
  /tools[\\/]check-vocabulary\.mjs$/,
];

function* walk(dir, ext) {
  let entries = [];
  try {
    entries = readdirSync(dir);
  } catch {
    return;
  }
  for (const e of entries) {
    if (SKIP_DIR.has(e) || e.startsWith(".")) continue;
    const p = join(dir, e);
    const s = statSync(p);
    if (s.isDirectory()) yield* walk(p, ext);
    else if (ext.test(e)) yield p;
  }
}

/** Lines that reach a reader: Rust doc comments; string literals and JSX text in TS/TSX. */
function publicLines(file, text) {
  const lines = text.split("\n");
  if (file.endsWith(".rs"))
    return lines
      .map((l, i) => [i + 1, l])
      .filter(([, l]) => /^\s*\/\/[/!]/.test(l) || /"[^"]*"/.test(l));
  return lines.map((l, i) => [i + 1, l]).filter(([, l]) => /["'`>][^"'`<]*\w/.test(l));
}

function scan(files) {
  const hits = [];
  for (const f of files) {
    if (ALLOW_PATH.some((r) => r.test(f))) continue;
    const text = readFileSync(f, "utf8");
    for (const [n, l] of publicLines(f, text)) {
      if (l.includes("vocab-ok")) continue;
      // the platform's Web Crypto API (`crypto.randomUUID`, `crypto.subtle`, `node:crypto`) is code
      const m = l.replace(/node:crypto|crypto(?=\.)/g, "").match(BANNED);
      if (m) hits.push(`${relative(".", f)}:${n}: "${m[0]}" — ${l.trim().slice(0, 120)}`);
    }
  }
  return hits;
}

if (process.argv.includes("--self-test")) {
  const { mkdtempSync, writeFileSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const d = mkdtempSync(join(tmpdir(), "vocab-"));
  writeFileSync(join(d, "a.tsx"), "export const x = <p>Connect your wallet</p>;\n");
  writeFileSync(join(d, "b.tsx"), "export const y = <p>Connect your bank account</p>;\n");
  const hits = scan([join(d, "a.tsx"), join(d, "b.tsx")]);
  if (hits.length !== 1) {
    console.error(`vocabulary self-test FAILED: expected one hit, got ${hits.length}`);
    process.exit(1);
  }
  console.log("vocabulary self-test ok");
  process.exit(0);
}

const files = [
  ...walk("crates", /\.rs$/),
  ...walk("apps", /\.(ts|tsx)$/),
  ...walk("packages", /\.(ts|tsx)$/),
];
const hits = scan(files);
if (hits.length) {
  for (const h of hits) console.error(h);
  console.error(
    `vocabulary: ${hits.length} banned word(s) on a public surface (docs/01 §5); add "vocab-ok <reason>" only where a word is named on purpose`,
  );
  process.exit(1);
}
console.log(`vocabulary: ${files.length} files clean`);
