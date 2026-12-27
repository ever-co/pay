// SPDX-License-Identifier: Apache-2.0
// @vitest-environment node
/**
 * The copy rules, checked on the source: plain English on every surface (docs/01 §5's banned
 * list) and no percentage anywhere a person reads. Scans the user-visible strings (string
 * literals and JSX text) of the dashboard, the admin app, the kit and the widgets. A line that must
 * name a banned word on purpose (an API parameter) carries `vocab-ok`.
 */

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const ROOT = fileURLToPath(new URL("../../../", import.meta.url));
const DIRS = ["apps/dashboard/src", "apps/admin/src", "packages/kit/src", "packages/widgets/src"];
const BANNED =
  /\b(blockchains?|chains?|wallets?|tokens?|gas|on-chain|off-chain|mints?|burns?|smart contracts?|address(es)?|crypto)\b/i;

function files(dir: string): string[] {
  const out: string[] = [];
  let entries: string[] = [];
  try {
    entries = readdirSync(dir);
  } catch {
    return out;
  }
  for (const name of entries) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...files(path));
    else if (/\.(tsx?|js)$/.test(name)) out.push(path);
  }
  return out;
}

/** The parts of a line a person could read: string literals and JSX text. */
function visible(line: string): string[] {
  if (/^\s*(import|export \{|\/\/|\*|\/\*)/.test(line)) return [];
  const parts: string[] = [];
  for (const m of line.matchAll(/"([^"\\]|\\.)*"|'([^'\\]|\\.)*'|`([^`\\]|\\.)*`/g))
    parts.push(m[0]);
  for (const m of line.matchAll(/>([^<>{}]+)</g)) parts.push(m[1] ?? "");
  return parts;
}

const sources = DIRS.flatMap((d) => files(join(ROOT, d)));

describe("copy rules", () => {
  it("finds the sources", () => {
    expect(sources.length).toBeGreaterThan(30);
  });

  it("uses none of the banned words where people read", () => {
    const hits: string[] = [];
    for (const file of sources) {
      readFileSync(file, "utf8")
        .split("\n")
        .forEach((line, i) => {
          if (line.includes("vocab-ok")) return;
          for (const text of visible(line)) {
            // `crypto.randomUUID` and similar identifiers are code, not copy.
            if (BANNED.test(text)) hits.push(`${file.slice(ROOT.length)}:${i + 1}: ${text.trim()}`);
          }
        });
    }
    expect(hits).toEqual([]);
  });

  it("never shows a percentage", () => {
    const hits: string[] = [];
    for (const file of sources) {
      readFileSync(file, "utf8")
        .split("\n")
        .forEach((line, i) => {
          if (line.includes("vocab-ok") || /style=|width|height|class=|scale/.test(line)) return;
          for (const text of visible(line)) {
            if (/\d\s*%|%\s*(fee|of)|percent/i.test(text))
              hits.push(`${file.slice(ROOT.length)}:${i + 1}: ${text.trim()}`);
          }
        });
    }
    expect(hits).toEqual([]);
  });

  it("never promises an unqualified 'what you see, you have'", () => {
    // Comments may name the rule; the strings people read may not make the promise.
    const shown = sources
      .flatMap((f) => readFileSync(f, "utf8").split("\n").flatMap(visible))
      .join("\n")
      .toLowerCase();
    expect(shown).not.toContain("what you see, you have");
    expect(shown).toContain(
      "every second is billed to the payer and lands in your own stripe account",
    );
  });
});
