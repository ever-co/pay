// SPDX-License-Identifier: Apache-2.0
// Webhook signature verification (doc 08 §4). Ever Pay signs every delivery twice:
//
//   Standard Webhooks   webhook-id, webhook-timestamp,
//                       webhook-signature: v1,base64(HMAC-SHA256(base64decode(secret without "whsec_"), "id.ts.body"))
//   Stripe-shaped       Ever-Pay-Signature: t=<ts>,v1=hex(HMAC-SHA256(secret, "ts.body"))
//
// Both carry a 5-minute tolerance. Uses Web Crypto only (Node 20+, browsers, Workers, Deno, Bun).

import type { Event } from "./types.ts";

/** Five minutes, either side. */
export const DEFAULT_TOLERANCE_SECONDS = 300;

export type HeadersLike = Headers | Record<string, string | string[] | undefined>;
export type BodyLike = string | Uint8Array | ArrayBuffer;

export interface VerifyOptions {
  /** Seconds either side of now a timestamp may be (default 300). */
  toleranceSeconds?: number;
  /** "Now" in Unix seconds (tests). */
  nowSeconds?: number;
}

/** The signature did not verify; never act on the body. */
export class WebhookVerificationError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "WebhookVerificationError";
  }
}

const enc = new TextEncoder();

function header(h: HeadersLike, name: string): string | undefined {
  if (typeof (h as Headers).get === "function") return (h as Headers).get(name) ?? undefined;
  const rec = h as Record<string, string | string[] | undefined>;
  const key = Object.keys(rec).find((k) => k.toLowerCase() === name);
  const v = key === undefined ? undefined : rec[key];
  return Array.isArray(v) ? v.join(",") : v;
}

function bytes(body: BodyLike): Uint8Array {
  if (typeof body === "string") return enc.encode(body);
  return body instanceof Uint8Array ? body : new Uint8Array(body);
}

function concat(...parts: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let i = 0;
  for (const p of parts) {
    out.set(p, i);
    i += p.length;
  }
  return out;
}

async function hmac(key: Uint8Array, message: Uint8Array): Promise<Uint8Array> {
  const k = await crypto.subtle.importKey(
    "raw",
    concat(key),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  return new Uint8Array(await crypto.subtle.sign("HMAC", k, concat(message)));
}

function toHex(b: Uint8Array): string {
  return Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
}

function toBase64(b: Uint8Array): string {
  let s = "";
  for (const x of b) s += String.fromCharCode(x);
  return btoa(s);
}

function fromBase64(s: string): Uint8Array {
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

function safeEqual(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

/** The shortest signing key accepted, in bytes (Ever Pay issues 32). A bare `whsec_` is none. */
export const MIN_SECRET_BYTES = 16;

function standardKey(secret: string): Uint8Array {
  let key: Uint8Array;
  try {
    key = fromBase64(secret.startsWith("whsec_") ? secret.slice(6) : secret);
  } catch {
    throw new WebhookVerificationError("the webhook secret is not base64 after whsec_");
  }
  if (key.length < MIN_SECRET_BYTES) {
    throw new WebhookVerificationError(
      `the webhook secret is too short: its key must be at least ${MIN_SECRET_BYTES} bytes (use the whsec_… value Ever Pay showed when the endpoint was made)`,
    );
  }
  return key;
}

function checkTime(ts: number, opts: VerifyOptions): void {
  if (!Number.isFinite(ts))
    throw new WebhookVerificationError("the signature has no valid timestamp");
  const now = opts.nowSeconds ?? Math.floor(Date.now() / 1000);
  const tol = opts.toleranceSeconds ?? DEFAULT_TOLERANCE_SECONDS;
  if (Math.abs(now - ts) > tol)
    throw new WebhookVerificationError("the signature is outside the tolerance window");
}

/** The two signature headers for a body (what the server sends; the CLI's `listen` uses it too). */
export async function sign(
  body: BodyLike,
  secret: string,
  opts: { id: string; timestampSeconds?: number },
): Promise<Record<string, string>> {
  const ts = opts.timestampSeconds ?? Math.floor(Date.now() / 1000);
  const b = bytes(body);
  const std = await hmac(standardKey(secret), concat(enc.encode(`${opts.id}.${ts}.`), b));
  const mirror = await hmac(enc.encode(secret), concat(enc.encode(`${ts}.`), b));
  return {
    "webhook-id": opts.id,
    "webhook-timestamp": String(ts),
    "webhook-signature": `v1,${toBase64(std)}`,
    "ever-pay-signature": `t=${ts},v1=${toHex(mirror)}`,
  };
}

async function verifyStandard(
  body: Uint8Array,
  h: HeadersLike,
  secrets: string[],
  opts: VerifyOptions,
): Promise<boolean | undefined> {
  const id = header(h, "webhook-id");
  const ts = header(h, "webhook-timestamp");
  const sig = header(h, "webhook-signature");
  if (!id && !ts && !sig) return undefined;
  if (!id || !ts || !sig)
    throw new WebhookVerificationError("incomplete Standard Webhooks headers");
  checkTime(Number(ts), opts);
  const offered = sig
    .split(" ")
    .map((s) => s.trim())
    .filter((s) => s.startsWith("v1,"))
    .map((s) => s.slice(3));
  for (const secret of secrets) {
    const want = toBase64(
      await hmac(standardKey(secret), concat(enc.encode(`${id}.${ts}.`), body)),
    );
    if (offered.some((o) => safeEqual(o, want))) return true;
  }
  return false;
}

async function verifyEverPay(
  body: Uint8Array,
  h: HeadersLike,
  secrets: string[],
  opts: VerifyOptions,
): Promise<boolean | undefined> {
  const raw = header(h, "ever-pay-signature");
  if (!raw) return undefined;
  let ts: string | undefined;
  const offered: string[] = [];
  for (const part of raw.split(",")) {
    const i = part.indexOf("=");
    if (i < 0) continue;
    const k = part.slice(0, i).trim();
    const v = part.slice(i + 1).trim();
    if (k === "t") ts = v;
    else if (k === "v1") offered.push(v);
  }
  if (ts === undefined) throw new WebhookVerificationError("Ever-Pay-Signature has no timestamp");
  checkTime(Number(ts), opts);
  for (const secret of secrets) {
    const want = toHex(await hmac(enc.encode(secret), concat(enc.encode(`${ts}.`), body)));
    if (offered.some((o) => safeEqual(o, want))) return true;
  }
  return false;
}

/**
 * Verify a delivery and return the parsed event. Pass the RAW body exactly as received. `secret`
 * may be a list during a rotation's 24-hour overlap. Every signature scheme present must verify,
 * and at least one must be present.
 */
export async function verify(
  body: BodyLike,
  headers: HeadersLike,
  secret: string | string[],
  opts: VerifyOptions = {},
): Promise<Event> {
  // an unset one (an empty old secret outside a rotation) is no secret, and is skipped
  const secrets = (Array.isArray(secret) ? secret : [secret]).filter(Boolean);
  if (secrets.length === 0) throw new WebhookVerificationError("no webhook secret given");
  // every secret given must be a real one, whichever scheme the delivery carries
  for (const s of secrets) standardKey(s);
  const b = bytes(body);
  const results = [
    await verifyStandard(b, headers, secrets, opts),
    await verifyEverPay(b, headers, secrets, opts),
  ];
  const present = results.filter((r) => r !== undefined);
  if (present.length === 0)
    throw new WebhookVerificationError("no Ever Pay signature headers on this request");
  if (present.some((r) => r === false))
    throw new WebhookVerificationError("the signature does not match");
  try {
    return JSON.parse(new TextDecoder().decode(b)) as Event;
  } catch {
    throw new WebhookVerificationError("the signed body is not JSON");
  }
}

/** `EverPay.webhooks` */
export const webhooks = { verify, sign };
