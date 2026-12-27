// SPDX-License-Identifier: Apache-2.0
/**
 * The transport under every resource method: JSON in and out, a fresh `Idempotency-Key` on every
 * `POST` (doc 08 §1: replayed for 24 h, so a retried click never acts twice), the session cookie
 * sent with every request, and RFC 9457 problems turned into {@link EverPayError}.
 */

import { EverPayError, parseProblem, unreachableError } from "./problem";

export type QueryValue = string | number | boolean | null | undefined | readonly string[];

export interface RequestOptions {
  query?: Record<string, QueryValue>;
  body?: unknown;
  /** Overrides the generated key (to retry the same logical action). */
  idempotencyKey?: string;
  signal?: AbortSignal;
  headers?: Record<string, string>;
}

export interface ClientOptions {
  /** API origin; default same origin (`""`). */
  baseUrl?: string;
  /** `sk_…`, `rk_…` or `pk_…`; sent as `Authorization: Bearer`. Omit to use the session cookie. */
  apiKey?: string;
  /** Pins the API version (`Ever-Pay-Version` header). */
  apiVersion?: string;
  /** Default `include`, so the session cookie rides same-origin and configured cross-origin calls. */
  credentials?: RequestCredentials;
  /** Extra headers on every request. */
  headers?: Record<string, string>;
  /** A `fetch` to use instead of the global one (tests, the dev mock). */
  fetch?: typeof fetch;
  /** Called on every 401 (the session ended elsewhere). */
  onUnauthenticated?: (error: EverPayError) => void;
  /** Generates idempotency keys; default `crypto.randomUUID()`. */
  idempotencyKey?: () => string;
}

/** A fresh idempotency key. */
export function newIdempotencyKey(): string {
  const c = globalThis.crypto;
  if (c && typeof c.randomUUID === "function") return c.randomUUID();
  // Older runtimes: 128 random bits from getRandomValues, formatted as a v4 UUID.
  const bytes = new Uint8Array(16);
  c.getRandomValues(bytes);
  bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x40;
  bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** Serialises a query, dropping `undefined`/`null`; arrays repeat the key. */
export function buildQuery(query: Record<string, QueryValue> | undefined): string {
  if (!query) return "";
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value === undefined || value === null) continue;
    if (Array.isArray(value)) for (const item of value) params.append(key, item);
    else params.append(key, String(value));
  }
  const text = params.toString();
  return text ? `?${text}` : "";
}

export interface Transport {
  request<T>(method: string, path: string, options?: RequestOptions): Promise<T>;
  /** The absolute URL for a path (links the browser opens itself: logins, evidence downloads). */
  url(path: string, query?: Record<string, QueryValue>): string;
  readonly options: Readonly<ClientOptions>;
}

export function createTransport(options: ClientOptions = {}): Transport {
  const base = (options.baseUrl ?? "").replace(/\/$/, "");
  const makeKey = options.idempotencyKey ?? newIdempotencyKey;

  async function request<T>(method: string, path: string, opts: RequestOptions = {}): Promise<T> {
    const headers: Record<string, string> = {
      accept: "application/json",
      ...options.headers,
      ...opts.headers,
    };
    if (options.apiKey) headers.authorization = `Bearer ${options.apiKey}`;
    if (options.apiVersion) headers["ever-pay-version"] = options.apiVersion;
    if (opts.body !== undefined) headers["content-type"] = "application/json";
    if (method === "POST") headers["idempotency-key"] = opts.idempotencyKey ?? makeKey();

    const doFetch = options.fetch ?? globalThis.fetch.bind(globalThis);
    let response: Response;
    try {
      response = await doFetch(base + path + buildQuery(opts.query), {
        method,
        headers,
        credentials: options.credentials ?? "include",
        body: opts.body === undefined ? undefined : JSON.stringify(opts.body),
        signal: opts.signal,
      });
    } catch (cause) {
      if (cause instanceof DOMException && cause.name === "AbortError") throw cause;
      throw unreachableError(cause);
    }
    if (response.status === 204) return undefined as T;
    const type = response.headers.get("content-type") ?? "";
    const text = await response.text();
    let payload: unknown = text;
    if (type.includes("json") && text) {
      try {
        payload = JSON.parse(text);
      } catch {
        payload = text;
      }
    }
    if (!response.ok) {
      const error = new EverPayError(
        parseProblem(response.status, payload, response.statusText),
        response.headers.get("request-id") ?? undefined,
      );
      if (response.status === 401) options.onUnauthenticated?.(error);
      throw error;
    }
    return (text === "" ? undefined : payload) as T;
  }

  return {
    request,
    url: (path, query) => base + path + buildQuery(query),
    options,
  };
}
