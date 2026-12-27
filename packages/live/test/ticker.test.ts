// SPDX-License-Identifier: Apache-2.0
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { instantToNs, nsToInstant } from "@ever-pay/api-client";
import type { Sync } from "@ever-pay/api-client/types";
import { describe, expect, it } from "vitest";
import {
  displayMinor,
  EarnedTotal,
  earnedNano,
  nextChangeInNs,
  prepareSync,
  residueNano,
} from "../src/index";

interface Vector {
  /** The engine's file says `label`; the frontend's own says `name`. */
  label?: string;
  name?: string;
  sync: Sync;
  client_now: string;
  skew_ns: string;
  expected_earned_nano: string;
  expected_display_minor: string;
}

const load = (path: string): Vector[] => JSON.parse(readFileSync(path, "utf8")) as Vector[];

// The shared vectors the Rust engine generates (`contracts/vectors/ticker.json`): the reference.
const SHARED = fileURLToPath(new URL("../../../contracts/vectors/ticker.json", import.meta.url));
// The frontend's own extra edge cases (JPY/KWD, skew, paused, zero rate), in the same format.
const OWN = fileURLToPath(new URL("./vectors/ticker.json", import.meta.url));

function check(vectors: Vector[]) {
  for (const v of vectors) {
    const what = v.label ?? v.name;
    const earned = earnedNano(v.sync, instantToNs(v.client_now), BigInt(v.skew_ns));
    expect(earned.toString(), what).toBe(v.expected_earned_nano);
    expect(displayMinor(earned).toString(), what).toBe(v.expected_display_minor);
    // Never ahead of the engine: clamped to stops_at, rounded down.
    if (v.sync.stops_at !== null && v.sync.state === "accruing") {
      const atStop = earnedNano(v.sync, instantToNs(v.sync.stops_at), 0n);
      expect(earned <= atStop, `${what} exceeds stops_at`).toBe(true);
    }
    expect(displayMinor(earned) * 1_000_000_000n <= earned).toBe(true);
  }
}

describe("ticker (doc 04 §9)", () => {
  it("matches the engine's 1 000 shared vectors (contracts/vectors/ticker.json)", () => {
    expect(existsSync(SHARED), "contracts/vectors/ticker.json is missing").toBe(true);
    const vectors = load(SHARED);
    expect(vectors.length).toBeGreaterThanOrEqual(1000);
    // The first three are doc 04 §9's worked example: $29.06 → $31.06 → clamp at $245.36.
    expect(vectors.slice(0, 3).map((v) => v.expected_display_minor)).toEqual([
      "2906",
      "3106",
      "24536",
    ]);
    check(vectors);
  });

  it("matches the frontend's own edge-case vectors", () => {
    const vectors = load(OWN);
    expect(vectors.length).toBeGreaterThanOrEqual(70);
    check(vectors);
  });

  const worked: Sync = {
    flow: "flow_01JBZ",
    settled: "29.06",
    residue_nano: "666666666",
    rate: { num: "10", den: "3" },
    currency: "USD",
    state: "accruing",
    settled_through: "2026-10-31T14:14:32.000000000Z",
    stops_at: "2026-10-31T16:02:41.000000000Z",
    server_now: "2026-10-31T14:14:32.004000000Z",
  };
  const through = instantToNs(worked.settled_through);
  const S = 1_000_000_000n;

  it("shows $29.06, then $31.06 a minute later, and stops at $245.36", () => {
    expect(displayMinor(earnedNano(worked, through, 0n))).toBe(2906n);
    expect(residueNano(earnedNano(worked, through, 0n))).toBe(666_666_666n);
    expect(earnedNano(worked, through + 60n * S, 0n)).toBe(3_106_666_666_666n);
    expect(displayMinor(earnedNano(worked, through + 60n * S, 0n))).toBe(3106n);
    const stop = instantToNs(worked.stops_at ?? "");
    expect(earnedNano(worked, stop, 0n)).toBe(24_536_666_666_666n);
    expect(displayMinor(earnedNano(worked, stop + 86_400n * S, 0n))).toBe(24536n);
  });

  it("applies the skew measured at receipt once", () => {
    // Received when the client clock read 4 ms before server_now - 2 s: the client is 2 s slow.
    const received = instantToNs(worked.server_now) - 2n * S;
    const p = prepareSync(worked, received);
    expect(p.skewNs).toBe(2n * S);
    expect(earnedNano(p, through + 58n * S)).toBe(3_106_666_666_666n);
  });

  it("accepts residue as a number and refuses nonsense", () => {
    expect(earnedNano({ ...worked, residue_nano: 666666666 }, through, 0n)).toBe(
      2_906_666_666_666n,
    );
    expect(() => prepareSync({ ...worked, residue_nano: "1000000000" })).toThrow();
    expect(() => prepareSync({ ...worked, rate: { num: "1", den: "0" } })).toThrow();
  });

  it("knows when the shown cent next changes", () => {
    const p = prepareSync(worked);
    // 0.333 333 334 ¢ to go at 10/3 nanominor per ns: 100 000 000.2 ns → the 100 000 001st ns.
    expect(nextChangeInNs(p, through)).toBe(100_000_001n);
    const at = through + (nextChangeInNs(p, through) ?? 0n);
    expect(displayMinor(earnedNano(p, at))).toBe(2907n);
    expect(displayMinor(earnedNano(p, at - 1n))).toBe(2906n);
    expect(nextChangeInNs(p, instantToNs(worked.stops_at ?? ""))).toBeNull();
    expect(nextChangeInNs(prepareSync({ ...worked, state: "paused" }), through)).toBeNull();
  });
});

describe("payee total", () => {
  const S = 1_000_000_000n;
  const now = instantToNs("2026-11-06T15:00:00.000000000Z");
  const sync = (flow: string, settled: string, num: string, den: string): Sync => ({
    flow,
    settled,
    residue_nano: "0",
    rate: { num, den },
    currency: "USD",
    state: "accruing",
    settled_through: nsToInstant(now),
    stops_at: nsToInstant(now + 3600n * S),
    server_now: nsToInstant(now),
  });

  it("adds each running flow's accrual after the snapshot to the floored base", () => {
    const a = sync("flow_a", "100.00", "10", "3"); // $120/h
    const b = sync("flow_b", "50.00", "5", "4"); // $45/h
    const total = new EarnedTotal({ amount: "1150.00", currency: "USD", minor: 115000 }, [a, b]);
    expect(displayMinor(total.earnedNano(now))).toBe(115000n);
    // One minute: $2.00 + $0.75.
    expect(displayMinor(total.earnedNano(now + 60n * S))).toBe(115275n);
    // b pauses at +30 s: its newer sync freezes it.
    const paused = prepareSync({
      ...b,
      settled: "50.37",
      residue_nano: "500000000",
      state: "paused",
      settled_through: nsToInstant(now + 30n * S),
      server_now: nsToInstant(now + 30n * S),
    });
    expect(total.update(paused)).toBe(true);
    expect(displayMinor(total.earnedNano(now + 60n * S))).toBe(115237n);
    expect(total.update(prepareSync(sync("flow_new", "0.00", "1", "1")))).toBe(false);
  });
});
