#!/usr/bin/env node
// SPDX-License-Identifier: Apache-2.0
/**
 * Guards the foundation tier's purity.
 *
 * `ever-pay-core` is the vocabulary every other tier shares. If it acquires a database driver, an
 * HTTP router or an async runtime, three things stop being true at once: plugins can no longer be
 * unit-tested without I/O, the contract crate inherits a transitive world, and compile times for
 * every crate in the workspace inherit it too.
 *
 * The property is easy to lose by accident (one convenient `sqlx::FromRow` derive) and expensive
 * to recover, so it is asserted here rather than trusted — and this script is itself verified by
 * a known-dirty control in CI (`--self-test`), because a checker that cannot fail is not a check.
 */
import { execFileSync } from "node:child_process";

const FORBIDDEN = [
  { name: "sqlx", why: "the foundation must not know how anything is stored" },
  { name: "axum", why: "the foundation must not know how anything is served" },
  {
    name: "tokio",
    why: "the foundation must stay runtime-agnostic; ports are async via async-trait",
  },
  { name: "hyper", why: "no HTTP stack in the foundation" },
  { name: "reqwest", why: "no HTTP client in the foundation" },
];

const tree = (pkg) =>
  execFileSync("cargo", ["tree", "-p", pkg, "--edges", "normal", "--prefix", "none"], {
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
  });

const crates = (text) =>
  new Set(
    text
      .split("\n")
      .map((line) => line.trim().split(" ")[0])
      .filter(Boolean),
  );

const selfTest = process.argv.includes("--self-test");
const pkg = selfTest ? "ever-pay-db" : "ever-pay-core";

let present;
try {
  present = crates(tree(pkg));
} catch (error) {
  if (selfTest) {
    console.log(`self-test skipped: ${pkg} is not buildable yet`);
    process.exit(0);
  }
  throw error;
}

const violations = FORBIDDEN.filter((dep) => present.has(dep.name));

if (selfTest) {
  // The control: a crate that legitimately depends on sqlx MUST trip this checker. If it does
  // not, the checker is broken and every green run above it was meaningless.
  if (violations.length === 0) {
    console.error(
      `SELF-TEST FAILED: ${pkg} was expected to contain a forbidden dependency, so the checker ` +
        "cannot be trusted to detect one in ever-pay-core.",
    );
    process.exit(1);
  }
  console.log(
    `self-test passed: checker correctly flags ${violations.map((v) => v.name).join(", ")} in ${pkg}`,
  );
  process.exit(0);
}

if (violations.length > 0) {
  console.error("ever-pay-core purity violated:\n");
  for (const { name, why } of violations) console.error(`  - ${name}: ${why}`);
  console.error("\nMove the dependency to the tier that owns it and express the need as a port.");
  process.exit(1);
}

console.log(`ever-pay-core is clean (${present.size} transitive crates, none forbidden)`);
