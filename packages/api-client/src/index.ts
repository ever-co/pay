// SPDX-License-Identifier: Apache-2.0
/**
 * `@ever-pay/api-client` — a typed `fetch` client for the Ever Pay MVP API. The dev mock is a
 * separate entry (`@ever-pay/api-client/mock`) so it never reaches a production bundle.
 */

export {
  type CallOptions,
  createAdminClient,
  createClient,
  type EverPayAdminClient,
  type EverPayClient,
} from "./client";
export { currencyExponent, decimalToMinor, minorToDecimal, moneyMinor } from "./decimal";
export {
  buildQuery,
  type ClientOptions,
  createTransport,
  newIdempotencyKey,
  type QueryValue,
  type RequestOptions,
  type Transport,
} from "./http";
export { instantToMs, instantToNs, msToNs, nowNs, nsToInstant, nsToMs } from "./instant";
export { FALLBACK_PIPE_NOTES } from "./notes";
export { listAll, type PageFetcher, Pager, paginate } from "./paginate";
export {
  classifyProblem,
  ERROR_TYPE_BASE,
  EverPayError,
  type ProblemDetails,
  type ProblemKind,
  parseProblem,
  problemMessage,
  unreachableError,
} from "./problem";
export type * from "./types";
