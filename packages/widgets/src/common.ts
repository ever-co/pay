// SPDX-License-Identifier: Apache-2.0
/**
 * What every widget shares: the credential attributes, a tiny JSON fetch (the ticker's byte
 * budget cannot carry the whole API client), and the theme styles.
 *
 * A widget authenticates one of three ways (docs/runbooks/frontend.md, "Open questions"):
 * - `publishable-key` (+ `client-secret`, issued by the integrator's server): sent as
 *   `Authorization: Bearer pk_…` and `Ever-Pay-Client-Secret`;
 * - `portal-link`: the URL `POST /v1/payees/{id}/portal_sessions` returned; opened once to set the
 *   party's scoped session, then requests ride that session;
 * - neither: the page's own Ever Pay session (the dashboard and the portal embed them this way).
 *
 * A page is public, so `publishable-key` must be a publishable key (`pk_…`): anything else is
 * refused and never sent. A request that carries the key sends no cookies. The server does not
 * accept publishable keys with a client secret yet (see the README): today `portal-link` and the
 * page's own session are the modes that work.
 */

export interface WidgetAuth {
  baseUrl?: string;
  publishableKey?: string;
  clientSecret?: string;
  portalLink?: string;
}

/** Why the credential attributes may not be used, or `null` when they may. */
export function credentialProblem(auth: WidgetAuth): string | null {
  const key = auth.publishableKey;
  if (key && !key.startsWith("pk_")) {
    return "publishable-key must be a publishable key (pk_…). A secret or restricted key in a web page can be read by anyone who opens it: revoke that key now.";
  }
  return null;
}

/** The headers for the widget's credential. A key that is not `pk_…` is never included. */
export function authHeaders(auth: WidgetAuth): Record<string, string> {
  const headers: Record<string, string> = {};
  if (auth.publishableKey && credentialProblem(auth) === null) {
    headers.authorization = `Bearer ${auth.publishableKey}`;
  }
  if (auth.clientSecret) headers["ever-pay-client-secret"] = auth.clientSecret;
  return headers;
}

/** Cookies ride along only when no key is sent (a key and a session together is never needed). */
export function credentialsMode(headers: Record<string, string>): RequestCredentials {
  return headers.authorization ? "omit" : "include";
}

/** A URL the server handed back, if it is safe to open: relative to this page, or http(s). */
export function safeHref(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    const parsed = new URL(url, globalThis.location?.href ?? "http://localhost/");
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return null;
    if (parsed.username || parsed.password) return null;
    return parsed.toString();
  } catch {
    return null;
  }
}

export function apiBase(auth: WidgetAuth): string {
  return (auth.baseUrl ?? "").replace(/\/$/, "");
}

/** Send the browser to a URL the server handed back, refused unless `safeHref` allows it. */
export function goTo(url: string): void {
  const href = safeHref(url);
  if (!href) {
    throw new WidgetError(
      "Ever Pay sent a link that is not a web page, so it was not opened.",
      0,
      "unsafe_link",
    );
  }
  location.assign(href);
}

const exchanged = new Map<string, Promise<void>>();

/** Opens a portal link once per page so the scoped session exists before the first request. */
export function ensurePortal(auth: WidgetAuth): Promise<void> {
  const link = auth.portalLink;
  if (!link) return Promise.resolve();
  let p = exchanged.get(link);
  if (!p) {
    p = fetch(link, { credentials: "include", redirect: "manual" }).then(
      () => undefined,
      () => undefined,
    );
    exchanged.set(link, p);
  }
  return p;
}

export class WidgetError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly slug: string,
  ) {
    super(message);
  }
}

export async function api<T>(
  auth: WidgetAuth,
  method: string,
  path: string,
  body?: unknown,
): Promise<T> {
  const problem = credentialProblem(auth);
  if (problem) throw new WidgetError(problem, 0, "invalid_publishable_key");
  await ensurePortal(auth);
  const headers: Record<string, string> = { accept: "application/json", ...authHeaders(auth) };
  if (body !== undefined) headers["content-type"] = "application/json";
  if (method === "POST") headers["idempotency-key"] = crypto.randomUUID();
  let response: Response;
  try {
    response = await fetch(apiBase(auth) + path, {
      method,
      headers,
      credentials: credentialsMode(headers),
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new WidgetError("Ever Pay could not be reached.", 0, "unreachable");
  }
  const text = await response.text();
  let data: unknown = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  if (!response.ok) {
    const p = (data ?? {}) as { detail?: string; title?: string; slug?: string };
    throw new WidgetError(
      p.detail || p.title || `Request failed (${response.status}).`,
      response.status,
      p.slug ?? "",
    );
  }
  return data as T;
}

/**
 * Theme variables (override any of them from the host page: `ever-pay-ticker { --ever-pay-accent:
 * … }`). Follows the host's `prefers-color-scheme` unless `theme="dark"|"light"` is set. Nothing
 * from the host's CSS leaks in: everything lives in the Shadow DOM.
 */
export const BASE_CSS = `
:host{--ever-pay-bg:#ffffff;--ever-pay-fg:#0f172a;--ever-pay-muted:#475569;--ever-pay-border:#e2e8f0;--ever-pay-accent:#1d4ed8;--ever-pay-danger:#dc2626;--ever-pay-radius:10px;--ever-pay-font:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,"Helvetica Neue",Arial,sans-serif;display:block;font-family:var(--ever-pay-font);color:var(--ever-pay-fg)}
@media (prefers-color-scheme:dark){:host(:not([theme=light])){--ever-pay-bg:#0a0a0a;--ever-pay-fg:#e2e8f0;--ever-pay-muted:#9ca3af;--ever-pay-border:#ffffff24;--ever-pay-accent:#60a5fa;--ever-pay-danger:#f87171}}
:host([theme=dark]){--ever-pay-bg:#0a0a0a;--ever-pay-fg:#e2e8f0;--ever-pay-muted:#9ca3af;--ever-pay-border:#ffffff24;--ever-pay-accent:#60a5fa;--ever-pay-danger:#f87171}
.box{background:var(--ever-pay-bg);border:1px solid var(--ever-pay-border);border-radius:var(--ever-pay-radius);padding:16px}
.label{font-size:12px;color:var(--ever-pay-muted);margin:0}
.muted{color:var(--ever-pay-muted);font-size:12px}
.num{font-variant-numeric:tabular-nums;font-feature-settings:"tnum";white-space:nowrap}
.err{color:var(--ever-pay-danger);font-size:13px}
.sr{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}
button,.btn{font:inherit;font-size:13px;border-radius:8px;border:1px solid var(--ever-pay-border);background:transparent;color:var(--ever-pay-fg);padding:6px 12px;cursor:pointer}
button.primary{background:var(--ever-pay-fg);color:var(--ever-pay-bg);border-color:transparent}
button:focus-visible{outline:2px solid var(--ever-pay-accent);outline-offset:2px}
button:disabled{opacity:.5;cursor:not-allowed}
table{width:100%;border-collapse:collapse;font-size:13px}
th{text-align:left;font-weight:500;color:var(--ever-pay-muted);font-size:12px;padding:6px 8px;border-bottom:1px solid var(--ever-pay-border)}
td{padding:6px 8px;border-bottom:1px solid var(--ever-pay-border)}
td.r,th.r{text-align:right}
`;
