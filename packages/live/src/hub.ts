// SPDX-License-Identifier: Apache-2.0
/**
 * One live connection per page for a changing set of topics (`flow:flow_…`, `payee:pye_…`,
 * `payer:pyr_…`, `account`). Keeps the newest sync per flow (from the stream or from a REST
 * read), fans out `event` messages, and knows whether the page is live or showing "as of".
 */

import { instantToNs, msToNs } from "@ever-pay/api-client";
import type { Event, Sync } from "@ever-pay/api-client/types";
import { type LiveStatus, SseConnection, type SseMessage, type SseOptions } from "./sse";
import { type PreparedSync, prepareSync } from "./ticker";

export interface LiveHubOptions {
  /** Builds the stream URL for a topic list (`client.live.url`). */
  url: (topics: string[]) => string;
  headers?: SseOptions["headers"];
  credentials?: RequestCredentials;
  fetch?: typeof fetch;
  minBackoffMs?: number;
  maxBackoffMs?: number;
  idleTimeoutMs?: number;
  /** Wall clock in ms. */
  now?: () => number;
  /** Debounce for topic changes, ms. Default 30. */
  debounceMs?: number;
}

type SyncListener = (sync: PreparedSync) => void;
type EventListener = (event: Event) => void;
type StatusListener = (status: LiveStatus) => void;

export class LiveHub {
  private readonly topics = new Map<string, number>();
  private readonly syncs = new Map<string, PreparedSync>();
  private readonly syncListeners = new Set<SyncListener>();
  private readonly eventListeners = new Set<EventListener>();
  private readonly statusListeners = new Set<StatusListener>();
  private readonly resyncListeners = new Set<() => void>();
  private connection: SseConnection | null = null;
  private pending: ReturnType<typeof setTimeout> | null = null;
  private statusValue: LiveStatus;
  private readonly now: () => number;

  constructor(private readonly options: LiveHubOptions) {
    this.now = options.now ?? (() => Date.now());
    this.statusValue = {
      state: "connecting",
      since: this.now(),
      lastMessageAt: null,
      attempt: 0,
      reason: null,
      fatal: false,
    };
  }

  get status(): LiveStatus {
    return this.statusValue;
  }

  /** The newest sync known for a flow. */
  sync(flow: string): PreparedSync | undefined {
    return this.syncs.get(flow);
  }

  /**
   * Records a sync from any source; keeps it only when it is not older than the one held
   * (by `server_now`). Returns the sync now held.
   */
  ingest(sync: Sync, receivedAtMs = this.now()): PreparedSync {
    const prepared = prepareSync(sync, msToNs(receivedAtMs));
    const held = this.syncs.get(sync.flow);
    if (held && held.serverNowNs >= prepared.serverNowNs) return held;
    this.syncs.set(sync.flow, prepared);
    for (const l of this.syncListeners) l(prepared);
    return prepared;
  }

  /** Adds topics for as long as the returned function is not called. */
  subscribe(topics: string[]): () => void {
    let changed = false;
    for (const t of topics) {
      const n = this.topics.get(t) ?? 0;
      this.topics.set(t, n + 1);
      if (n === 0) changed = true;
    }
    if (changed) this.schedule();
    let done = false;
    return () => {
      if (done) return;
      done = true;
      let removed = false;
      for (const t of topics) {
        const n = (this.topics.get(t) ?? 1) - 1;
        if (n <= 0) {
          this.topics.delete(t);
          removed = true;
        } else this.topics.set(t, n);
      }
      if (removed) this.schedule();
    };
  }

  onSync(listener: SyncListener): () => void {
    this.syncListeners.add(listener);
    return () => this.syncListeners.delete(listener);
  }

  onEvent(listener: EventListener): () => void {
    this.eventListeners.add(listener);
    return () => this.eventListeners.delete(listener);
  }

  onStatus(listener: StatusListener): () => void {
    this.statusListeners.add(listener);
    return () => this.statusListeners.delete(listener);
  }

  /**
   * Called when the server says the stream skipped messages (`event: resync`, e.g. after a
   * reconnect past its buffer): re-read everything shown over REST.
   */
  onResync(listener: () => void): () => void {
    this.resyncListeners.add(listener);
    return () => this.resyncListeners.delete(listener);
  }

  /** Reconnects now (the browser came back online, or the session changed). */
  reconnect(): void {
    this.connection?.restart();
  }

  /** Closes the stream and forgets every listener. */
  close(): void {
    if (this.pending) clearTimeout(this.pending);
    this.pending = null;
    this.connection?.stop();
    this.connection = null;
    this.syncListeners.clear();
    this.eventListeners.clear();
    this.statusListeners.clear();
    this.resyncListeners.clear();
  }

  /**
   * The instant the page's numbers are true "as of": now while live; the last message (or the
   * moment the stream went down) otherwise. Wall-clock ms.
   */
  asOf(): number {
    const s = this.statusValue;
    if (s.state === "live") return this.now();
    return s.lastMessageAt ?? s.since;
  }

  private schedule(): void {
    if (this.pending) clearTimeout(this.pending);
    this.pending = setTimeout(() => {
      this.pending = null;
      this.apply();
    }, this.options.debounceMs ?? 30);
  }

  private apply(): void {
    const topics = [...this.topics.keys()].sort();
    if (topics.length === 0) {
      this.connection?.stop();
      this.connection = null;
      this.setStatus({
        ...this.statusValue,
        state: "down",
        since: this.now(),
        reason: "No topics.",
      });
      return;
    }
    const previous = this.connection;
    previous?.stop();
    const resume = previous?.resumeId ?? null;
    const connection: SseConnection = new SseConnection({
      url: () => this.options.url(topics),
      headers: (): Record<string, string> => {
        const extra =
          typeof this.options.headers === "function"
            ? this.options.headers()
            : (this.options.headers ?? {});
        return resume && !connection.resumeId ? { ...extra, "last-event-id": resume } : extra;
      },
      credentials: this.options.credentials,
      fetch: this.options.fetch,
      minBackoffMs: this.options.minBackoffMs,
      maxBackoffMs: this.options.maxBackoffMs,
      idleTimeoutMs: this.options.idleTimeoutMs,
      now: this.now,
      onMessage: (m) => this.message(m),
      onStatus: (s) => this.setStatus(s),
    });
    this.connection = connection;
    connection.start();
  }

  private setStatus(status: LiveStatus): void {
    this.statusValue = status;
    for (const l of this.statusListeners) l(status);
  }

  private message(m: SseMessage): void {
    // `ready` opens the stream (it names the topics granted); `resync` asks for a REST re-read.
    if (m.event === "resync") {
      for (const l of this.resyncListeners) l();
      return;
    }
    if (m.event === "ready") return;
    let payload: unknown;
    try {
      payload = JSON.parse(m.data);
    } catch {
      return;
    }
    if (m.event === "sync" && isSync(payload)) {
      this.ingest(payload);
    } else if (m.event === "event" && isEvent(payload)) {
      for (const l of this.eventListeners) l(payload);
    }
  }
}

function isSync(value: unknown): value is Sync {
  if (typeof value !== "object" || value === null) return false;
  const v = value as Record<string, unknown>;
  if (typeof v.flow !== "string" || typeof v.settled !== "string") return false;
  // doc 08 §5 calls the rate `rate_exact`; the MVP surface calls it `rate`. Accept both.
  if (!v.rate && v.rate_exact) v.rate = v.rate_exact;
  if (typeof v.currency !== "string") v.currency = "USD";
  try {
    instantToNs(String(v.settled_through));
    instantToNs(String(v.server_now));
  } catch {
    return false;
  }
  return typeof v.rate === "object" && v.rate !== null;
}

function isEvent(value: unknown): value is Event {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as Record<string, unknown>).type === "string" &&
    typeof (value as Record<string, unknown>).id === "string"
  );
}
