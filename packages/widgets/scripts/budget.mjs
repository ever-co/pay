// SPDX-License-Identifier: Apache-2.0
// Byte budgets (spec 006 US5: the ticker ≤ 12 KB gzipped). Fails the build when one is exceeded.
import { readdirSync, readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";

const BUDGETS = { "ticker.js": 12 * 1024 };
const dir = new URL("../dist/", import.meta.url);
let failed = false;
for (const file of readdirSync(dir)
  .filter((f) => f.endsWith(".js"))
  .sort()) {
  const raw = readFileSync(new URL(file, dir));
  const gz = gzipSync(raw, { level: 9 }).length;
  const budget = BUDGETS[file];
  const over = budget !== undefined && gz > budget;
  if (over) failed = true;
  const note =
    budget === undefined
      ? ""
      : ` (budget ${(budget / 1024).toFixed(1)} KB${over ? " — OVER" : ""})`;
  console.log(
    `${file.padEnd(16)} ${(raw.length / 1024).toFixed(1).padStart(6)} KB raw  ${(gz / 1024).toFixed(1).padStart(5)} KB gzip${note}`,
  );
}
if (failed) {
  console.error("A widget is over its byte budget.");
  process.exit(1);
}
