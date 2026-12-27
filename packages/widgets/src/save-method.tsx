// SPDX-License-Identifier: Apache-2.0
/**
 * `<ever-pay-save-method payer="pyr_…">` — save a card or a US bank account once. The card or
 * bank details are typed into the rail's hosted fields on Ever Pay's hosted page, never into this
 * widget's DOM; each saved method shows its mandate text verbatim, with remove.
 */

import type { List, PaymentMethod, SetupSession } from "@ever-pay/api-client/types";
import { methodLabel } from "@ever-pay/kit/copy";
import { customElement } from "solid-element";
import { createResource, createSignal, For, Show } from "solid-js";
import { api, BASE_CSS, goTo, type WidgetAuth } from "./common";

export interface SaveMethodProps extends WidgetAuth {
  payer: string;
  returnUrl: string;
  /** `card` (default), `us_bank_account`, or `both`. */
  kinds: string;
  theme: string;
}

export function SaveMethod(props: SaveMethodProps) {
  const path = () => `/v1/payers/${encodeURIComponent(props.payer)}`;
  const [methods, { refetch }] = createResource(
    () => props.payer || null,
    () => api<List<PaymentMethod>>(props, "GET", `${path()}/payment_methods`),
  );
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  async function save(kind: "card" | "us_bank_account") {
    setBusy(true);
    setError(null);
    try {
      const session = await api<SetupSession>(
        props,
        "POST",
        `${path()}/payment_methods/setup_session`,
        {
          kind,
          return_url: props.returnUrl || location.href,
        },
      );
      goTo(session.url);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  }

  async function remove(pm: PaymentMethod) {
    if (
      !confirm(`Remove ${methodLabel(pm)}? Flows that use it pause until another method is saved.`)
    )
      return;
    setBusy(true);
    try {
      await api(props, "DELETE", `${path()}/payment_methods/${encodeURIComponent(pm.id)}`);
      await refetch();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  const kinds = () =>
    props.kinds === "both" ? ["card", "us_bank_account"] : [props.kinds || "card"];

  return (
    <>
      <style>{`${BASE_CSS}details{margin-top:6px}summary{cursor:pointer;font-size:12px;color:var(--ever-pay-muted)}.m{padding:8px 0;border-bottom:1px solid var(--ever-pay-border)}.row{display:flex;gap:8px;flex-wrap:wrap;margin-top:12px}`}</style>
      <div class="box">
        <p class="label">Saved payment methods</p>
        <Show when={methods()} fallback={<p class="muted">{methods.error ? "" : "Loading…"}</p>}>
          {(list) => (
            <Show when={list().data.length > 0} fallback={<p class="muted">None saved yet.</p>}>
              <For each={list().data}>
                {(pm) => (
                  <div class="m">
                    <div
                      style={{ display: "flex", "justify-content": "space-between", gap: "8px" }}
                    >
                      <span>{methodLabel(pm)}</span>
                      <button type="button" disabled={busy()} onClick={() => void remove(pm)}>
                        Remove
                      </button>
                    </div>
                    <Show when={pm.mandate}>
                      {(m) => (
                        <details>
                          <summary>The authorization you gave</summary>
                          <p class="muted" style={{ "white-space": "pre-line" }}>
                            {m().text}
                          </p>
                        </details>
                      )}
                    </Show>
                  </div>
                )}
              </For>
            </Show>
          )}
        </Show>
        <div class="row">
          <For each={kinds()}>
            {(kind) => (
              <button
                type="button"
                class="primary"
                disabled={busy()}
                onClick={() => void save(kind as "card")}
              >
                {kind === "us_bank_account" ? "Save a bank account" : "Save a card"}
              </button>
            )}
          </For>
        </div>
        <Show when={error() || methods.error}>
          <p class="err" role="alert">
            {error() ??
              (methods.error instanceof Error ? methods.error.message : "Could not load.")}
          </p>
        </Show>
      </div>
    </>
  );
}

export function defineSaveMethod(tag = "ever-pay-save-method"): void {
  if (typeof customElements !== "undefined" && !customElements.get(tag)) {
    customElement(
      tag,
      {
        payer: "",
        returnUrl: "",
        kinds: "",
        theme: "",
        publishableKey: "",
        clientSecret: "",
        baseUrl: "",
        portalLink: "",
      },
      SaveMethod,
    );
  }
}
