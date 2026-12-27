// SPDX-License-Identifier: Apache-2.0
/**
 * The earned ticker for the dashboard and the portal (the widgets carry their own, smaller one).
 * Guardrails (doc 10 §2.1, spec 006 FR-066):
 * - one pause control per page (WCAG 2.2.2), shared by every ticker on it;
 * - `prefers-reduced-motion` steps it once a minute;
 * - tabular numerals, reserved width;
 * - the per-frame number is `aria-hidden`; a `polite`, `aria-atomic` region announces the value
 *   every five minutes and on every state change, and goes `aria-live="off"` while paused;
 * - no celebration, ever.
 */

import { displayMinor } from "@ever-pay/live";
import { createReducedMotion, createTicker, type TickerSource } from "@ever-pay/live/solid";
import { type Accessor, createEffect, createSignal, type JSX, on, onCleanup, Show } from "solid-js";
import { cn } from "./cn";
import { formatMinor } from "./format";

const PAUSE_KEY = "ever-pay-ticker-paused";

function storedPaused(): boolean {
  try {
    return localStorage.getItem(PAUSE_KEY) === "1";
  } catch {
    return false;
  }
}

const [tickersPaused, setTickersPausedSignal] = createSignal(
  typeof window === "undefined" ? false : storedPaused(),
);

export { tickersPaused };

export function setTickersPaused(paused: boolean): void {
  setTickersPausedSignal(paused);
  try {
    if (paused) localStorage.setItem(PAUSE_KEY, "1");
    else localStorage.removeItem(PAUSE_KEY);
  } catch {
    // storage blocked
  }
}

/** The page's one pause control for every ticker on it. */
export function TickerPauseButton(props: { class?: string }) {
  return (
    <button
      type="button"
      class={cn(
        "inline-flex h-7 items-center gap-1.5 rounded-md border border-border px-2 text-xs text-muted-foreground hover:bg-surface-secondary hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
        props.class,
      )}
      aria-pressed={tickersPaused()}
      onClick={() => setTickersPaused(!tickersPaused())}
    >
      <span aria-hidden="true">{tickersPaused() ? "▶" : "❚❚"}</span>
      {tickersPaused() ? "Resume ticking" : "Pause ticking"}
    </button>
  );
}

const ANNOUNCE_EVERY_MS = 5 * 60_000;

export function EarnedTicker(props: {
  source: Accessor<TickerSource | null | undefined>;
  currency: string;
  /** Wall-clock ms after which the number must not advance (stream down). */
  freezeAfter?: Accessor<number | null>;
  label?: string;
  /** The state in words, announced when it changes ("Running", "Paused — …"). */
  state?: string;
  size?: "headline" | "row";
  /** Shown under the number ("as of 14:32" when the stream is down). */
  footnote?: JSX.Element;
  class?: string;
}) {
  const reduced = createReducedMotion();
  const ticker = createTicker(props.source, {
    paused: tickersPaused,
    reducedMotion: reduced,
    freezeAfter: props.freezeAfter,
  });
  const text = () => {
    const m = ticker.minor();
    return m === null ? "—" : formatMinor(m, props.currency);
  };
  const [announced, setAnnounced] = createSignal("");
  const announce = () => {
    const n = ticker.nano();
    if (n === null) return;
    const label = props.label ?? "Earned";
    setAnnounced(
      `${label} ${formatMinor(displayMinor(n), props.currency)}${props.state ? `. ${props.state}` : ""}`,
    );
  };
  createEffect(on(() => props.state, announce));
  const timer = setInterval(announce, ANNOUNCE_EVERY_MS);
  onCleanup(() => clearInterval(timer));
  const headline = () => (props.size ?? "headline") === "headline";

  return (
    <div class={props.class}>
      <Show when={headline()}>
        <p class="text-xs font-medium text-muted-foreground">{props.label ?? "Earned"}</p>
      </Show>
      <p
        class={cn(
          "money text-earned",
          headline()
            ? "mt-1 min-w-[9ch] text-4xl font-semibold tracking-tight sm:text-5xl"
            : "text-sm",
        )}
        aria-hidden="true"
      >
        {text()}
      </p>
      <span class="sr-only" aria-live={tickersPaused() ? "off" : "polite"} aria-atomic="true">
        {announced()}
      </span>
      <Show when={props.footnote}>
        <div class="mt-1 text-xs text-muted-foreground">{props.footnote}</div>
      </Show>
    </div>
  );
}
