// SPDX-License-Identifier: Apache-2.0
/**
 * A month's statement — hours by flow and rate — built from the party's charges in that window.
 * The MVP surface has no statements route, so this derives it: each succeeded capture or charge
 * carries the block it paid for, and the block's length is the time worked in it. Refunds
 * subtract. Exact: amounts in `bigint` minor units,
 * durations in `bigint` nanoseconds.
 */

import { instantToNs, minorToDecimal, moneyMinor, nsToInstant } from "@ever-pay/api-client";
import type { Charge, Flow } from "@ever-pay/api-client/types";

export interface StatementLine {
  flow: string;
  counterparty: string;
  rate: string;
  seconds: bigint;
  amountMinor: bigint;
  charges: number;
}

export interface Statement {
  window: string;
  from: string;
  through: string;
  currency: string;
  lines: StatementLine[];
  totalSeconds: bigint;
  totalMinor: bigint;
}

/** `2026-10` → the month's bounds in the viewer's time zone, as instants. */
export function windowBounds(window: string): { from: bigint; through: bigint } {
  const m = /^(\d{4})-(\d{2})$/.exec(window);
  if (!m) throw new RangeError(`window must be YYYY-MM, got ${window}`);
  const y = Number(m[1]);
  const mo = Number(m[2]) - 1;
  const from = BigInt(new Date(y, mo, 1).getTime()) * 1_000_000n;
  const through = BigInt(new Date(y, mo + 1, 1).getTime()) * 1_000_000n;
  return { from, through };
}

export function buildStatement(
  window: string,
  charges: Charge[],
  flows: Map<string, Pick<Flow, "id" | "rate">>,
  names: (charge: Charge) => string,
): Statement {
  const { from, through } = windowBounds(window);
  const lines = new Map<string, StatementLine>();
  let currency = "USD";
  for (const c of charges) {
    if (c.status !== "succeeded" || c.kind === "authorize") continue;
    const end = instantToNs(c.block.through);
    if (end <= from || end > through) continue;
    currency = c.amount.currency;
    const flow = flows.get(c.flow);
    const line =
      lines.get(c.flow) ??
      ({
        flow: c.flow,
        counterparty: names(c),
        rate: flow ? `${flow.rate.amount} ${flow.rate.currency} per ${flow.rate.per}` : "",
        seconds: 0n,
        amountMinor: 0n,
        charges: 0,
      } satisfies StatementLine);
    const span = (end - instantToNs(c.block.from)) / 1_000_000_000n;
    const sign = c.kind === "refund" ? -1n : 1n;
    if (c.kind !== "refund") line.seconds += span;
    line.amountMinor += sign * moneyMinor(c.amount);
    line.charges += 1;
    lines.set(c.flow, line);
  }
  const list = [...lines.values()].sort((a, b) => (a.amountMinor < b.amountMinor ? 1 : -1));
  return {
    window,
    from: nsToInstant(from),
    through: nsToInstant(through),
    currency,
    lines: list,
    totalSeconds: list.reduce((s, l) => s + l.seconds, 0n),
    totalMinor: list.reduce((s, l) => s + l.amountMinor, 0n),
  };
}

/** `h:mm:ss` for a duration in seconds. */
export function hoursText(seconds: bigint): string {
  const h = seconds / 3600n;
  const m = (seconds % 3600n) / 60n;
  const s = seconds % 60n;
  return `${h}:${m.toString().padStart(2, "0")}:${s.toString().padStart(2, "0")}`;
}

function csvCell(value: string): string {
  return /[",\n]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

/** The statement as CSV (exact decimal amounts; hours as h:mm:ss). */
export function statementCsv(st: Statement): string {
  const rows = [
    ["flow", "counterparty", "rate", "time", "charges", `amount_${st.currency.toLowerCase()}`],
    ...st.lines.map((l) => [
      l.flow,
      l.counterparty,
      l.rate,
      hoursText(l.seconds),
      String(l.charges),
      minorToDecimal(l.amountMinor, st.currency),
    ]),
    ["total", "", "", hoursText(st.totalSeconds), "", minorToDecimal(st.totalMinor, st.currency)],
  ];
  return `${rows.map((r) => r.map(csvCell).join(",")).join("\n")}\n`;
}
