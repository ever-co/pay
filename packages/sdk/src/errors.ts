// SPDX-License-Identifier: Apache-2.0
// Errors typed from the RFC 9457 problem documents the API answers with. Every problem carries a
// stable `slug`; the subclasses add the fields that say what fixes the refusal.

/** An RFC 9457 problem document as the API sends it. */
export interface Problem {
  type: string;
  title: string;
  status: number;
  detail: string;
  slug: string;
  param?: string;
  [key: string]: unknown;
}

/** The base of every error the SDK throws. */
export class EverPayError extends Error {
  /** HTTP status (0 for a connection error). */
  readonly status: number;
  /** The stable machine name, e.g. `payee_not_connected`. */
  readonly slug: string;
  /** `https://pay-app.ever.co/errors/<slug>`. */
  readonly type: string;
  readonly title: string;
  readonly detail: string;
  /** The parameter at fault (422). */
  readonly param: string | undefined;
  /** The whole problem document, including the fields that fix it. */
  readonly problem: Problem;
  /** The idempotency key the request was sent with, when it was a `POST`. */
  readonly idempotencyKey: string | undefined;

  constructor(problem: Problem, idempotencyKey?: string) {
    super(problem.detail || problem.title || problem.slug);
    this.name = new.target.name;
    this.status = problem.status;
    this.slug = problem.slug;
    this.type = problem.type;
    this.title = problem.title;
    this.detail = problem.detail;
    this.param = typeof problem.param === "string" ? problem.param : undefined;
    this.problem = problem;
    this.idempotencyKey = idempotencyKey;
  }
}

/** 422 — the request can never be valid as sent. */
export class InvalidRequestError extends EverPayError {}
/** 401 — no key, or a key the API does not know. */
export class AuthenticationError extends EverPayError {}
/** 403 — the key is valid but lacks the scope, or the mandate refuses. */
export class PermissionError extends EverPayError {}
/** 404 — no such object for this key (never 403, which would leak existence). */
export class NotFoundError extends EverPayError {}
/** 409 — a party's state refuses the action; `problem` says what fixes it. */
export class ConflictError extends EverPayError {}
/** 429 — slow down; `retryAfter` is in seconds when the API said. */
export class RateLimitError extends EverPayError {
  readonly retryAfter: number | undefined;
  constructor(problem: Problem, idempotencyKey?: string, retryAfter?: number) {
    super(problem, idempotencyKey);
    this.retryAfter = retryAfter;
  }
}
/** 5xx — retried automatically with the same idempotency key before it is thrown. */
export class ApiError extends EverPayError {}
/** 502 — the rail answered with an error that can be retried. */
export class RailError extends ApiError {}
/** The network failed before an answer arrived. */
export class ConnectionError extends EverPayError {
  constructor(message: string, idempotencyKey?: string) {
    super(
      {
        type: "https://pay-app.ever.co/errors/connection_error",
        title: "connection error",
        status: 0,
        detail: message,
        slug: "connection_error",
      },
      idempotencyKey,
    );
  }
}

/** 409 `payee_not_connected` — send the payee to a connect session first. */
export class PayeeNotConnectedError extends ConflictError {
  get payee(): string | undefined {
    return str(this.problem.payee);
  }
  /** The route that starts a connect session for this payee. */
  get connectSessionUrl(): string | undefined {
    return str(this.problem.connect_session_url);
  }
}

/** 409 `payer_has_no_payment_method` — the payer saves a card or bank account first. */
export class PayerHasNoPaymentMethodError extends ConflictError {
  get setupSessionUrl(): string | undefined {
    return str(this.problem.setup_session_url);
  }
}

/** 409 `flow_paused_charge_failed` — the payer re-authenticates or updates the method. */
export class FlowPausedChargeFailedError extends ConflictError {
  get charge(): string | undefined {
    return str(this.problem.charge);
  }
  get nextActionUrl(): string | undefined {
    return str(this.problem.next_action_url);
  }
}

/** 409 `pipe_requires_flag` — the deployment flag the pipe needs is off. */
export class PipeRequiresFlagError extends ConflictError {
  get flag(): string | undefined {
    return str(this.problem.flag);
  }
  get obligation(): string | undefined {
    return str(this.problem.obligation);
  }
}

/** 409 `idempotency_key_reused` — the same key was sent with a different body. */
export class IdempotencyKeyReusedError extends ConflictError {}

/**
 * 403 `confirmation_required` — a mandate cap was hit and a person must approve. Send the person to
 * `confirmationUrl`; once they approve, retry the call with the approval's one-time value as
 * `approvalToken`.
 */
export class ConfirmationRequiredError extends PermissionError {
  get approval(): string | undefined {
    return str(this.problem.approval);
  }
  get confirmationUrl(): string | undefined {
    return str(this.problem.confirmation_url);
  }
}

function str(v: unknown): string | undefined {
  return typeof v === "string" ? v : undefined;
}

const BY_SLUG: Record<string, new (p: Problem, k?: string) => EverPayError> = {
  payee_not_connected: PayeeNotConnectedError,
  payer_has_no_payment_method: PayerHasNoPaymentMethodError,
  flow_paused_charge_failed: FlowPausedChargeFailedError,
  pipe_requires_flag: PipeRequiresFlagError,
  idempotency_key_reused: IdempotencyKeyReusedError,
  confirmation_required: ConfirmationRequiredError,
  invalid_request: InvalidRequestError,
  unauthenticated: AuthenticationError,
  forbidden: PermissionError,
  not_found: NotFoundError,
  rail_error: RailError,
};

/** Turn a status and a parsed body into the right error. */
export function errorFromResponse(
  status: number,
  body: unknown,
  idempotencyKey?: string,
  retryAfter?: number,
): EverPayError {
  const problem = toProblem(status, body);
  if (status === 429) return new RateLimitError(problem, idempotencyKey, retryAfter);
  const bySlug = BY_SLUG[problem.slug];
  if (bySlug) return new bySlug(problem, idempotencyKey);
  if (status === 401) return new AuthenticationError(problem, idempotencyKey);
  if (status === 403) return new PermissionError(problem, idempotencyKey);
  if (status === 404) return new NotFoundError(problem, idempotencyKey);
  if (status === 409) return new ConflictError(problem, idempotencyKey);
  if (status === 422 || status === 400) return new InvalidRequestError(problem, idempotencyKey);
  if (status >= 500) return new ApiError(problem, idempotencyKey);
  return new EverPayError(problem, idempotencyKey);
}

function toProblem(status: number, body: unknown): Problem {
  if (body && typeof body === "object" && "slug" in body) {
    const b = body as Problem;
    return { ...b, status: typeof b.status === "number" ? b.status : status };
  }
  const slug = status >= 500 ? "internal_error" : `http_${status}`;
  return {
    type: `https://pay-app.ever.co/errors/${slug}`,
    title: slug.replace(/_/g, " "),
    status,
    detail: typeof body === "string" && body ? body.slice(0, 500) : `HTTP ${status}`,
    slug,
  };
}
