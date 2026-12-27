// SPDX-License-Identifier: Apache-2.0
import { instantToMs } from "@ever-pay/api-client";
import type { Sync } from "@ever-pay/api-client/types";
import { createRoot, createSignal } from "solid-js";
import { describe, expect, it } from "vitest";
import { prepareSync } from "../src/index";
import { createTicker, syncSource } from "../src/solid";

const worked: Sync = {
  flow: "flow_01JBZ",
  settled: "29.06",
  residue_nano: "666666666",
  rate: { num: "10", den: "3" },
  currency: "USD",
  state: "accruing",
  settled_through: "2026-10-31T14:14:32.000000000Z",
  stops_at: "2026-10-31T16:02:41.000000000Z",
  server_now: "2026-10-31T14:14:32.000000000Z",
};

function harness() {
  let ms = instantToMs(worked.settled_through);
  const frames: (() => void)[] = [];
  const [paused, setPaused] = createSignal(false);
  const [reduced, setReduced] = createSignal(false);
  const [freeze, setFreeze] = createSignal<number | null>(null);
  const source = syncSource(prepareSync(worked));
  const t = createTicker(() => source, {
    now: () => ms,
    paused,
    reducedMotion: reduced,
    freezeAfter: freeze,
    frame: (fn) => {
      frames.push(fn);
      return () => {
        const i = frames.indexOf(fn);
        if (i >= 0) frames.splice(i, 1);
      };
    },
  });
  const step = (dms: number) => {
    ms += dms;
    frames.shift()?.();
  };
  return { t, step, setPaused, setReduced, setFreeze, at: () => ms };
}

describe("createTicker", () => {
  it("ticks, pauses, steps per minute under reduced motion, and freezes when the stream is down", () => {
    // Effects run once the root's synchronous body has returned.
    const h = createRoot((dispose) => ({ ...harness(), dispose }));
    {
      expect(h.t.minor()).toBe(2906n);
      h.step(60_000);
      expect(h.t.minor()).toBe(3106n);

      h.setPaused(true);
      h.step(60_000);
      expect(h.t.minor()).toBe(3106n);
      h.setPaused(false);
      expect(h.t.minor()).toBe(3306n);

      h.setReduced(true);
      h.step(30_000); // 14:16:32 + 30 s = 14:17:02, shown as of 14:17:00
      expect(h.t.minor()).toBe(3399n);
      h.setReduced(false);

      h.setFreeze(h.at());
      const frozen = h.t.minor();
      h.step(600_000);
      expect(h.t.minor()).toBe(frozen);
      h.dispose();
    }
  });
});
