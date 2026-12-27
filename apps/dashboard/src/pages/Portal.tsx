// SPDX-License-Identifier: Apache-2.0
/**
 * `/p/portal` — a payee's or a payer's own view, reached from a link the integrator sent
 * (`POST /v1/payees/{id}/portal_sessions`). The server consumes `?token=` and sets a scoped,
 * read-only session; when the page is served with the credential still in the address (the dev
 * mock, or a server that serves the page directly), the page exchanges it itself and drops it from
 * the address bar. Then `GET /v1/portal/state` answers the party's own state document.
 */

import { problemMessage } from "@ever-pay/api-client";
import type { PayeeState, PayerState, PortalState } from "@ever-pay/api-client/types";
import { Alert, Button, EmptyState, Loading, Logo, toggleTheme } from "@ever-pay/kit";
import { createResource, Match, Switch } from "solid-js";
import { PayeeHome } from "../components/PayeeHome";
import { PayerHome } from "../components/PayerHome";
import { api } from "../lib/api";

const CREDENTIAL = "token"; // vocab-ok: the server's query parameter name

async function loadPortal(): Promise<PortalState> {
  const url = new URL(window.location.href);
  const credential = url.searchParams.get(CREDENTIAL);
  if (credential) {
    await api.auth.portal(credential).catch(() => undefined);
    url.searchParams.delete(CREDENTIAL);
    history.replaceState(null, "", `${url.pathname}${url.search}`);
  }
  return api.portal.state();
}

export default function Portal() {
  const [state, { refetch }] = createResource(loadPortal);
  const isPayee = (s: PortalState | undefined): s is PayeeState => s?.object === "payee_state";
  const isPayer = (s: PortalState | undefined): s is PayerState => s?.object === "payer_state";
  // The other party's name is not in the state document: say it in words.
  const clientName = () => "your client";
  const payeeName = () => "the payee";

  return (
    <div class="min-h-screen">
      <header class="flex items-center justify-between border-b border-border px-4 py-3 sm:px-6">
        <div class="flex items-center gap-2">
          <Logo />
        </div>
        <Button
          variant="ghost"
          size="sm"
          onClick={toggleTheme}
          aria-label="Switch between dark and light"
        >
          Theme
        </Button>
      </header>
      <main class="mx-auto w-full max-w-5xl px-4 py-6 sm:px-6">
        <Switch>
          <Match when={state.error && !state.latest}>
            <EmptyState
              title="This link has expired"
              description={`${problemMessage(state.error)} Ask the business that sent it for a new one.`}
            />
          </Match>
          <Match when={isPayee(state.latest) && state.latest}>
            {(s) => (
              <PayeeHome
                self
                readOnly
                data={{
                  payee: (s() as PayeeState).payee,
                  balance: (s() as PayeeState).balance,
                  flows: (s() as PayeeState).flows,
                  charges: (s() as PayeeState).charges ?? [],
                }}
                refetch={() => void refetch()}
                payerName={clientName}
              />
            )}
          </Match>
          <Match when={isPayer(state.latest) && state.latest}>
            {(s) => (
              <PayerHome
                self
                readOnly
                data={{
                  payer: (s() as PayerState).payer,
                  flows: (s() as PayerState).flows,
                  charges: (s() as PayerState).charges ?? [],
                  mandates: (s() as PayerState).mandates ?? [],
                }}
                refetch={() => void refetch()}
                payeeName={payeeName}
              />
            )}
          </Match>
          <Match when={state.loading}>
            <Loading />
          </Match>
        </Switch>
        <Alert tone="info" role="note" class="mt-8">
          This is a read-only view. To change a payment method or a flow, ask the business that sent
          you the link.
        </Alert>
      </main>
    </div>
  );
}
