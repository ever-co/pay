// SPDX-License-Identifier: Apache-2.0
// @ever-pay/sdk — the Ever Pay TypeScript SDK.
//
//   import EverPay from "@ever-pay/sdk";
//   const pay = new EverPay(process.env.EVER_PAY_KEY!);
//   const flow = await pay.flows.open({ payer, payee, rate: { amount: "120.00", currency: "USD", per: "hour" } });

import { EverPay } from "./client.ts";

export * from "./client.ts";
export * from "./errors.ts";
export {
  API_VERSION,
  type ClientOptions,
  DEFAULT_BASE_URL,
  InvalidIdError,
  isValidId,
  newIdempotencyKey,
  PagePromise,
  type Path,
  type RequestOptions,
  Transport,
} from "./http.ts";
export {
  type LiveHandlers,
  type LiveOptions,
  type LiveSubscription,
  type SseFrame,
  SseParser,
} from "./live.ts";
export * from "./ticker.ts";
export type * from "./types.ts";
export {
  type BodyLike,
  DEFAULT_TOLERANCE_SECONDS,
  type HeadersLike,
  MIN_SECRET_BYTES,
  sign,
  type VerifyOptions,
  verify,
  WebhookVerificationError,
} from "./webhooks.ts";

export default EverPay;
