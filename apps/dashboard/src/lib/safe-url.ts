// SPDX-License-Identifier: Apache-2.0
/**
 * Every link the dashboard builds from server data (`dashboard_url`, `receipt_url`,
 * `next_action_url`, `return_url`, a session's `url`) goes through `safeUrl`: only a URL relative
 * to this origin or an `http(s)` one is used; `javascript:`, `data:` and the rest are dropped.
 * The URL is parsed, never prefix-checked: `/\evil.example` and `/\t/evil.example` look relative
 * but a browser resolves them to another host.
 */

/** The absolute URL to link or navigate to, or `null` when it is not relative or http(s). */
export function safeUrl(url: string | null | undefined, base?: string): string | null {
  if (!url) return null;
  let parsed: URL;
  try {
    parsed = new URL(url, base ?? window.location.origin);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return null;
  if (parsed.username || parsed.password) return null;
  return parsed.toString();
}
