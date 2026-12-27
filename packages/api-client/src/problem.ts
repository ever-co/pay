// SPDX-License-Identifier: Apache-2.0
/**
 * RFC 9457 problems from the Ever Pay API: `application/problem+json` bodies of
 * `{type, title, status, detail, slug, param?, …extra}` with
 * `type = https://pay-app.ever.co/errors/<slug>`. Every failed request becomes a {@link EverPayError}
 * so callers branch on `slug` and `status`, never on body text.
 */

export const ERROR_TYPE_BASE = "https://pay-app.ever.co/errors/";

/** The parsed body of a problem response. */
export interface ProblemDetails {
  type: string;
  title: string;
  status: number;
  detail: string;
  slug: string;
  param?: string;
  /** Any further members the server sent (`connect_url`, `flag`, `next_action_url`, …). */
  [extra: string]: unknown;
}

export class EverPayError extends Error {
  readonly type: string;
  readonly title: string;
  readonly status: number;
  readonly detail: string;
  readonly slug: string;
  readonly param: string | undefined;
  /** Members beyond the standard ones. */
  readonly extra: Record<string, unknown>;
  /** The `Request-Id` header, when the server sent one. */
  readonly requestId: string | undefined;

  constructor(problem: ProblemDetails, requestId?: string) {
    super(problem.detail || problem.title || problem.slug);
    this.name = "EverPayError";
    this.type = problem.type;
    this.title = problem.title;
    this.status = problem.status;
    this.detail = problem.detail;
    this.slug = problem.slug;
    this.param = problem.param;
    const {
      type: _t,
      title: _ti,
      status: _s,
      detail: _d,
      slug: _sl,
      param: _p,
      ...extra
    } = problem;
    this.extra = extra;
    this.requestId = requestId;
  }

  /** True when no server answered at all (offline, DNS, refused connection). */
  get unreachable(): boolean {
    return this.status === 0;
  }

  get unauthenticated(): boolean {
    return this.status === 401;
  }
}

const SLUG_FROM_TYPE = /\/errors\/([a-z0-9_]+)\/?$/;

function asString(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

/**
 * Builds the error for a non-2xx response. Accepts a problem document, a non-standard JSON body,
 * or plain text; the slug falls back to the one in `type`, then to `http_<status>`.
 */
export function parseProblem(status: number, body: unknown, statusText = ""): ProblemDetails {
  const record: Record<string, unknown> =
    typeof body === "object" && body !== null && !Array.isArray(body)
      ? (body as Record<string, unknown>)
      : {};
  const type = asString(record.type);
  const slug =
    asString(record.slug) ??
    (type ? SLUG_FROM_TYPE.exec(type)?.[1] : undefined) ??
    `http_${status}`;
  const text = typeof body === "string" ? body.trim() : "";
  return {
    ...record,
    type: type ?? `${ERROR_TYPE_BASE}${slug}`,
    title: asString(record.title) ?? (statusText || defaultTitle(status)),
    status: typeof record.status === "number" ? record.status : status,
    detail: asString(record.detail) ?? text,
    slug,
    ...(asString(record.param) ? { param: asString(record.param) } : {}),
  };
}

function defaultTitle(status: number): string {
  if (status === 0) return "Ever Pay could not be reached";
  if (status === 401) return "Sign in required";
  if (status === 403) return "Not allowed";
  if (status === 404) return "Not found";
  if (status === 409) return "Refused";
  if (status === 429) return "Too many requests";
  if (status >= 500) return "Server error";
  return "Request failed";
}

/** The error for a request that never reached a server. */
export function unreachableError(cause: unknown): EverPayError {
  const error = new EverPayError({
    type: `${ERROR_TYPE_BASE}unreachable`,
    title: defaultTitle(0),
    status: 0,
    detail: cause instanceof Error ? cause.message : String(cause),
    slug: "unreachable",
  });
  return error;
}

/** What a failed load means for the screen. */
export type ProblemKind =
  | "unauthenticated"
  | "forbidden"
  | "not-found"
  | "refused"
  | "unavailable"
  | "failed";

export function classifyProblem(error: unknown): ProblemKind {
  if (error instanceof EverPayError) {
    if (error.unreachable) return "unavailable";
    if (error.status === 401) return "unauthenticated";
    if (error.status === 403) return "forbidden";
    if (error.status === 404) return "not-found";
    if (error.status === 502 || error.status === 503 || error.status === 504) return "unavailable";
    if (error.status >= 400 && error.status < 500) return "refused";
    return "failed";
  }
  return error instanceof TypeError ? "unavailable" : "failed";
}

/** A sentence for an error, ending in a full stop. */
export function problemMessage(error: unknown): string {
  let text: string;
  if (error instanceof EverPayError) {
    text = error.unreachable ? "Ever Pay could not be reached." : error.detail || error.title;
  } else if (error instanceof Error) {
    text = error.message;
  } else {
    text = String(error);
  }
  const sentence = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(sentence) ? sentence : `${sentence}.`;
}
