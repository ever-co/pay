// SPDX-License-Identifier: Apache-2.0
/**
 * `<ever-pay-ticker flow="flow_…">` or `<ever-pay-ticker payee="pye_…">` — **earned**, ticking
 * and rounded down, for one flow or a payee's total, with its state in words.
 *
 * Budget: ≤ 12 KB gzipped (checked by `scripts/budget.mjs`). Guardrails (doc 10 §2.1): a pause
 * control (WCAG 2.2.2); `prefers-reduced-motion` steps it per minute; the ticking number is
 * `aria-hidden` and a polite, atomic region announces it every five minutes and on each state
 * change; with the stream down it freezes one sync interval after the last sync and says "as of".
 */

import { msToNs } from "@ever-pay/api-client";
import type { Flow, PayeeBalance, Sync } from "@ever-pay/api-client/types";
import { pausedReasonText } from "@ever-pay/kit/copy";
import { formatMinor, formatTime } from "@ever-pay/kit/format";
import {
  displayMinor,
  EarnedTotal,
  type LiveStatus,
  prepareSync,
  SseConnection,
} from "@ever-pay/live";
import { createTicker, syncSource, type TickerSource, totalSource } from "@ever-pay/live/solid";
import { customElement } from "solid-element";
import { createEffect, createSignal, on, onCleanup, Show } from "solid-js";
import {
  api,
  apiBase,
  authHeaders,
  BASE_CSS,
  credentialProblem,
  credentialsMode,
  type WidgetAuth,
} from "./common";

const CSS = `${BASE_CSS}
.big{font-size:var(--ever-pay-ticker-size,32px);font-weight:600;letter-spacing:-.01em;margin:4px 0 2px;min-width:9ch;color:var(--ever-pay-fg)}
.row{display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin-top:8px}
p{margin:0}`;

export interface TickerProps extends WidgetAuth {
  flow: string;
  payee: string;
  label: string;
  theme: string;
}

const SYNC_INTERVAL_MS = 60_000;
const ANNOUNCE_MS = 300_000;

function flowState(status: string, reason: Flow["paused_reason"] | null): string {
  if (status === "active" || status === "accruing") return "Running";
  if (status === "closed") return "Closed";
  if (status === "scheduled") return "Scheduled";
  if (status === "frozen") return "Frozen for review";
  return `Paused — ${pausedReasonText(reason)}`;
}

export function Ticker(props: TickerProps) {
  const [source, setSource] = createSignal<TickerSource | null>(null);
  const [currency, setCurrency] = createSignal("USD");
  const [state, setState] = createSignal("");
  const [mode, setMode] = createSignal("");
  const [error, setError] = createSignal<string | null>(null);
  const [status, setStatus] = createSignal<LiveStatus | null>(null);
  const [lastSyncAt, setLastSyncAt] = createSignal<number | null>(null);
  const [paused, setPaused] = createSignal(false);
  const [announcement, setAnnouncement] = createSignal("");
  let total: EarnedTotal | null = null;
  let flowReason: Flow["paused_reason"] | null = null;

  const auth = (): WidgetAuth => props;
  const down = () => status()?.state !== "live";
  const freezeAfter = () => (down() ? (lastSyncAt() ?? Date.now()) + SYNC_INTERVAL_MS : null);
  const ticker = createTicker(source, { paused, freezeAfter });

  function useSync(sync: Sync) {
    const p = prepareSync(sync, msToNs(Date.now()));
    setCurrency(sync.currency);
    setLastSyncAt(Date.now());
    if (props.flow) {
      setState(flowState(sync.state === "accruing" ? "active" : sync.state, flowReason));
      setSource(syncSource(p));
    } else if (total) {
      if (total.update(p)) setSource(totalSource(total));
      else void load();
    }
  }

  async function load() {
    try {
      if (props.flow) {
        const flow = await api<Flow>(auth(), "GET", `/v1/flows/${encodeURIComponent(props.flow)}`);
        flowReason = flow.paused_reason;
        setState(flowState(flow.status, flow.paused_reason));
        // `funding.mode` is the server's; `next_charge.kind` answers the same for older servers.
        const mode =
          flow.funding?.mode ??
          (flow.next_charge?.kind === "capture" ? "reserve" : flow.next_charge?.kind);
        setMode(
          mode === "reserve"
            ? "Charged hourly to the payer's card."
            : mode === "charge"
              ? "Charged daily by bank debit."
              : "",
        );
        useSync(flow.sync);
      } else if (props.payee) {
        const b = await api<PayeeBalance>(
          auth(),
          "GET",
          `/v1/payees/${encodeURIComponent(props.payee)}/balance`,
        );
        total = new EarnedTotal(b.earned, b.live, msToNs(Date.now()));
        setCurrency(b.earned.currency);
        setLastSyncAt(Date.now());
        setState(b.live.some((s) => s.state === "accruing") ? "Running" : "Not running");
        setSource(totalSource(total));
      }
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }

  createEffect(
    on(
      () => [props.flow, props.payee, props.publishableKey, props.baseUrl] as const,
      () => {
        total = null;
        setSource(null);
        const topic = props.flow ? `flow:${props.flow}` : props.payee ? `payee:${props.payee}` : "";
        if (!topic) return;
        const problem = credentialProblem(auth());
        if (problem) {
          setError(problem);
          return;
        }
        void load();
        const conn = new SseConnection({
          url: () => `${apiBase(auth())}/v1/live?topics=${encodeURIComponent(topic)}`,
          headers: () => authHeaders(auth()),
          credentials: credentialsMode(authHeaders(auth())),
          onMessage: (m) => {
            try {
              if (m.event === "sync") useSync(JSON.parse(m.data) as Sync);
              else if (m.event === "event") void load();
            } catch {
              // a malformed message is ignored; the next sync corrects the view
            }
          },
          onStatus: setStatus,
        });
        conn.start();
        // While the stream is down the REST read keeps the number honest.
        const poll = setInterval(() => down() && void load(), SYNC_INTERVAL_MS);
        onCleanup(() => {
          conn.stop();
          clearInterval(poll);
        });
      },
    ),
  );

  const text = () => {
    const m = ticker.minor();
    return m === null ? "—" : formatMinor(m, currency());
  };
  const announce = () => {
    const n = ticker.nano();
    if (n !== null) {
      setAnnouncement(
        `${props.label || "Earned"} ${formatMinor(displayMinor(n), currency())}. ${state()}`,
      );
    }
  };
  createEffect(on(state, announce));
  const timer = setInterval(announce, ANNOUNCE_MS);
  onCleanup(() => clearInterval(timer));

  return (
    <>
      <style>{CSS}</style>
      <div class="box">
        <p class="label">{props.label || "Earned"}</p>
        <p class="big num" aria-hidden="true">
          {text()}
        </p>
        <span class="sr" aria-live={paused() ? "off" : "polite"} aria-atomic="true">
          {announcement()}
        </span>
        <p class="muted">{state()}</p>
        <Show when={mode()}>
          <p class="muted">{mode()}</p>
        </Show>
        <div class="row">
          <button type="button" aria-pressed={paused()} onClick={() => setPaused(!paused())}>
            {paused() ? "Resume ticking" : "Pause ticking"}
          </button>
          <span class="muted">
            {down() && lastSyncAt()
              ? `as of ${formatTime(lastSyncAt() ?? 0)}`
              : "Rounded down to the cent"}
          </span>
        </div>
        <Show when={error()}>
          <p class="err" role="alert">
            {error()}
          </p>
        </Show>
      </div>
    </>
  );
}

export const TICKER_DEFAULTS: TickerProps = {
  flow: "",
  payee: "",
  label: "",
  theme: "",
  publishableKey: "",
  clientSecret: "",
  baseUrl: "",
  portalLink: "",
};

export function defineTicker(tag = "ever-pay-ticker"): void {
  if (typeof customElements !== "undefined" && !customElements.get(tag)) {
    customElement(tag, TICKER_DEFAULTS, Ticker);
  }
}
