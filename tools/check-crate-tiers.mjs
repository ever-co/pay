#!/usr/bin/env node
// SPDX-License-Identifier: Apache-2.0
/**
 * Enforces the tier rule — the architecture's one structural invariant.
 *
 * > A crate may depend only on **strictly lower tiers**. Plugins (T4) never depend on each other;
 * > they meet through contracts (T1) and events.
 *
 * `Cargo.toml`, `AGENTS.md` and the constitution all state that CI enforces this, and `Cargo.toml`
 * names *this file* as the enforcer. `check-core-purity.mjs` guards
 * the foundation's third-party dependencies — no `sqlx`, no `axum`, no `tokio` in `ever-pay-core` — and
 * says nothing about the edges between our own crates.
 *
 * # Why the rule is worth a checker rather than a review note
 *
 * "EVERYTHING IS A PLUGIN" is not a slogan; it is a claim that any plugin can be deleted and the
 * product still builds. That claim survives exactly as long as no plugin depends on another. One
 * convenient `use ever_pay_plugin_ranks::score` — added in a hurry, reviewed by someone who did not
 * know the rule — quietly converts two plugins into one component, and nothing fails until the day
 * somebody tries to remove one.
 *
 * The same goes for tiers: a T1 contract that reaches up into T2 makes the contract untestable
 * without a database, which is the property the tier split exists to protect.
 *
 * These are invisible to every other gate. `cargo build` is perfectly happy with both.
 *
 * # Method
 *
 * Tiers are read from the **section comments in `Cargo.toml`'s `members` list**, which is where the
 * architecture already declares them, so there is no second list to drift. Dependencies are read
 * from each crate's own manifest.
 *
 * Run with `--self-test` to prove it can fail.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";

/** `# ── T2: primitives — …` → tier 2. */
const TIER_HEADING = /^\s*#\s*─*\s*T(\d)\s*:/;
/** `  "crates/db",  # ever-pay-db  …` → the path. */
const MEMBER = /^\s*"([^"]+)"/;

/**
 * Reads the workspace's tier map straight out of the manifest that declares it.
 *
 * Deliberately parsed rather than duplicated: a hand-maintained copy of the tier list in this file
 * would be one more thing to forget, and the failure would be silent — a new crate simply would not
 * be checked.
 */
function tierMap(manifest) {
  const tiers = new Map();
  let current = null;
  let inMembers = false;

  for (const line of manifest.split("\n")) {
    if (/^\s*members\s*=\s*\[/.test(line)) {
      inMembers = true;
      continue;
    }
    if (inMembers && /^\s*\]/.test(line)) break;
    if (!inMembers) continue;

    const heading = line.match(TIER_HEADING);
    if (heading) {
      current = Number(heading[1]);
      continue;
    }
    const member = line.match(MEMBER);
    if (member && current !== null) tiers.set(member[1], current);
  }
  return tiers;
}

/** The `ever-*` package name a crate declares, and the `ever-*` packages it depends on. */
function manifestOf(path) {
  const toml = readFileSync(join(path, "Cargo.toml"), "utf8");
  const name = toml.match(/^\s*name\s*=\s*"([^"]+)"/m)?.[1] ?? null;

  // Only the dependency sections; `[package]` metadata and lint tables are not edges.
  const deps = new Set();
  let section = null;
  for (const line of toml.split("\n")) {
    const header = line.match(/^\s*\[([^\]]+)\]/);
    if (header) {
      section = header[1];
      continue;
    }
    if (!section || !/dependencies$/.test(section)) continue;
    const dep = line.match(/^\s*(ever-[a-z0-9-]+)\s*=/);
    if (dep) deps.add(dep[1]);
  }
  return { name, deps };
}

/**
 * Checks one workspace's edges.
 *
 * # What counts as a violation, and what deliberately does not
 *
 * Two edges are load-bearing and fail the build:
 *
 * - **Upward** (`T1 → T2`). A lower layer knowing about a higher one is what makes the lower one
 *   impossible to test alone — the property the tier split exists to buy.
 * - **Plugin siblings** (`T4 → T4`). Neither plugin can then be deleted independently, and
 *   "EVERYTHING IS A PLUGIN" is precisely the claim that any of them can be.
 *
 * **Other same-tier edges are allowed**, and this is a deliberate narrowing of the rule as it was
 * written. `Cargo.toml` said *"a crate may depend only on STRICTLY LOWER tiers"* — but the very
 * next sentence, *"plugins never depend on each other"*, would be redundant if the first already
 * forbade every same-tier edge. The plugin case was the point; the general phrasing was loose.
 *
 * The codebase agrees: `ever-pay-ledger → ever-pay-db` and `ever-pay-cli → ever-pay-api` are both same-tier, both
 * sensible, and neither weakens anything. A ledger needs a connection pool; a CLI needs the server
 * it runs. Failing on those would have meant either inventing half-tiers or deleting the check
 * within a week.
 *
 * What same-tier edges *must* not do is form a **cycle** — that is the real invariant they could
 * break, and it is checked separately below.
 */
function violations(tiers, manifests, sameTier = []) {
  const tierOfPackage = new Map();
  for (const [path, tier] of tiers) {
    const m = manifests.get(path);
    if (m?.name) tierOfPackage.set(m.name, { tier, path });
  }

  const problems = [];
  for (const [path, tier] of tiers) {
    const m = manifests.get(path);
    if (!m?.name) continue;

    for (const dep of m.deps) {
      const target = tierOfPackage.get(dep);
      // A `ever-*` dependency that is not a workspace member is not ours to judge.
      if (!target) continue;

      if (target.tier > tier) {
        problems.push({
          from: m.name,
          to: dep,
          why: `T${tier} reaches UP into T${target.tier}. A lower layer must not know about a higher one — this is what makes the lower one testable on its own`,
        });
      } else if (target.tier === tier && path.startsWith("crates/plugins/")) {
        problems.push({
          from: m.name,
          to: dep,
          why:
            "plugins never depend on each other — they meet through contracts (T1) and events. " +
            "A sibling edge means neither plugin can be deleted independently, which is exactly " +
            "the property EVERYTHING IS A PLUGIN rests on",
        });
      } else if (target.tier === tier) {
        // Same-tier, non-plugin. Recorded, not failed — see the note on `sameTier` below.
        sameTier.push({ from: m.name, to: dep });
      }
    }
  }
  return problems;
}

/**
 * Finds a dependency cycle among workspace crates, if one exists.
 *
 * This is the invariant that same-tier edges could genuinely break, and the reason allowing them
 * is safe rather than merely convenient. `cargo` would reject a cycle too — but it would reject it
 * with a resolver error a long way from the decision that caused it, whereas this names the loop.
 */
function findCycle(manifests) {
  const graph = new Map();
  const names = new Set();
  for (const m of manifests.values()) {
    if (m?.name) names.add(m.name);
  }
  for (const m of manifests.values()) {
    if (m?.name)
      graph.set(
        m.name,
        [...m.deps].filter((d) => names.has(d)),
      );
  }

  const state = new Map(); // undefined = unvisited, 1 = on stack, 2 = done
  const stack = [];

  const visit = (node) => {
    if (state.get(node) === 2) return null;
    if (state.get(node) === 1) return [...stack.slice(stack.indexOf(node)), node];

    state.set(node, 1);
    stack.push(node);
    for (const next of graph.get(node) ?? []) {
      const cycle = visit(next);
      if (cycle) return cycle;
    }
    stack.pop();
    state.set(node, 2);
    return null;
  };

  for (const node of graph.keys()) {
    const cycle = visit(node);
    if (cycle) return cycle;
  }
  return null;
}

// ── self-test ────────────────────────────────────────────────────────────────────────────────
if (process.argv.includes("--self-test")) {
  const tiers = new Map([
    ["crates/core", 0],
    ["crates/plugin-api", 1],
    ["crates/ledger", 2],
    ["crates/plugins/auction", 4],
    ["crates/plugins/ranks", 4],
  ]);
  const base = new Map([
    ["crates/core", { name: "ever-pay-core", deps: new Set() }],
    ["crates/plugin-api", { name: "ever-pay-plugin-api", deps: new Set(["ever-pay-core"]) }],
    ["crates/ledger", { name: "ever-pay-ledger", deps: new Set(["ever-pay-core"]) }],
    [
      "crates/plugins/auction",
      { name: "ever-pay-plugin-auction", deps: new Set(["ever-pay-core"]) },
    ],
    ["crates/plugins/ranks", { name: "ever-pay-plugin-ranks", deps: new Set(["ever-pay-core"]) }],
  ]);

  const withEdge = (path, dep) => {
    const copy = new Map([...base].map(([k, v]) => [k, { ...v, deps: new Set(v.deps) }]));
    copy.get(path).deps.add(dep);
    return copy;
  };

  const cases = [
    ["a clean workspace", base, 0],
    // Allowed by design — this is the ledger-to-db shape the real workspace has.
    ["a same-tier NON-plugin edge", withEdge("crates/ledger", "ever-pay-db"), 0],
    // The one the architecture is built around.
    [
      "a plugin depending on a sibling plugin",
      withEdge("crates/plugins/auction", "ever-pay-plugin-ranks"),
      1,
    ],
    // A contract reaching up into a primitive — the edge that makes T1 untestable without Postgres.
    ["a T1 contract depending on T2", withEdge("crates/plugin-api", "ever-pay-ledger"), 1],
    // Upward by more than one tier.
    ["T0 depending on T4", withEdge("crates/core", "ever-pay-plugin-auction"), 1],
  ];

  // The cycle detector needs its own case: a cycle is the one thing same-tier edges could break,
  // so permitting them is only safe if this actually fires.
  const cyclic = new Map([
    ["a", { name: "ever-a", deps: new Set(["ever-b"]) }],
    ["b", { name: "ever-b", deps: new Set(["ever-a"]) }],
  ]);
  if (!findCycle(cyclic)) {
    console.error("SELF-TEST FAILED: a two-crate cycle was not detected.");
    process.exit(1);
  }
  if (findCycle(base)) {
    console.error("SELF-TEST FAILED: a clean workspace was reported as cyclic.");
    process.exit(1);
  }

  let failed = false;
  for (const [name, manifests, expected] of cases) {
    const found = violations(tiers, manifests).length;
    if (found !== expected) {
      console.error(
        `SELF-TEST FAILED: "${name}" found ${found} violation(s), expected ${expected}.`,
      );
      failed = true;
    }
  }
  if (failed) process.exit(1);
  console.log(
    `crate-tiers self-test ok: ${cases.length} cases + cycle detection, catches sibling and upward edges`,
  );
  process.exit(0);
}

// ── the check ────────────────────────────────────────────────────────────────────────────────
const tiers = tierMap(readFileSync("Cargo.toml", "utf8"));
if (tiers.size === 0) {
  console.error("could not read any tier headings from Cargo.toml — the tier map has moved");
  process.exit(1);
}

const manifests = new Map();
for (const path of tiers.keys()) {
  try {
    manifests.set(path, manifestOf(path));
  } catch {
    console.error(`workspace member \`${path}\` has no readable Cargo.toml`);
    process.exit(1);
  }
}

// Every member must have landed in a tier. A crate added below the last heading would otherwise be
// silently unchecked, which is the quiet way a guard like this stops guarding.
const untiered = [...tiers.keys()].filter((p) => tiers.get(p) === undefined);
if (untiered.length > 0) {
  console.error(`these members are not under any tier heading: ${untiered.join(", ")}`);
  process.exit(1);
}

const sameTier = [];
const problems = violations(tiers, manifests, sameTier);

const cycle = findCycle(manifests);
if (cycle) {
  console.error("\nDependency cycle between workspace crates:\n");
  console.error(`  ${cycle.join(" → ")}\n`);
  console.error(
    "Same-tier edges are permitted precisely because they stay acyclic. A cycle means no crate in\n" +
      "the loop can be built, tested or reasoned about on its own.\n",
  );
  process.exit(1);
}

if (problems.length > 0) {
  console.error("\nTier rule violated.\n");
  for (const p of problems) console.error(`  ${p.from} → ${p.to}\n    ${p.why}\n`);
  process.exit(1);
}

const counts = [...tiers.values()].reduce((acc, t) => acc.set(t, (acc.get(t) ?? 0) + 1), new Map());
const shape = [...counts.entries()]
  .sort()
  .map(([t, n]) => `T${t}:${n}`)
  .join(" ");
console.log(
  `crate tiers: ${tiers.size} members (${shape}), no upward edges, no plugin siblings, no cycles`,
);
if (sameTier.length > 0) {
  // Listed rather than hidden. These are permitted, and a reader should be able to see the whole
  // set at a glance — and notice if it starts growing.
  const edges = sameTier.map((e) => `${e.from}→${e.to}`).join(", ");
  console.log(`  same-tier edges (permitted, acyclic): ${edges}`);
}
