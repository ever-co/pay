// SPDX-License-Identifier: Apache-2.0
/**
 * `/p/connect/:session` — connecting a payee's Stripe account. On Stripe the session's URL is
 * Stripe's own Connect OAuth page, so this page is the fake rail's stand-in (test mode): one
 * button, then back to the integrator's return URL with a connected state.
 */

import { problemMessage } from "@ever-pay/api-client";
import { Alert, Button, Loading, STRIPE_DASHBOARD_LINE } from "@ever-pay/kit";
import { useParams } from "@solidjs/router";
import { createResource, createSignal, Match, Show, Switch } from "solid-js";
import { api } from "../../lib/api";
import { useGo } from "../../lib/go";
import { HostedFrame, returnTarget } from "./HostedFrame";

export default function HostedConnect() {
  const params = useParams();
  const go = useGo();
  const [session, { mutate }] = createResource(
    () => params.session,
    (id) => api.sessions.retrieve(id),
  );
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const connect = async () => {
    setBusy(true);
    setError(null);
    try {
      const done = await api.sessions.complete(params.session ?? "", {});
      mutate(done);
      const back = returnTarget(done);
      if (back) setTimeout(() => go(back), 1200);
    } catch (e) {
      setError(problemMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <HostedFrame title="Connect a Stripe account" session={session.latest}>
      <Switch>
        <Match when={session.error}>
          <Alert tone="danger">{problemMessage(session.error)}</Alert>
        </Match>
        <Match when={!session.latest}>
          <Loading />
        </Match>
        <Match when={session.latest?.status === "complete"}>
          <Alert tone="success" title="Connected">
            {session.latest?.party.name}'s account is connected. Every second billed to a payer
            lands in it.
            <span class="mt-1 block text-xs">{STRIPE_DASHBOARD_LINE}</span>
          </Alert>
          <Show when={returnTarget(session.latest)}>
            {(back) => (
              <a class="text-sm text-primary hover:underline" href={back()}>
                Continue
              </a>
            )}
          </Show>
        </Match>
        <Match when={session.latest?.status === "expired"}>
          <Alert tone="warning">This link has expired. Go back and start again.</Alert>
        </Match>
        <Match when={session.latest?.rail === "stripe"}>
          <p class="text-sm">
            Connecting happens on Stripe's own page. If you landed here, go back and press connect
            again.
          </p>
        </Match>
        <Match when={session.latest}>
          <p class="text-sm">
            For <strong>{session.latest?.party.name}</strong>. This is the test rail: pressing
            connect creates a pretend Stripe account; no money moves and no Stripe account is made.
          </p>
          <ul class="list-disc space-y-1 pl-5 text-sm text-muted-foreground">
            <li>Every second you work is charged to your client.</li>
            <li>It lands in your own Stripe account.</li>
            <li>
              If a charge fails, your number stops until it is fixed — what you have earned stays
              earned.
            </li>
          </ul>
          <Show when={error()}>
            <Alert tone="danger">{error()}</Alert>
          </Show>
          <Button fullWidth loading={busy()} onClick={() => void connect()}>
            Connect
          </Button>
        </Match>
      </Switch>
    </HostedFrame>
  );
}
