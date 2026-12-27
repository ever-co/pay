// SPDX-License-Identifier: Apache-2.0
/**
 * The client ticker of doc 04 §9, in exact integer arithmetic (`bigint`, never a float):
 *
 * ```
 * t           = min(client_now + skew, stops_at)
 * earned_nano = settled × 10⁹ + residue_nano + floor(num × max(0, t − settled_through) / den)
 * display     = floor(earned_nano / 10⁹) minor units, labelled "earned"     // rounds down
 * ```
 *
 * `settled` and `residue_nano` are the flow's exact accrual through `settled_through`, so accrual
 * is added only from that instant. Clamping to `stops_at` means a page whose stream is down never
 * ticks past money the engine will not book; rounding down means the screen never shows a cent
 * the ledger has not earned. Nothing ticks unless `state` is `accruing`.
 */

import { decimalToMinor, instantToNs } from "@ever-pay/api-client";
import type { Sync } from "@ever-pay/api-client/types";

const NANO = 1_000_000_000n;

/** A sync parsed once into integers, with the skew measured when it arrived. */
export interface PreparedSync {
  readonly sync: Sync;
  readonly flow: string;
  readonly currency: string;
  readonly accruing: boolean;
  /** `settled × 10⁹ + residue_nano`. */
  readonly baseNano: bigint;
  readonly num: bigint;
  readonly den: bigint;
  readonly settledThroughNs: bigint;
  readonly stopsAtNs: bigint | null;
  readonly serverNowNs: bigint;
  /** `server_now − client_receive_time`, applied once (doc 04 §9). */
  readonly skewNs: bigint;
}

/** Parses a sync. `receivedAtNs` is the client clock when it arrived; omit to assume no skew. */
export function prepareSync(sync: Sync, receivedAtNs?: bigint): PreparedSync {
  const residue = BigInt(sync.residue_nano);
  if (residue < 0n || residue >= NANO)
    throw new RangeError(`residue_nano out of range: ${residue}`);
  const num = BigInt(sync.rate.num);
  const den = BigInt(sync.rate.den);
  if (den <= 0n || num < 0n) throw new RangeError("rate must be a non-negative fraction");
  const settledMinor = decimalToMinor(sync.settled, sync.currency);
  const serverNowNs = instantToNs(sync.server_now);
  return {
    sync,
    flow: sync.flow,
    currency: sync.currency,
    accruing: sync.state === "accruing",
    baseNano: settledMinor * NANO + residue,
    num,
    den,
    settledThroughNs: instantToNs(sync.settled_through),
    stopsAtNs: sync.stops_at === null ? null : instantToNs(sync.stops_at),
    serverNowNs,
    skewNs: receivedAtNs === undefined ? 0n : serverNowNs - receivedAtNs,
  };
}

/**
 * Exact earned nanominor at `clientNowNs` (client clock). `skewNs` overrides the skew measured
 * at receipt (the shared vectors pass it explicitly).
 */
export function earnedNano(
  sync: Sync | PreparedSync,
  clientNowNs: bigint,
  skewNs?: bigint,
): bigint {
  const p = "baseNano" in sync ? sync : prepareSync(sync);
  if (!p.accruing) return p.baseNano;
  let t = clientNowNs + (skewNs ?? p.skewNs);
  if (p.stopsAtNs !== null && t > p.stopsAtNs) t = p.stopsAtNs;
  const elapsed = t - p.settledThroughNs;
  if (elapsed <= 0n) return p.baseNano;
  // Non-negative operands: bigint division truncates, which is the floor.
  return p.baseNano + (p.num * elapsed) / p.den;
}

/** The displayed number: floor to minor units (never rounds up). */
export function displayMinor(earned: bigint): bigint {
  return earned >= 0n ? earned / NANO : -((-earned + NANO - 1n) / NANO);
}

/** The sub-minor residue in nanominor (`0.67¢` beside `$29.06` when that helps, doc 04 §3.2). */
export function residueNano(earned: bigint): bigint {
  return earned - displayMinor(earned) * NANO;
}

/** The instant (client clock, ns) at which the ticker stops on its own, if it does. */
export function stopsAtClient(p: PreparedSync): bigint | null {
  return p.stopsAtNs === null ? null : p.stopsAtNs - p.skewNs;
}

/**
 * Nanoseconds until the displayed number next changes, or `null` when it never will on its own.
 * Lets a host schedule its next paint instead of polling every frame.
 */
export function nextChangeInNs(p: PreparedSync, clientNowNs: bigint): bigint | null {
  if (!p.accruing || p.num === 0n) return null;
  const now = earnedNano(p, clientNowNs);
  const stop = stopsAtClient(p);
  if (stop !== null && clientNowNs >= stop) return null;
  const target = (displayMinor(now) + 1n) * NANO; // the next whole minor unit
  const t0 = p.settledThroughNs - p.skewNs; // client instant where accrual starts
  // smallest elapsed e with base + floor(num·e/den) ≥ target  ⇔  num·e ≥ (target − base)·den
  const need = target - p.baseNano;
  const e = (need * p.den + p.num - 1n) / p.num;
  const at = t0 + e;
  if (stop !== null && at > stop) return null;
  return at > clientNowNs ? at - clientNowNs : 1n;
}
