// SPDX-License-Identifier: Apache-2.0
/** The charges and flows tables shared by the payee, payer, flow and portal pages. */

import type { Charge, Flow } from "@ever-pay/api-client/types";
import {
  chargeKindText,
  EarnedTicker,
  formatMoney,
  formatRate,
  InstantText,
  MoneyText,
  nextChargeText,
  Table,
} from "@ever-pay/kit";
import { syncSource } from "@ever-pay/live/solid";
import { type Accessor, createComputed, createMemo, createSignal } from "solid-js";
import { freezeAfter, ingestSyncs, useFlowSync } from "../lib/live";
import { safeUrl } from "../lib/safe-url";
import { ChargeStatusBadge, FlowStatusBadge } from "./common";

export function ChargesTable(props: {
  charges: Charge[];
  caption?: string;
  /** Who the charge was with, for the second column. */
  party?: (c: Charge) => string;
  showAuthorizations?: boolean;
}) {
  const rows = () =>
    props.showAuthorizations ? props.charges : props.charges.filter((c) => c.kind !== "authorize");
  return (
    <Table
      caption={props.caption ?? "Charges"}
      rows={rows()}
      rowKey={(c) => c.id}
      empty={<p class="py-6 text-center text-sm text-muted-foreground">No charges yet.</p>}
      columns={[
        { header: "When", cell: (c) => <InstantText value={c.created} /> },
        ...(props.party ? [{ header: "With", cell: (c: Charge) => props.party?.(c) ?? "" }] : []),
        { header: "What", cell: (c) => chargeKindText(c.kind) },
        { header: "Status", cell: (c) => <ChargeStatusBadge status={c.status} /> },
        { header: "Amount", numeric: true, cell: (c) => <MoneyText money={c.amount} /> },
        {
          header: "Ever fee",
          numeric: true,
          wide: true,
          cell: (c) => <MoneyText money={c.application_fee} />,
        },
        {
          header: "Rail cost",
          wide: true,
          cell: (c) =>
            c.rail_cost ? (
              <span class="money text-muted-foreground">
                {formatMoney(c.rail_cost)}
                {c.rail_cost_paid_by ? `, paid by the ${c.rail_cost_paid_by}` : ""}
              </span>
            ) : (
              <span class="text-muted-foreground">—</span>
            ),
        },
        {
          header: "Receipt",
          wide: true,
          cell: (c) =>
            c.failure ? (
              <span class="text-xs text-destructive">{c.failure.code.replace(/_/g, " ")}</span>
            ) : safeUrl(c.receipt_url) ? (
              <a
                class="text-primary hover:underline"
                href={safeUrl(c.receipt_url) ?? undefined}
                target="_blank"
                rel="noopener"
              >
                Receipt
              </a>
            ) : (
              <span class="text-xs text-muted-foreground">{c.provider_ref ?? ""}</span>
            ),
        },
      ]}
    />
  );
}

/** A flow's earned amount, ticking from the newest sync (row size). */
export function FlowTicker(props: { flow: Flow }) {
  const sync = useFlowSync(() => props.flow.id);
  return (
    <EarnedTicker
      size="row"
      currency={props.flow.rate.currency}
      source={() => {
        const s = sync();
        return s ? syncSource(s) : null;
      }}
      freezeAfter={freezeAfter}
      label={`Earned on ${props.flow.id}`}
    />
  );
}

/**
 * Keeps the rows' order while the pointer is over the list (doc 10 §6: a mis-click on a money
 * page costs money); values still patch in place, new rows go to the end until it leaves.
 */
export function useStableOrder<T>(rows: Accessor<T[]>, key: (row: T) => string) {
  const [hovering, setHovering] = createSignal(false);
  let order: string[] = [];
  const stable = createMemo(() => {
    const list = rows();
    if (!hovering()) {
      order = list.map(key);
      return list;
    }
    const byKey = new Map(list.map((r) => [key(r), r]));
    const kept = order.filter((k) => byKey.has(k)).map((k) => byKey.get(k) as T);
    const added = list.filter((r) => !order.includes(key(r)));
    order = [...order, ...added.map(key)];
    return [...kept, ...added];
  });
  return { rows: stable, setHovering };
}

export function FlowsTable(props: {
  flows: Flow[];
  caption?: string;
  payerName?: (id: string) => string;
  payeeName?: (id: string) => string;
  /** Which party's name to show: the other side of the viewer. */
  show?: "both" | "payer" | "payee";
  ticking?: boolean;
}) {
  // Each row ticks from the newest sync: the REST one now, the stream's as they come.
  createComputed(() => ingestSyncs(props.flows.map((f) => f.sync)));
  const order = useStableOrder(
    () => props.flows,
    (f) => f.id,
  );
  const show = () => props.show ?? "both";
  const who = (f: Flow) => {
    const payer = props.payerName?.(f.payer) ?? f.payer;
    const payee = props.payeeName?.(f.payee) ?? f.payee;
    if (show() === "payer") return payer;
    if (show() === "payee") return payee;
    return `${payer} → ${payee}`;
  };
  return (
    <Table
      caption={props.caption ?? "Flows"}
      rows={order.rows()}
      rowKey={(f) => f.id}
      href={(f) => `/flows/${f.id}`}
      onPointerInside={order.setHovering}
      empty={<p class="py-6 text-center text-sm text-muted-foreground">No flows yet.</p>}
      columns={[
        {
          header: show() === "both" ? "Payer → payee" : show() === "payer" ? "Payer" : "Payee",
          cell: who,
        },
        { header: "Rate", cell: (f) => <span class="money">{formatRate(f.rate)}</span> },
        { header: "State", cell: (f) => <FlowStatusBadge status={f.status} /> },
        ...(props.ticking === false
          ? []
          : [{ header: "Earned", numeric: true, cell: (f: Flow) => <FlowTicker flow={f} /> }]),
        {
          header: "Next charge",
          wide: true,
          cell: (f) => (
            <span class="money text-muted-foreground">{nextChargeText(f.next_charge)}</span>
          ),
        },
      ]}
    />
  );
}
