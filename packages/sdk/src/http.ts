// SPDX-License-Identifier: Apache-2.0
// The request core: the bearer key, the API version header, an `Idempotency-Key` on every POST
// (generated, or the caller's), retries on 429 and 5xx with the SAME key, and RFC 9457 errors.

import { ConnectionError, errorFromResponse } from "./errors.ts";
import type { List } from "./types.ts";

/** The API version this SDK was written against (doc 08 §1). */
export const API_VERSION = "2026-10-31";
/** The hosted API origin. */
export const DEFAULT_BASE_URL = "https://pay-api.ever.co";

export interface ClientOptions {
  /** API origin, without `/v1` (default `https://pay-api.ever.co`, or `EVER_PAY_URL`). */
  baseUrl?: string;
  /** `Ever-Pay-Version` to send (default: the version this SDK was written against). */
  version?: string;
  /** Retries on 429, 5xx and network errors (default 2). */
  maxRetries?: number;
  /** Per-attempt timeout in milliseconds (default 60 000). */
  timeoutMs?: number;
  /** A `fetch` implementation (default: the global one). */
  fetch?: typeof fetch;
  /** Extra headers on every request. */
  headers?: Record<string, string>;
}

export interface RequestOptions {
  /** Overrides the generated key. Retries of the same call always reuse it. */
  idempotencyKey?: string;
  /** The one-time value an approved approval returned (`Ever-Pay-Approval`). */
  approvalToken?: string;
  signal?: AbortSignal;
  headers?: Record<string, string>;
  /** Overrides the client's retry count for this call. */
  maxRetries?: number;
}

type Method = "GET" | "POST" | "PATCH" | "DELETE";
type Query = Record<string, string | number | boolean | undefined | null>;

/** A fresh idempotency key. */
export function newIdempotencyKey(): string {
  const c = globalThis.crypto;
  if (c && typeof c.randomUUID === "function") return c.randomUUID();
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

function envVar(name: string): string | undefined {
  const p = (globalThis as { process?: { env?: Record<string, string | undefined> } }).process;
  const v = p?.env?.[name];
  return v ? v : undefined;
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** The longest id accepted (Ever Pay's ids are about 30 characters). */
const MAX_ID_LENGTH = 128;
const ID = /^[a-z]+_[0-9A-Za-z]+$/;

/** Whether `s` looks like an Ever Pay id (`flow_01M6QPN9…`): lowercase letters, `_`, then letters and digits. */
export function isValidId(s: unknown): s is string {
  return typeof s === "string" && s.length <= MAX_ID_LENGTH && ID.test(s);
}

/**
 * An id that is not an Ever Pay id. It could change the request's path (`..`, `/`, `?`), so the
 * call is refused (the returned promise rejects) and nothing is sent.
 */
export class InvalidIdError extends TypeError {
  constructor() {
    super(
      "that is not an Ever Pay id (lowercase letters, `_`, then letters and digits, like `flow_01J…`)",
    );
    this.name = "InvalidIdError";
  }
}

/** A request path, or the reason it may not be sent (a call with one rejects). */
export type Path = string | InvalidIdError;

/** `` path`/v1/flows/${id}/close` ``: every value put into the path must be an Ever Pay id. */
export function path(strings: TemplateStringsArray, ...ids: string[]): Path {
  let out = strings[0] ?? "";
  for (let i = 0; i < ids.length; i++) {
    const id = ids[i];
    if (!isValidId(id)) return new InvalidIdError();
    out += id + (strings[i + 1] ?? "");
  }
  return out;
}

function hasControlCharacter(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c < 0x20 || c === 0x7f) return true;
  }
  return false;
}

function checkPath(p: string): void {
  // one leading "/", and nothing that a URL parser would read as another host or strip away
  if (!p.startsWith("/") || p.startsWith("//") || /[\\\s]/.test(p) || hasControlCharacter(p)) {
    throw new TypeError(
      'a request path must start with "/" (like "/v1/flows") and hold no backslash, space or control character',
    );
  }
}

export class Transport {
  // private: the key never shows in `console.log(pay)`, `JSON.stringify` or `pay.http.key`
  readonly #key: string;
  readonly baseUrl: string;
  readonly #origin: string;
  readonly version: string;
  readonly maxRetries: number;
  readonly timeoutMs: number;
  readonly fetchImpl: typeof fetch;
  readonly headers: Record<string, string>;

  constructor(key: string, opts: ClientOptions = {}) {
    if (!key) throw new TypeError("an Ever Pay API key is required (sk_test_…, rk_test_…)");
    this.#key = key;
    this.baseUrl = (opts.baseUrl ?? envVar("EVER_PAY_URL") ?? DEFAULT_BASE_URL).replace(/\/+$/, "");
    let base: URL;
    try {
      base = new URL(this.baseUrl);
    } catch {
      throw new TypeError(`the API origin must be an http(s) URL, got "${this.baseUrl}"`);
    }
    if (
      (base.protocol !== "https:" && base.protocol !== "http:") ||
      base.username ||
      base.password ||
      base.search ||
      base.hash
    ) {
      throw new TypeError(
        `the API origin must be an http(s) URL without a user name, query or fragment, got "${this.baseUrl}"`,
      );
    }
    this.#origin = base.origin;
    this.version = opts.version ?? API_VERSION;
    this.maxRetries = opts.maxRetries ?? 2;
    this.timeoutMs = opts.timeoutMs ?? 60_000;
    const f = opts.fetch ?? globalThis.fetch;
    if (!f) throw new TypeError("no fetch available: pass `fetch` in the client options");
    this.fetchImpl = f.bind(globalThis);
    this.headers = opts.headers ?? {};
  }

  /**
   * The full URL of `path`, refused unless it stays on the client's origin: a path like
   * `@evil.example/x` would otherwise send the key somewhere else.
   */
  url(path: Path, query?: Query): string {
    if (path instanceof Error) throw path;
    checkPath(path);
    const u = new URL(this.baseUrl + path);
    if (u.origin !== this.#origin || u.username || u.password) {
      throw new TypeError("the request would leave the API origin, so it was not sent");
    }
    for (const [k, v] of Object.entries(query ?? {})) {
      if (v !== undefined && v !== null) u.searchParams.set(k, String(v));
    }
    return u.toString();
  }

  /** The headers every call carries: the key, the API version and the client's own headers. */
  baseHeaders(): Record<string, string> {
    return {
      authorization: `Bearer ${this.#key}`,
      "ever-pay-version": this.version,
      ...this.headers,
    };
  }

  /** One API call. Throws a typed `EverPayError` on any non-2xx answer. */
  async request<T>(
    method: Method,
    path: Path,
    body?: unknown,
    query?: Query,
    opts: RequestOptions = {},
  ): Promise<T> {
    const url = this.url(path, query);
    const headers: Record<string, string> = {
      accept: "application/json",
      ...this.baseHeaders(),
      ...opts.headers,
    };
    let idempotencyKey: string | undefined;
    if (method === "POST") {
      idempotencyKey = opts.idempotencyKey ?? newIdempotencyKey();
      headers["idempotency-key"] = idempotencyKey;
    }
    if (opts.approvalToken) headers["ever-pay-approval"] = opts.approvalToken;
    const payload =
      body === undefined ? (method === "POST" ? "{}" : undefined) : JSON.stringify(body);
    if (payload !== undefined) headers["content-type"] = "application/json";
    const retries = opts.maxRetries ?? this.maxRetries;
    // PATCH carries no idempotency key, so only a 429 (never processed) is safe to retry.
    const retryable = (status: number) =>
      status === 429 || (method !== "PATCH" && status >= 500 && status !== 501);

    for (let attempt = 0; ; attempt++) {
      const ctl = new AbortController();
      const timer = setTimeout(() => ctl.abort(new Error("timeout")), this.timeoutMs);
      const onAbort = () => ctl.abort(opts.signal?.reason);
      opts.signal?.addEventListener("abort", onAbort, { once: true });
      let res: Response;
      try {
        res = await this.fetchImpl(url, { method, headers, body: payload, signal: ctl.signal });
      } catch (e) {
        clearTimeout(timer);
        opts.signal?.removeEventListener("abort", onAbort);
        if (opts.signal?.aborted) throw e;
        if (attempt < retries && method !== "PATCH") {
          await sleep(backoff(attempt));
          continue;
        }
        throw new ConnectionError(e instanceof Error ? e.message : String(e), idempotencyKey);
      }
      clearTimeout(timer);
      opts.signal?.removeEventListener("abort", onAbort);
      const text = await res.text();
      const parsed = parseJson(text);
      if (res.ok) return parsed as T;
      const retryAfter = numberHeader(res.headers.get("retry-after"));
      if (attempt < retries && retryable(res.status)) {
        await sleep(
          retryAfter !== undefined ? Math.min(retryAfter * 1000, 30_000) : backoff(attempt),
        );
        continue;
      }
      throw errorFromResponse(res.status, parsed, idempotencyKey, retryAfter);
    }
  }

  get<T>(path: Path, query?: Query, opts?: RequestOptions) {
    return this.request<T>("GET", path, undefined, query, opts);
  }
  post<T>(path: Path, body?: unknown, opts?: RequestOptions) {
    return this.request<T>("POST", path, body, undefined, opts);
  }
  patch<T>(path: Path, body: unknown, opts?: RequestOptions) {
    return this.request<T>("PATCH", path, body, undefined, opts);
  }
  delete<T>(path: Path, opts?: RequestOptions) {
    return this.request<T>("DELETE", path, undefined, undefined, opts);
  }

  /** A list call that is both awaitable (first page) and async-iterable (every item, all pages). */
  list<T>(path: Path, query: Query = {}, opts?: RequestOptions): PagePromise<T> {
    return new PagePromise<T>((cursor) =>
      this.get<List<T>>(path, cursor ? { ...query, cursor } : query, opts),
    );
  }
}

function backoff(attempt: number): number {
  const base = 500 * 2 ** attempt;
  return Math.min(base + Math.floor(Math.random() * 250), 8_000);
}

function numberHeader(v: string | null): number | undefined {
  if (!v) return undefined;
  const n = Number(v);
  return Number.isFinite(n) ? n : undefined;
}

function parseJson(text: string): unknown {
  if (!text) return {};
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

/**
 * The result of a `list` call. `await` it for the first page; iterate it with `for await` to walk
 * every item across pages (cursor auto-pagination).
 */
export class PagePromise<T> implements PromiseLike<List<T>>, AsyncIterable<T> {
  readonly #fetchPage: (cursor?: string) => Promise<List<T>>;
  #first: Promise<List<T>> | undefined;

  constructor(fetchPage: (cursor?: string) => Promise<List<T>>) {
    this.#fetchPage = fetchPage;
  }

  #firstPage(): Promise<List<T>> {
    this.#first ??= this.#fetchPage();
    return this.#first;
  }

  // biome-ignore lint/suspicious/noThenProperty: a list call is awaitable for its first page, by design
  then<A = List<T>, B = never>(
    onfulfilled?: ((value: List<T>) => A | PromiseLike<A>) | null,
    onrejected?: ((reason: unknown) => B | PromiseLike<B>) | null,
  ): Promise<A | B> {
    return this.#firstPage().then(onfulfilled, onrejected);
  }

  async *[Symbol.asyncIterator](): AsyncIterator<T> {
    let page = await this.#firstPage();
    for (;;) {
      for (const item of page.data) yield item;
      if (!page.has_more || !page.next_cursor) return;
      page = await this.#fetchPage(page.next_cursor);
    }
  }

  /** Every item across pages, up to `max` (default 10 000). */
  async toArray(max = 10_000): Promise<T[]> {
    const out: T[] = [];
    for await (const item of this) {
      out.push(item);
      if (out.length >= max) break;
    }
    return out;
  }
}
