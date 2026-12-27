// SPDX-License-Identifier: Apache-2.0
/**
 * Solid bindings for the ticker: a signal of the displayed **earned** minor units, updated on
 * animation frames only when the shown cent changes, with the guardrails of doc 10 §2.1:
 *
 * - **pause** freezes the number (WCAG 2.2.2) — one control per page suffices;
 * - **prefers-reduced-motion** steps the number once per minute;
 * - **stream down**: the number keeps ticking for one sync interval past the last sync (syncs come
 *   at least once a minute while live), then freezes and the page says "as of …" — it never shows
 *   a stale number as current, and it never passes `stops_at`.
 */

import { msToNs } from "@ever-pay/api-client";
import { type Accessor, createEffect, createSignal, onCleanup, untrack } from "solid-js";
import { displayMinor, earnedNano, type PreparedSync } from "./ticker";
import type { EarnedTotal } from "./total";

const MINUTE_NS = 60_000_000_000n;

/** `prefers-reduced-motion: reduce`, reactive. */
export function createReducedMotion(): Accessor<boolean> {
  const query =
    typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-reduced-motion: reduce)")
      : null;
  const [reduced, setReduced] = createSignal(query?.matches ?? false);
  if (query) {
    const listener = () => setReduced(query.matches);
    query.addEventListener?.("change", listener);
    onCleanup(() => query.removeEventListener?.("change", listener));
  }
  return reduced;
}

export interface TickerSource {
  /** Exact nanominor at a client instant. */
  earnedNano(clientNowNs: bigint): bigint;
  /** Whether anything can still move on its own. */
  readonly ticking: boolean;
}

/** Adapts a single prepared sync to a ticker source. */
export function syncSource(sync: PreparedSync): TickerSource {
  return { earnedNano: (t) => earnedNano(sync, t), ticking: sync.accruing };
}

/** Adapts a payee total. */
export function totalSource(total: EarnedTotal): TickerSource {
  return { earnedNano: (t) => total.earnedNano(t), ticking: total.ticking };
}

export interface TickerOptions {
  /** Freezes the number while true (the page's pause control). */
  paused?: Accessor<boolean>;
  /** Steps once a minute while true (default: follows `prefers-reduced-motion`). */
  reducedMotion?: Accessor<boolean>;
  /**
   * Client wall-clock ms after which the number must not advance (the stream is down: last sync
   * + one interval). `null` = no limit.
   */
  freezeAfter?: Accessor<number | null>;
  /** Wall clock in ms (tests). */
  now?: () => number;
  /** Frame scheduler (tests). Default `requestAnimationFrame`, else a 250 ms timer. */
  frame?: (fn: () => void) => () => void;
}

function defaultFrame(fn: () => void): () => void {
  if (typeof requestAnimationFrame === "function") {
    const id = requestAnimationFrame(fn);
    return () => cancelAnimationFrame(id);
  }
  const id = setTimeout(fn, 250);
  return () => clearTimeout(id);
}

/**
 * The displayed earned amount in minor units for a source, as a signal. The value changes only
 * when the shown minor unit changes, so Solid re-renders at most once per cent.
 */
export function createTicker(
  source: Accessor<TickerSource | null | undefined>,
  options: TickerOptions = {},
): { minor: Accessor<bigint | null>; nano: () => bigint | null } {
  const now = options.now ?? (() => Date.now());
  const frame = options.frame ?? defaultFrame;
  const reduced = options.reducedMotion ?? createReducedMotion();
  const [minor, setMinor] = createSignal<bigint | null>(null, { equals: (a, b) => a === b });

  const effectiveNow = (): bigint => {
    let ms = now();
    const limit = options.freezeAfter?.() ?? null;
    if (limit !== null && ms > limit) ms = limit;
    let ns = msToNs(ms);
    if (reduced()) ns = (ns / MINUTE_NS) * MINUTE_NS;
    return ns;
  };

  const nano = (): bigint | null => {
    const s = source();
    return s ? s.earnedNano(effectiveNow()) : null;
  };

  createEffect(() => {
    const s = source();
    const paused = options.paused?.() ?? false;
    reduced();
    options.freezeAfter?.();
    if (!s) {
      setMinor(null);
      return;
    }
    // Paint once now, so a paused or stopped ticker still shows its value.
    if (!paused || untrack(minor) === null) setMinor(displayMinor(s.earnedNano(effectiveNow())));
    if (paused || !s.ticking) return;
    let cancel = () => {};
    const loop = () => {
      setMinor(displayMinor(s.earnedNano(effectiveNow())));
      cancel = frame(loop);
    };
    cancel = frame(loop);
    onCleanup(() => cancel());
  });

  return { minor, nano };
}
