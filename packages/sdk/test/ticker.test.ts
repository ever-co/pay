// SPDX-License-Identifier: Apache-2.0
// The ticker against the 1,000 shared vectors the Rust engine writes (`ever-pay-server vectors`).
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  decimalToMinor,
  earnedAmount,
  earnedMinor,
  earnedNano,
  minorToDecimal,
  parseInstantNs,
  toNs,
} from "../src/ticker.ts";
import type { Sync } from "../src/types.ts";

interface Vector {
  label: string;
  client_now: string;
  skew_ns: string;
  sync: Sync;
  expected_earned_nano: string;
  expected_display_minor: string;
}

const vectors: Vector[] = JSON.parse(
  readFileSync(
    fileURLToPath(new URL("../../../contracts/vectors/ticker.json", import.meta.url)),
    "utf8",
  ),
);

describe("ticker vectors (contracts/vectors/ticker.json)", () => {
  it("has the 1,000 vectors", () => {
    expect(vectors.length).toBe(1000);
  });

  it("matches the engine exactly on every vector", () => {
    const failures: string[] = [];
    for (const [i, v] of vectors.entries()) {
      const got = earnedNano(v.sync, v.client_now, BigInt(v.skew_ns));
      const minor = earnedMinor(v.sync, v.client_now, BigInt(v.skew_ns));
      if (
        got.toString() !== v.expected_earned_nano ||
        minor.toString() !== v.expected_display_minor
      ) {
        failures.push(
          `#${i} ${v.label}: got ${got}/${minor}, want ${v.expected_earned_nano}/${v.expected_display_minor}`,
        );
      }
    }
    expect(failures).toEqual([]);
  });

  it("covers the worked example of doc 04 §9", () => {
    const [atSettled, sixty, clamped] = vectors;
    expect(atSettled?.label).toBe("at settled_through");
    expect(earnedAmount(atSettled!.sync, atSettled!.client_now)).toBe("29.06");
    expect(earnedAmount(sixty!.sync, sixty!.client_now)).toBe("31.06");
    expect(earnedAmount(clamped!.sync, clamped!.client_now)).toBe("245.36");
  });

  it("never exceeds stops_at and never ticks a paused sync", () => {
    const v = vectors[0]!;
    const atStop = earnedNano(v.sync, v.sync.stops_at!);
    expect(earnedNano(v.sync, "2030-01-01T00:00:00Z")).toBe(atStop);
    const paused = { ...v.sync, state: "paused" as const };
    expect(earnedNano(paused, "2030-01-01T00:00:00Z")).toBe(
      decimalToMinor("29.06", "USD") * 1_000_000_000n + 666_666_666n,
    );
  });
});

describe("instants and decimals", () => {
  it("parses nanoseconds exactly", () => {
    expect(parseInstantNs("1970-01-01T00:00:00.000000001Z")).toBe(1n);
    expect(parseInstantNs("2026-10-31T14:00:00Z")).toBe(toNs(new Date("2026-10-31T14:00:00Z")));
    expect(parseInstantNs("2026-10-31T16:00:00.5+02:00")).toBe(
      parseInstantNs("2026-10-31T14:00:00.500Z"),
    );
  });

  it("converts decimals exactly per currency", () => {
    expect(decimalToMinor("29.06", "USD")).toBe(2906n);
    expect(decimalToMinor("29", "USD")).toBe(2900n);
    expect(decimalToMinor("1500", "JPY")).toBe(1500n);
    expect(() => decimalToMinor("1.234", "USD")).toThrow();
    expect(minorToDecimal(5n, "USD")).toBe("0.05");
    expect(minorToDecimal(1500n, "JPY")).toBe("1500");
    expect(minorToDecimal(-1234n, "USD")).toBe("-12.34");
  });
});
