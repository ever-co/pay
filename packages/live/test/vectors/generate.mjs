// SPDX-License-Identifier: Apache-2.0
// Generates `ticker.json`: the frontend's own ticker vectors, in the format of the shared file the
// Rust engine will write to `contracts/vectors/ticker.json`:
//
//   [{ "sync": <Sync>, "client_now": "<rfc3339 ns>", "skew_ns": "<int>",
//      "expected_earned_nano": "<int>", "expected_display_minor": "<int>" }, …]
//
// The expectation is computed here by an implementation written separately from src/ticker.ts
// (plain JS, its own parsing), so the test compares two codings of doc 04 §9:
//   t = min(client_now + skew, stops_at)
//   earned_nano = settled × 10⁹ + residue + floor(num × max(0, t − settled_through) / den)
//   display = floor(earned_nano / 10⁹)
// Run: pnpm --filter @ever-pay/live vectors

import { writeFileSync } from "node:fs";

const NANO = 1_000_000_000n;
const EXP = { USD: 2, EUR: 2, GBP: 2, JPY: 0, KWD: 3 };

function parseNs(s) {
  const m = /^(.*?)(?:\.(\d{1,9}))?Z$/.exec(s);
  if (!m) throw new Error(`bad instant ${s}`);
  return BigInt(Date.parse(`${m[1]}Z`)) * 1_000_000n + BigInt((m[2] ?? "").padEnd(9, "0"));
}

function printNs(ns) {
  const sec = ns / NANO;
  const frac = ns % NANO;
  return `${new Date(Number(sec) * 1000).toISOString().slice(0, 19)}.${frac.toString().padStart(9, "0")}Z`;
}

function minorOf(settled, currency) {
  const exp = EXP[currency];
  const [w, f = ""] = settled.split(".");
  return BigInt(w) * 10n ** BigInt(exp) + (exp ? BigInt(f.padEnd(exp, "0")) : 0n);
}

function decimalOf(minor, currency) {
  const exp = EXP[currency];
  if (exp === 0) return minor.toString();
  const p = 10n ** BigInt(exp);
  return `${minor / p}.${(minor % p).toString().padStart(exp, "0")}`;
}

function expect(sync, clientNow, skew) {
  const base = minorOf(sync.settled, sync.currency) * NANO + BigInt(sync.residue_nano);
  if (sync.state !== "accruing") return base;
  let t = parseNs(clientNow) + BigInt(skew);
  if (sync.stops_at !== null) {
    const stop = parseNs(sync.stops_at);
    if (stop < t) t = stop;
  }
  const d = t - parseNs(sync.settled_through);
  const add = d > 0n ? (BigInt(sync.rate.num) * d) / BigInt(sync.rate.den) : 0n;
  return base + add;
}

function vector(name, sync, clientNow, skew = 0n) {
  const earned = expect(sync, clientNow, skew);
  return {
    name,
    sync,
    client_now: clientNow,
    skew_ns: skew.toString(),
    expected_earned_nano: earned.toString(),
    expected_display_minor: (earned / NANO).toString(),
  };
}

// ── doc 04 §9's worked example ──────────────────────────────────────────────────────────────
const worked = {
  flow: "flow_01JBZWORKEDEXAMPLE0000000",
  settled: "29.06",
  residue_nano: "666666666",
  rate: { num: "10", den: "3" },
  currency: "USD",
  state: "accruing",
  settled_through: "2026-10-31T14:14:32.000000000Z",
  stops_at: "2026-10-31T16:02:41.000000000Z",
  server_now: "2026-10-31T14:14:32.004000000Z",
};
const at = (offsetNs) => printNs(parseNs(worked.settled_through) + offsetNs);
const vectors = [
  vector("worked: at settled_through shows $29.06", worked, at(0n)),
  vector("worked: sixty seconds later shows $31.06", worked, at(60n * NANO)),
  vector("worked: at stops_at shows $245.36", worked, worked.stops_at),
  vector("worked: an hour past stops_at stays $245.36", worked, at(6489n * NANO + 3600n * NANO)),
  vector(
    "worked: a client 5 s slow, skew +5 s, sixty seconds on",
    worked,
    at(55n * NANO),
    5n * NANO,
  ),
  vector("worked: client clock before settled_through adds nothing", worked, at(-30n * NANO)),
  vector("worked: one nanosecond before the next cent", worked, at(100_000_000n)),
  vector(
    "worked: paused shows the settled amount only",
    { ...worked, state: "paused" },
    at(600n * NANO),
  ),
  vector("worked: closed never ticks", { ...worked, state: "closed" }, at(600n * NANO)),
  vector("worked: no stops_at, ten hours on", { ...worked, stops_at: null }, at(36_000n * NANO)),
];
const checks = [
  [0, "2906666666666", "2906"],
  [1, "3106666666666", "3106"],
  [2, "24536666666666", "24536"],
  [3, "24536666666666", "24536"],
  [4, "3106666666666", "3106"],
];
for (const [i, earned, display] of checks) {
  if (vectors[i].expected_earned_nano !== earned || vectors[i].expected_display_minor !== display) {
    throw new Error(`worked example ${i} disagrees with doc 04 §9`);
  }
}

// ── edge cases ──────────────────────────────────────────────────────────────────────────────
vectors.push(
  vector(
    "$45/h is 5/4 nanominor per ns: one ns adds one nanominor",
    { ...worked, settled: "0.00", residue_nano: "0", rate: { num: "5", den: "4" }, stops_at: null },
    at(1n),
  ),
  vector(
    "residue 999 999 999 rolls into the next cent after one more nanominor",
    {
      ...worked,
      settled: "10.00",
      residue_nano: "999999999",
      rate: { num: "1", den: "1" },
      stops_at: null,
    },
    at(1n),
  ),
  vector(
    "JPY has no minor digits",
    {
      ...worked,
      currency: "JPY",
      settled: "1200",
      residue_nano: "5",
      rate: { num: "1", den: "36" },
      stops_at: null,
    },
    at(3600n * NANO),
  ),
  vector(
    "KWD has three minor digits",
    {
      ...worked,
      currency: "KWD",
      settled: "12.345",
      residue_nano: "0",
      rate: { num: "7", den: "9" },
      stops_at: null,
    },
    at(90n * NANO),
  ),
  vector(
    "a large flow: $10 000 per second for 30 days",
    {
      ...worked,
      settled: "9999999.99",
      residue_nano: "1",
      rate: { num: "1000000", den: "1" },
      stops_at: null,
    },
    at(30n * 86_400n * NANO),
  ),
  vector(
    "stops_at equal to settled_through: nothing to add",
    { ...worked, stops_at: worked.settled_through },
    at(3600n * NANO),
  ),
  vector("zero rate never moves", { ...worked, rate: { num: "0", den: "1" } }, at(3600n * NANO)),
);

// ── seeded random vectors, mid-flow syncs and stops inside the horizon ──────────────────────
// A fixed seed, so the generated vectors are the same on every run.
let seed = 1_592_639_756;
const rand = () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const int = (n) => BigInt(Math.floor(rand() * n));
const T0 = parseNs("2026-11-01T00:00:00.000000000Z");
const gcd = (a, b) => (b === 0n ? a : gcd(b, a % b));
for (let i = 0; i < 60; i++) {
  const currency = ["USD", "USD", "USD", "EUR", "JPY", "KWD"][Number(int(6))];
  const exp = BigInt(EXP[currency]);
  const perHourMinor = 1n + int(50_000); // up to 500.00 an hour in two-digit currencies
  const g = gcd(perHourMinor, 3600n);
  const through = T0 + int(86_400) * NANO + int(1_000_000_000);
  const settledMinor = int(10_000_000);
  const stopKind = Number(int(3));
  const horizon = int(3 * 86_400) * NANO + int(1_000_000_000);
  const stops = stopKind === 0 ? null : through + (stopKind === 1 ? horizon / 2n : horizon * 2n);
  const sync = {
    flow: `flow_01JVECTOR${String(i).padStart(17, "0")}`,
    settled: decimalOf(settledMinor, currency),
    residue_nano: int(1_000_000_000).toString(),
    rate: { num: (perHourMinor / g).toString(), den: (3600n / g).toString() },
    currency,
    state: rand() < 0.85 ? "accruing" : "paused",
    settled_through: printNs(through),
    stops_at: stops === null ? null : printNs(stops),
    server_now: printNs(through + int(120) * NANO),
  };
  const skew = int(10_000_000_000) - 5_000_000_000n;
  vectors.push(
    vector(`random ${i} (${currency}, 10^${exp})`, sync, printNs(through + horizon), skew),
  );
}

const out = new URL("./ticker.json", import.meta.url);
writeFileSync(out, `${JSON.stringify(vectors, null, 2)}\n`);
console.log(`wrote ${vectors.length} vectors to ${out.pathname}`);
