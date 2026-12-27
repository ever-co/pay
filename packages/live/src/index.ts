// SPDX-License-Identifier: Apache-2.0
/**
 * `@ever-pay/live` — the live stream client and the ticker without network traffic (doc 09 §3).
 * Framework-free; Solid bindings are in `@ever-pay/live/solid`.
 */

export { LiveHub, type LiveHubOptions } from "./hub";
export {
  type LiveState,
  type LiveStatus,
  SseConnection,
  type SseMessage,
  type SseOptions,
  SseParser,
} from "./sse";
export {
  displayMinor,
  earnedNano,
  nextChangeInNs,
  type PreparedSync,
  prepareSync,
  residueNano,
  stopsAtClient,
} from "./ticker";
export { EarnedTotal } from "./total";
