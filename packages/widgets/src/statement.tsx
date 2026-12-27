// SPDX-License-Identifier: Apache-2.0
/**
 * `<ever-pay-statement party="pye_…|pyr_…" window="2026-10">` — hours by flow and rate for a
 * month, with a CSV download.
 */

import { listAll } from "@ever-pay/api-client";
import type { Charge, Flow, List, Payee, Payer } from "@ever-pay/api-client/types";
import { formatMinor } from "@ever-pay/kit/format";
import { customElement } from "solid-element";
import { createResource, For, Show } from "solid-js";
import { api, BASE_CSS, type WidgetAuth } from "./common";
import { buildStatement, hoursText, type Statement, statementCsv } from "./statement-data";

export interface StatementProps extends WidgetAuth {
  party: string;
  window: string;
  theme: string;
}

function thisMonth(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
}

export function StatementView(props: StatementProps) {
  const window = () => props.window || thisMonth();
  const [statement, { refetch }] = createResource(
    () => (props.party ? ([props.party, window()] as const) : null),
    async ([party, win]): Promise<Statement> => {
      const isPayer = party.startsWith("pyr_");
      const base = `/v1/${isPayer ? "payers" : "payees"}/${encodeURIComponent(party)}`;
      const charges = await listAll(
        (cursor) =>
          api<List<Charge>>(
            props,
            "GET",
            `${base}/charges?limit=100${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ""}`,
          ),
        2000,
      );
      const flows = new Map<string, Flow>();
      const names = new Map<string, string>();
      await Promise.all(
        [...new Set(charges.map((c) => c.flow))].map(async (id) => {
          try {
            const f = await api<Flow>(props, "GET", `/v1/flows/${encodeURIComponent(id)}`);
            flows.set(id, f);
            const other = isPayer ? `/v1/payees/${f.payee}` : `/v1/payers/${f.payer}`;
            const party = await api<Payee | Payer>(props, "GET", other).catch(() => null);
            if (party) names.set(id, party.name);
          } catch {
            // a flow we cannot read still shows its charges
          }
        }),
      );
      return buildStatement(win, charges, flows, (c) => names.get(c.flow) ?? c.flow);
    },
  );

  const download = (st: Statement) => {
    const url = URL.createObjectURL(new Blob([statementCsv(st)], { type: "text/csv" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = `ever-pay-statement-${st.window}.csv`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  return (
    <>
      <style>{`${BASE_CSS}.head{display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px}p{margin:0}`}</style>
      <div class="box">
        <Show
          when={statement()}
          fallback={<p class="muted">{statement.error ? "" : "Loading…"}</p>}
        >
          {(st) => (
            <>
              <div class="head">
                <p class="label">Statement for {st().window}</p>
                <button type="button" onClick={() => download(st())}>
                  Download CSV
                </button>
              </div>
              <Show
                when={st().lines.length > 0}
                fallback={<p class="muted">No charges in this month.</p>}
              >
                <table>
                  <caption class="sr">Hours by flow and rate</caption>
                  <thead>
                    <tr>
                      <th scope="col">With</th>
                      <th scope="col">Rate</th>
                      <th scope="col" class="r">
                        Time
                      </th>
                      <th scope="col" class="r">
                        Charged
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    <For each={st().lines}>
                      {(line) => (
                        <tr>
                          <td>{line.counterparty}</td>
                          <td class="num">{line.rate}</td>
                          <td class="r num">{hoursText(line.seconds)}</td>
                          <td class="r num">{formatMinor(line.amountMinor, st().currency)}</td>
                        </tr>
                      )}
                    </For>
                    <tr>
                      <td>Total</td>
                      <td />
                      <td class="r num">{hoursText(st().totalSeconds)}</td>
                      <td class="r num">{formatMinor(st().totalMinor, st().currency)}</td>
                    </tr>
                  </tbody>
                </table>
              </Show>
            </>
          )}
        </Show>
        <Show when={statement.error}>
          <p class="err" role="alert">
            {statement.error instanceof Error ? statement.error.message : "Could not load."}
          </p>
          <button type="button" onClick={() => void refetch()}>
            Try again
          </button>
        </Show>
      </div>
    </>
  );
}

export function defineStatement(tag = "ever-pay-statement"): void {
  if (typeof customElements !== "undefined" && !customElements.get(tag)) {
    customElement(
      tag,
      {
        party: "",
        window: "",
        theme: "",
        publishableKey: "",
        clientSecret: "",
        baseUrl: "",
        portalLink: "",
      },
      StatementView,
    );
  }
}
