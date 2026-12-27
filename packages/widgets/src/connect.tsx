// SPDX-License-Identifier: Apache-2.0
/**
 * `<ever-pay-connect payee="pye_…">` — the *Connect your Stripe account* button (Stripe Connect
 * Standard OAuth, or the fake rail's hosted page in test mode), then the connect status and a link
 * to the payee's own Stripe dashboard.
 */

import type { ConnectSession, Payee } from "@ever-pay/api-client/types";
import { connectStatusText, STRIPE_DASHBOARD_LINE } from "@ever-pay/kit/copy";
import { customElement } from "solid-element";
import { createResource, createSignal, Show } from "solid-js";
import { api, BASE_CSS, goTo, safeHref, type WidgetAuth } from "./common";

export interface ConnectProps extends WidgetAuth {
  payee: string;
  returnUrl: string;
  theme: string;
}

export function Connect(props: ConnectProps) {
  const [payee, { refetch }] = createResource(
    () => props.payee || null,
    (id) => api<Payee>(props, "GET", `/v1/payees/${encodeURIComponent(id)}`),
  );
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  async function connect() {
    setBusy(true);
    setError(null);
    try {
      const session = await api<ConnectSession>(
        props,
        "POST",
        `/v1/payees/${encodeURIComponent(props.payee)}/connect/sessions`,
        { return_url: props.returnUrl || location.href },
      );
      goTo(session.url);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  }

  return (
    <>
      <style>{BASE_CSS}</style>
      <div class="box">
        <Show when={payee()} fallback={<p class="muted">{payee.error ? "" : "Loading…"}</p>}>
          {(p) => (
            <Show
              when={p().connect.status === "connected"}
              fallback={
                <div>
                  <p class="label">Stripe account</p>
                  <p style={{ margin: "4px 0 10px" }}>{connectStatusText(p().connect.status)}</p>
                  <button
                    type="button"
                    class="primary"
                    disabled={busy()}
                    onClick={() => void connect()}
                  >
                    {p().connect.status === "needs_connect"
                      ? "Connect your Stripe account"
                      : "Reconnect your Stripe account"}
                  </button>
                </div>
              }
            >
              <p class="label">Stripe account</p>
              <p style={{ margin: "4px 0" }}>Connected</p>
              <p class="muted">{STRIPE_DASHBOARD_LINE}</p>
              <Show when={safeHref(p().connect.dashboard_url)}>
                {(url) => (
                  <p style={{ "margin-top": "8px" }}>
                    <a
                      href={url()}
                      target="_blank"
                      rel="noopener"
                      style={{ color: "var(--ever-pay-accent)" }}
                    >
                      Open your Stripe dashboard
                    </a>
                  </p>
                )}
              </Show>
            </Show>
          )}
        </Show>
        <Show when={error() || payee.error}>
          <p class="err" role="alert">
            {error() ?? (payee.error instanceof Error ? payee.error.message : "Could not load.")}
          </p>
          <button type="button" onClick={() => void refetch()}>
            Try again
          </button>
        </Show>
      </div>
    </>
  );
}

export function defineConnect(tag = "ever-pay-connect"): void {
  if (typeof customElements !== "undefined" && !customElements.get(tag)) {
    customElement(
      tag,
      {
        payee: "",
        returnUrl: "",
        theme: "",
        publishableKey: "",
        clientSecret: "",
        baseUrl: "",
        portalLink: "",
      },
      Connect,
    );
  }
}
