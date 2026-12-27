#!/usr/bin/env node
// SPDX-License-Identifier: Apache-2.0
// Generate docs/pipes.md from the notes catalogue in crates/contracts/pipe/src/lib.rs —
// `builtin_shapes()` (every funding shape and its note), `check()` (one note per setting value) and
// `Flag::{name, obligation}` (the deployment flags). The page is committed; this script rewrites it.
//
//   node scripts/gen-pipes.mjs            write docs/pipes.md
//   node scripts/gen-pipes.mjs --check    exit 1 when docs/pipes.md is stale
//   node scripts/gen-pipes.mjs --cargo    also cross-check the shape notes against
//                                         `cargo run -p ever-pay-server -- pipes notes`

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..", "..");
const src = readFileSync(join(root, "crates", "contracts", "pipe", "src", "lib.rs"), "utf8");
const out = join(here, "..", "docs", "pipes.md");

const STR = String.raw`"((?:[^"\\]|\\.)*)"`;
const unquote = (s) => JSON.parse(`"${s}"`);

function between(start, end) {
  const i = src.indexOf(start);
  if (i < 0) throw new Error(`gen-pipes: cannot find \`${start}\` in the pipe contract`);
  const j = src.indexOf(end, i + start.length);
  return src.slice(i, j < 0 ? undefined : j);
}

const version = new RegExp(`NOTES_VERSION: &str = ${STR}`).exec(src)?.[1] ?? "unknown";

// flags: names and obligations
const names = {};
for (const m of between("pub const fn name(self)", "pub const fn obligation").matchAll(
  new RegExp(String.raw`Self::(\w+) => \{?\s*${STR}`, "g"),
)) {
  names[m[1]] = unquote(m[2]);
}
const flags = [];
for (const m of between("pub const fn obligation(self)", "pub fn parse").matchAll(
  new RegExp(String.raw`Self::(\w+) => \{?\s*${STR}`, "g"),
)) {
  flags.push({ name: names[m[1]] ?? m[1], obligation: unquote(m[2]) });
}
const flagName = (variant) => names[variant] ?? variant;

// shapes
const shapes = [];
const shapesSrc = between("pub fn builtin_shapes()", "/// The settings of a pipe");
for (const m of shapesSrc.matchAll(
  new RegExp(String.raw`direct\(\s*${STR},\s*${STR},\s*vec!\[([^\]]*)\],\s*${STR},?\s*\)`, "g"),
)) {
  shapes.push({
    id: m[1],
    class: "direct",
    rail: m[2],
    modes: [...m[3].matchAll(/FundingMode::(\w+)/g)].map((x) => x[1].toLowerCase()),
    flags: [],
    implemented: true,
    note: unquote(m[4]),
  });
}
for (const m of shapesSrc.matchAll(
  new RegExp(String.raw`balance\(\s*${STR},\s*${STR},\s*vec!\[([^\]]*)\],\s*${STR},?\s*\)`, "g"),
)) {
  shapes.push({
    id: m[1],
    class: "balance",
    rail: m[2],
    modes: ["prefund", "arrears", "manual"],
    flags: [...m[3].matchAll(/Flag::(\w+)/g)].map((x) => flagName(x[1])),
    implemented: false,
    note: unquote(m[4]),
  });
}

// setting notes
const checkSrc = between("pub fn check(", "/// Refuse a pipe whose flags are off");
const settings = new Map();
const add = (setting, value, text, fl) => {
  if (!settings.has(setting)) settings.set(setting, []);
  settings.get(setting).push({ value, text, flags: fl });
};
for (const m of checkSrc.matchAll(
  new RegExp(String.raw`note\(\s*${STR},\s*${STR},\s*${STR},\s*&\[([^\]]*)\],?\s*\)`, "g"),
)) {
  add(
    m[1],
    m[2],
    unquote(m[3]),
    [...m[4].matchAll(/Flag::(\w+)/g)].map((x) => flagName(x[1])),
  );
}
for (const m of checkSrc.matchAll(
  new RegExp(String.raw`FundingMode::(\w+) => \{?\s*${STR}`, "g"),
)) {
  add("funding_modes", m[1].toLowerCase(), unquote(m[2]), []);
}
const refusals = [
  ...checkSrc.matchAll(new RegExp(String.raw`EverPayError::invalid\(\s*${STR},\s*${STR}`, "g")),
]
  .map((m) => ({ param: m[1], text: unquote(m[2]) }))
  .filter((r) => !r.text.includes("{"));

if (shapes.length < 2 || settings.size < 5 || flags.length < 5) {
  throw new Error(
    `gen-pipes: the catalogue did not parse (shapes ${shapes.length}, settings ${settings.size}, flags ${flags.length}); update the patterns`,
  );
}

// What a deployment of this build can use: the registry marks a shape usable only when an active
// rail plugin carries it (`GET /v1/meta` → shapes[].implemented). The MVP activates the Stripe and
// fake rails; `polar_usage` and the balance shapes are not available yet.
const availability = (s) =>
  s.class === "balance"
    ? "not available yet"
    : s.rail === "stripe"
      ? "yes (the default pipe)"
      : "not available yet";

const ORDER = [
  "funding_shape",
  "holding_level",
  "funding_modes",
  "rail_cost_payer",
  "payout_control",
  "fx_point",
  "release_policy",
];
const esc = (s) => s.replace(/\|/g, "\\|");
const lines = [];
const w = (s = "") => lines.push(s);
w("---");
w("title: Pipes");
w(
  "description: Every funding shape and every pipe setting with its plain-English compliance note, and the deployment flags — generated from the notes catalogue.",
);
w("---");
w();
w(
  "<!-- Generated by apps/docs/scripts/gen-pipes.mjs from crates/contracts/pipe/src/lib.rs. Do not edit by hand. -->",
);
w();
w("# Pipes");
w();
w(
  "A **pipe** is the configured path a flow's money runs through: the funding shape, the rails, who",
);
w("holds money, who pays the provider's fee, who releases payouts. Every setting carries a");
w(
  "plain-English **compliance note**, returned by `GET /v1/pipes/{id}/compliance_notes` and shown here;",
);
w(
  "a pipe whose settings need a deployment flag that is off is refused with `409 pipe_requires_flag`.",
);
w(
  "The default pipe, and the only one available today, is `stripe_direct` on holding level `party`.",
);
w();
w(`Notes catalogue version \`${version}\`.`);
w();
w("## Funding shapes");
w();
w("| Shape | Class | Rail | Funding modes | Flags required | Available |");
w("|---|---|---|---|---|---|");
for (const s of shapes) {
  w(
    `| \`${s.id}\` | ${s.class} | \`${s.rail}\` | ${s.modes.map((m) => `\`${m}\``).join(", ")} | ${s.flags.length ? s.flags.map((f) => `\`${f}\``).join(", ") : "none"} | ${availability(s)} |`,
  );
}
w();
for (const s of shapes) {
  w(`### \`${s.id}\``);
  w();
  w(s.note);
  w();
}
w("## Settings and their notes");
w();
const keys = [...settings.keys()].sort(
  (a, b) => (ORDER.indexOf(a) + 1 || 99) - (ORDER.indexOf(b) + 1 || 99),
);
for (const k of keys) {
  if (k === "funding_shape") continue;
  w(`### \`${k}\``);
  w();
  w("| Value | Note | Flags |");
  w("|---|---|---|");
  for (const v of settings.get(k)) {
    w(
      `| \`${v.value}\` | ${esc(v.text)} | ${v.flags.length ? v.flags.map((f) => `\`${f}\``).join(", ") : "none"} |`,
    );
  }
  w();
}
if (refusals.length) {
  w("### Combinations that are refused");
  w();
  for (const r of refusals) w(`- \`${r.param}\`: ${r.text}`);
  w();
}
w("## Deployment flags");
w();
w(
  "Every licence-shaped behaviour is a deployment flag (`EVER_PAY_` + the name), **off by default**.",
);
w(
  "A flag that is on prints the holder at boot; no plan, entitlement or API call turns one on. There",
);
w("is no flag that pays a payee before the payer's money arrived.");
w();
w("| Flag | What turning it on means |");
w("|---|---|");
for (const f of flags) w(`| \`${f.name}\` | ${esc(f.obligation)} |`);
w();
const page = `${lines.join("\n")}\n`;

if (process.argv.includes("--cargo")) {
  const notes = execFileSync("cargo", ["run", "-q", "-p", "ever-pay-server", "--", "pipes", "notes"], {
    cwd: root,
    encoding: "utf8",
  });
  for (const s of shapes) {
    if (!notes.includes(`## ${s.id}\n${s.note}`))
      throw new Error(`gen-pipes: \`${s.id}\` differs from \`ever-pay-server pipes notes\``);
  }
}

if (process.argv.includes("--check")) {
  const current = readFileSync(out, "utf8").replace(/\r\n/g, "\n");
  if (current !== page) {
    process.stderr.write("docs/pipes.md is stale: run `pnpm --filter @ever-pay/docs gen:pipes`\n");
    process.exit(1);
  }
} else {
  writeFileSync(out, page);
  process.stdout.write(
    `wrote ${out}: ${shapes.length} shapes, ${keys.length} settings, ${flags.length} flags\n`,
  );
}
