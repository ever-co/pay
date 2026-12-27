// SPDX-License-Identifier: Apache-2.0
/**
 * `<ever-pay-charges party="pyr_…|pye_…">` — for a payer, the *next charge: $X at hh:mm ·
 * charged today · this week* card (never a draining counter, doc 10 §3); for a payee, *charged so
 * far · in your Stripe balance (as of …)* (Stripe's own figures, labelled as such). Then the list.
 */

import type { Charge, List, PayeeBalance, Payer } from "@ever-pay/api-client/types";
import {
  chargeKindText,
  chargeStatusText,
  nextChargeText,
  PROVIDER_FIGURES_NOTE,
} from "@ever-pay/kit/copy";
import { formatAsOf, formatInstant, formatMoney } from "@ever-pay/kit/format";
import { customElement } from "solid-element";
import { createResource, For, Show } from "solid-js";
import { api, BASE_CSS, type WidgetAuth } from "./common";

export interface ChargesProps extends WidgetAuth {
  party: string;
  limit: string;
  theme: string;
}

interface View {
  payer?: Payer;
  balance?: PayeeBalance;
  charges: Charge[];
}

export function Charges(props: ChargesProps) {
  const [view, { refetch }] = createResource(
    () => props.party || null,
    async (party): Promise<View> => {
      const isPayer = party.startsWith("pyr_");
      const base = `/v1/${isPayer ? "payers" : "payees"}/${encodeURIComponent(party)}`;
      const limit = Number(props.limit) || 10;
      const [head, list] = await Promise.all([
        isPayer
          ? api<Payer>(props, "GET", base).then((payer) => ({ payer }))
          : api<PayeeBalance>(props, "GET", `${base}/balance`).then((balance) => ({ balance })),
        api<List<Charge>>(props, "GET", `${base}/charges?limit=${limit}`),
      ]);
      return { ...head, charges: list.data.filter((c) => c.kind !== "authorize") };
    },
  );

  return (
    <>
      <style>{`${BASE_CSS}.big{font-size:20px;font-weight:600;margin:2px 0}.grid{display:flex;gap:24px;flex-wrap:wrap;margin-bottom:12px}p{margin:0}`}</style>
      <div class="box">
        <Show when={view()} fallback={<p class="muted">{view.error ? "" : "Loading…"}</p>}>
          {(v) => (
            <>
              <Show when={v().payer}>
                {(payer) => (
                  <div class="grid">
                    <div>
                      <p class="label">Next charge</p>
                      <p class="big num">{nextChargeText(payer().charges.next)}</p>
                    </div>
                    <div>
                      <p class="label">Charged today</p>
                      <p class="big num">{formatMoney(payer().charges.today)}</p>
                    </div>
                    <div>
                      <p class="label">This week</p>
                      <p class="big num">{formatMoney(payer().charges.this_week)}</p>
                    </div>
                  </div>
                )}
              </Show>
              <Show when={v().balance}>
                {(b) => (
                  <div class="grid">
                    <div>
                      <p class="label">Charged so far</p>
                      <p class="big num">{formatMoney(b().charged)}</p>
                    </div>
                    <Show when={b().provider_balance}>
                      {(pb) => (
                        <div>
                          <p class="label">In your Stripe balance</p>
                          <p class="big num">
                            {formatMoney(pb().available)} <span class="muted">available</span>
                          </p>
                          <p class="muted num">
                            {formatMoney(pb().pending)} pending · {formatAsOf(pb().as_of)}
                          </p>
                          <p class="muted">{PROVIDER_FIGURES_NOTE}</p>
                        </div>
                      )}
                    </Show>
                  </div>
                )}
              </Show>
              <Show when={v().charges.length > 0} fallback={<p class="muted">No charges yet.</p>}>
                <table>
                  <caption class="sr">Charges</caption>
                  <thead>
                    <tr>
                      <th scope="col">When</th>
                      <th scope="col">What</th>
                      <th scope="col">Status</th>
                      <th scope="col" class="r">
                        Amount
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    <For each={v().charges}>
                      {(c) => (
                        <tr>
                          <td class="num">{formatInstant(c.created)}</td>
                          <td>{chargeKindText(c.kind)}</td>
                          <td>{chargeStatusText(c.status)}</td>
                          <td class="r num">{formatMoney(c.amount)}</td>
                        </tr>
                      )}
                    </For>
                  </tbody>
                </table>
              </Show>
            </>
          )}
        </Show>
        <Show when={view.error}>
          <p class="err" role="alert">
            {view.error instanceof Error ? view.error.message : "Could not load."}
          </p>
          <button type="button" onClick={() => void refetch()}>
            Try again
          </button>
        </Show>
      </div>
    </>
  );
}

export function defineCharges(tag = "ever-pay-charges"): void {
  if (typeof customElements !== "undefined" && !customElements.get(tag)) {
    customElement(
      tag,
      {
        party: "",
        limit: "",
        theme: "",
        publishableKey: "",
        clientSecret: "",
        baseUrl: "",
        portalLink: "",
      },
      Charges,
    );
  }
}
