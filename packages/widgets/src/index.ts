// SPDX-License-Identifier: Apache-2.0
/**
 * `@ever-pay/widgets` — web components built once in Solid and registered as custom elements via
 * `solid-element` (Shadow DOM), so React, Vue or plain HTML embed them with a tag. Importing this
 * module registers all five; each also ships as its own file (`dist/ticker.js`, …) that registers
 * only itself. The Solid components are exported for Solid hosts.
 */

import { defineCharges } from "./charges";
import { defineConnect } from "./connect";
import { defineSaveMethod } from "./save-method";
import { defineStatement } from "./statement";
import { defineTicker } from "./ticker";

export { Charges, type ChargesProps, defineCharges } from "./charges";
export { authHeaders, credentialProblem, safeHref, type WidgetAuth } from "./common";
export { Connect, type ConnectProps, defineConnect } from "./connect";
export { defineSaveMethod, SaveMethod, type SaveMethodProps } from "./save-method";
export { defineStatement, type StatementProps, StatementView } from "./statement";
export {
  buildStatement,
  hoursText,
  type Statement,
  statementCsv,
  windowBounds,
} from "./statement-data";
export { defineTicker, Ticker, type TickerProps } from "./ticker";

/** Registers every widget under its default tag. */
export function defineAll(): void {
  defineTicker();
  defineConnect();
  defineSaveMethod();
  defineCharges();
  defineStatement();
}
