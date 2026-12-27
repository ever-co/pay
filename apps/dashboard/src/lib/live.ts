// SPDX-License-Identifier: Apache-2.0
/**
 * The page's live stream (`/v1/live`), shared by every component on it. Values patch in place;
 * money actions never travel over it (they are HTTPS POSTs through `api`). With the stream down
 * every page keeps working: it polls its REST reads once a minute and says "as of …", and tickers
 * freeze one sync interval after the last sync.
 */

import { type Event, instantToMs } from "@ever-pay/api-client";
import type { Sync } from "@ever-pay/api-client/types";
import { LiveHub, type LiveStatus, type PreparedSync } from "@ever-pay/live";
import { type Accessor, createEffect, createSignal, onCleanup } from "solid-js";
import { api } from "./api";

export const hub = new LiveHub({ url: (topics) => api.live.url(topics) });

const [status, setStatus] = createSignal<LiveStatus>(hub.status);
const [lastSyncAt, setLastSyncAt] = createSignal<number | null>(null);
hub.onStatus(setStatus);
hub.onSync(() => setLastSyncAt(Date.now()));

if (typeof window !== "undefined") {
  window.addEventListener("online", () => hub.reconnect());
}

export const liveStatus: Accessor<LiveStatus> = status;

export const isLive = () => status().state === "live";

/** How long a ticker may run past its last sync while the stream is down (one sync interval). */
export const SYNC_INTERVAL_MS = 60_000;

/** For `EarnedTicker`: null while live; the instant to freeze at otherwise. */
export const freezeAfter = (): number | null =>
  isLive() ? null : (lastSyncAt() ?? status().since) + SYNC_INTERVAL_MS;

/** Wall-clock ms the page's figures are true as of. */
export const asOf = (): number => (isLive() ? Date.now() : (lastSyncAt() ?? status().since));

/** Subscribes the page to topics for as long as the calling component lives. */
export function useTopics(topics: () => string[]): void {
  createEffect(() => {
    const list = topics().filter(Boolean);
    if (list.length === 0) return;
    const off = hub.subscribe(list);
    onCleanup(off);
  });
}

/** Records REST syncs so the stream's newer ones win and tickers share one source. */
export function ingestSyncs(syncs: Sync[] | undefined): void {
  for (const s of syncs ?? []) hub.ingest(s);
}

/** The newest sync for a flow (REST or stream), reactive. */
export function useFlowSync(flow: () => string | undefined): Accessor<PreparedSync | undefined> {
  const [sync, setSync] = createSignal<PreparedSync | undefined>(undefined);
  createEffect(() => {
    const id = flow();
    setSync(id ? hub.sync(id) : undefined);
    if (!id) return;
    const off = hub.onSync((s) => {
      if (s.flow === id) setSync(s);
    });
    onCleanup(off);
  });
  return sync;
}

/** Every sync as it arrives (for totals that span flows). */
export function useSyncs(handler: (sync: PreparedSync) => void): void {
  const off = hub.onSync(handler);
  onCleanup(off);
}

/**
 * Calls `refetch` (debounced) when an event matching `match` arrives, and once a minute while the
 * stream is down, so the page stays correct either way.
 */
export function useRefresh(
  refetch: () => void,
  match: (event: Event) => boolean = () => true,
): void {
  let timer: ReturnType<typeof setTimeout> | null = null;
  const schedule = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      refetch();
    }, 250);
  };
  const off = hub.onEvent((e) => {
    if (match(e)) schedule();
  });
  const offResync = hub.onResync(schedule);
  const poll = setInterval(() => {
    if (!isLive()) refetch();
  }, SYNC_INTERVAL_MS);
  onCleanup(() => {
    off();
    offResync();
    clearInterval(poll);
    if (timer) clearTimeout(timer);
  });
}

/** True when an event concerns any of the given object ids. */
export function concerns(event: Event, ids: (string | undefined)[]): boolean {
  const related = event.related_object?.id;
  const data = event.data ?? {};
  return ids.some(
    (id) =>
      id !== undefined &&
      (related === id ||
        data.flow === id ||
        data.payee === id ||
        data.payer === id ||
        data.charge === id),
  );
}

/** Milliseconds for a sync's server instant (display only). */
export function syncTime(s: Sync): number {
  return instantToMs(s.server_now);
}
