// SPDX-License-Identifier: Apache-2.0
/**
 * A payee's total **earned** across flows, ticking: the balance's `earned` (already floored to
 * minor units by the server) plus the exact accrual each running flow adds after its anchor sync.
 *
 * ```
 * total(t) = earned.minor × 10⁹ + Σᵢ ( earned_nanoᵢ(latest syncᵢ, t) − earned_nanoᵢ(anchor syncᵢ, server_nowᵢ) )
 * ```
 *
 * Starting from a floored base and adding only exact accrual can lag the engine by under one
 * minor unit, never lead it. A sync for a flow the snapshot did not include returns `false` from
 * {@link EarnedTotal.update}: the caller re-reads the balance and builds a new total.
 */

import { moneyMinor } from "@ever-pay/api-client";
import type { Money, Sync } from "@ever-pay/api-client/types";
import { earnedNano, type PreparedSync, prepareSync } from "./ticker";

const NANO = 1_000_000_000n;

interface Leg {
  anchorNano: bigint;
  latest: PreparedSync;
}

export class EarnedTotal {
  private readonly baseNano: bigint;
  private readonly legs = new Map<string, Leg>();
  readonly currency: string;

  constructor(earned: Money, syncs: (Sync | PreparedSync)[], receivedAtNs?: bigint) {
    this.currency = earned.currency;
    this.baseNano = moneyMinor(earned) * NANO;
    for (const s of syncs) {
      const p = "baseNano" in s ? s : prepareSync(s, receivedAtNs);
      // The anchor is the flow's accrual at the server instant the snapshot was taken.
      this.legs.set(p.flow, { anchorNano: earnedNano(p, p.serverNowNs, 0n), latest: p });
    }
  }

  /** Takes a newer sync for a flow. `false` when the flow is not part of this total. */
  update(sync: PreparedSync): boolean {
    const leg = this.legs.get(sync.flow);
    if (!leg) return false;
    if (sync.serverNowNs >= leg.latest.serverNowNs) leg.latest = sync;
    return true;
  }

  /** Whether any leg is still accruing. */
  get ticking(): boolean {
    for (const leg of this.legs.values()) if (leg.latest.accruing) return true;
    return false;
  }

  /** Exact nanominor at `clientNowNs`. Never below the base. */
  earnedNano(clientNowNs: bigint): bigint {
    let total = this.baseNano;
    for (const leg of this.legs.values()) {
      const delta = earnedNano(leg.latest, clientNowNs) - leg.anchorNano;
      if (delta > 0n) total += delta;
    }
    return total;
  }

  flows(): string[] {
    return [...this.legs.keys()];
  }
}
