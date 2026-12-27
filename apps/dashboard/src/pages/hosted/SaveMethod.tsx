// SPDX-License-Identifier: Apache-2.0
/**
 * `/p/save-method/:session` — a payer saves a card or a US bank account once. The mandate text is
 * shown verbatim before anything is typed. On Stripe, the details go into Stripe's Payment Element
 * (an iframe from js.stripe.com) with the session's `client_secret`, then the SetupIntent id is
 * sent to `POST /v1/sessions/{id}/complete`. When the bank's check needs a full redirect, Stripe
 * sends the browser back to this page with the SetupIntent's id (and its client secret) in the
 * query: the page finishes the session with that id through the same call (with a way to try
 * again, since that SetupIntent cannot be confirmed twice), and replaces its back/forward history
 * entry with one without the query. On the fake rail (test mode) a plain form takes the test numbers.
 * A bot check (Turnstile) sits where it will go; it is a placeholder.
 */

import { problemMessage } from "@ever-pay/api-client";
import type { HostedSession } from "@ever-pay/api-client/types";
import { Alert, Button, Form, Loading, TextField } from "@ever-pay/kit";
import { useLocation, useNavigate, useParams } from "@solidjs/router";
import {
  createEffect,
  createResource,
  createSignal,
  Match,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import { api } from "../../lib/api";
import { useGo } from "../../lib/go";
import { loadStripe, type StripeElementsLike, type StripeLike } from "../../lib/stripe";
import { checkFailed, HostedFrame, returnTarget } from "./HostedFrame";

/**
 * Stripe's redirect back to this page: the SetupIntent's id and whether the check failed, or
 * `null` when the page was opened normally. Only these two parameters are read.
 */
export function stripeReturn(search: string): { setupIntent: string; failed: boolean } | null {
  const q = new URLSearchParams(search);
  const setupIntent = q.get("setup_intent");
  if (!setupIntent) return null;
  return { setupIntent, failed: checkFailed(q.get("redirect_status")) };
}

export default function HostedSaveMethod() {
  const params = useParams();
  const location = useLocation();
  const navigate = useNavigate();
  const go = useGo();
  const [session, { mutate }] = createResource(
    () => params.session,
    (id) => api.sessions.retrieve(id),
  );
  const bank = () => session.latest?.method_kind === "us_bank_account";
  const finished = (done: HostedSession) => {
    mutate(done);
    const back = returnTarget(done);
    if (back) setTimeout(() => go(back), 1500);
  };

  // read once: the query (which carries the SetupIntent's client secret) is dropped on mount
  const returned = stripeReturn(location.search);
  const [resuming, setResuming] = createSignal(returned !== null && !returned.failed);
  const [returnError, setReturnError] = createSignal<string | null>(
    returned?.failed ? "Your bank's security check did not go through. Try again." : null,
  );
  // finishing failed after Stripe saved it: only `complete` again can help, not the form
  const [stuck, setStuck] = createSignal<string | null>(null);
  onMount(() => {
    if (location.search) navigate(location.pathname, { replace: true, scroll: false });
  });
  const finishReturned = (s: HostedSession, setupIntent: string) => {
    setStuck(null);
    setResuming(true);
    api.sessions
      .complete(s.id, { setup_intent: setupIntent })
      .then(finished, (e: unknown) => setStuck(problemMessage(e)))
      .finally(() => setResuming(false));
  };
  let resumed = false;
  createEffect(() => {
    if (!returned || !resuming() || resumed || session.error) return;
    const s = session.latest;
    if (!s) return;
    resumed = true;
    if (s.status !== "open" || s.rail !== "stripe") {
      setResuming(false);
      return;
    }
    finishReturned(s, returned.setupIntent);
  });

  return (
    <HostedFrame title={bank() ? "Save a bank account" : "Save a card"} session={session.latest}>
      <Switch>
        <Match when={session.error}>
          <Alert tone="danger">{problemMessage(session.error)}</Alert>
        </Match>
        <Match when={!session.latest}>
          <Loading />
        </Match>
        <Match when={session.latest?.status === "complete"}>
          <Alert tone="success" title="Saved">
            It is saved for {session.latest?.party.name}. Nothing has been charged yet.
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
        <Match when={resuming()}>
          <Loading label="Finishing" />
        </Match>
        <Match when={stuck() !== null && session.latest}>
          {(s) => (
            <>
              <Alert tone="danger">{stuck()}</Alert>
              <Button
                fullWidth
                onClick={() => returned && finishReturned(s(), returned.setupIntent)}
              >
                Try again
              </Button>
            </>
          )}
        </Match>
        <Match when={session.latest}>
          {(s) => (
            <>
              <p class="text-sm">
                For <strong>{s().party.name}</strong>.
              </p>
              <Show when={returnError()}>
                {(message) => <Alert tone="danger">{message()}</Alert>}
              </Show>
              <Show when={s().mandate_text}>
                {(text) => (
                  <section
                    aria-labelledby="mandate-title"
                    class="rounded-lg border border-border bg-surface-secondary p-3"
                  >
                    <h2 id="mandate-title" class="text-xs font-medium text-muted-foreground">
                      By saving, you agree to this
                    </h2>
                    <p class="mt-1 whitespace-pre-line text-sm">{text()}</p>
                  </section>
                )}
              </Show>
              <Show
                when={s().rail === "stripe" && s().stripe}
                fallback={<FakeForm session={s()} bank={bank()} onDone={finished} />}
              >
                {(stripe) => (
                  <StripeForm
                    session={s()}
                    publishableKey={stripe().publishable_key}
                    clientSecret={stripe().client_secret}
                    account={stripe().account ?? null}
                    onAttempt={() => setReturnError(null)}
                    onDone={finished}
                  />
                )}
              </Show>
              {/* Turnstile goes here (bot check before a method is saved); a placeholder. */}
              <div data-turnstile-placeholder class="hidden" aria-hidden="true" />
            </>
          )}
        </Match>
      </Switch>
    </HostedFrame>
  );
}

function FakeForm(props: {
  session: HostedSession;
  bank: boolean;
  onDone: (s: HostedSession) => void;
}) {
  const [number, setNumber] = createSignal("");
  const [expMonth, setExpMonth] = createSignal("12");
  const [expYear, setExpYear] = createSignal(String(new Date().getFullYear() + 4));
  const [account, setAccount] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const body = props.bank
        ? { bank_account: { account_number: account().replace(/\s+/g, "") } }
        : {
            card: {
              number: number().replace(/\s+/g, ""),
              exp_month: Number(expMonth()),
              exp_year: Number(expYear()),
            },
          };
      props.onDone(await api.sessions.complete(props.session.id, body));
    } catch (e) {
      setError(problemMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Form onSubmit={() => void submit()}>
      <p class="text-xs text-muted-foreground">
        Test rail: no real card or bank account is used.{" "}
        {props.bank
          ? "Any account number of 4 to 17 digits works, for example 000123456789."
          : "4242 4242 4242 4242 is saved; 4000 0000 0000 0002 is declined; 4000 0027 6000 3184 asks for confirmation; 4000 0000 0000 0077 (prepaid) is refused."}
      </p>
      <Show
        when={props.bank}
        fallback={
          <>
            <TextField
              label="Card number"
              value={number()}
              onChange={setNumber}
              inputMode="numeric"
              autocomplete="cc-number"
            />
            <div class="grid grid-cols-2 gap-3">
              <TextField
                label="Expiry month"
                value={expMonth()}
                onChange={setExpMonth}
                inputMode="numeric"
                autocomplete="cc-exp-month"
              />
              <TextField
                label="Expiry year"
                value={expYear()}
                onChange={setExpYear}
                inputMode="numeric"
                autocomplete="cc-exp-year"
              />
            </div>
          </>
        }
      >
        <TextField
          label="Account number"
          value={account()}
          onChange={setAccount}
          inputMode="numeric"
        />
      </Show>
      <Show when={error()}>
        <Alert tone="danger">{error()}</Alert>
      </Show>
      <Button type="submit" fullWidth loading={busy()}>
        {props.bank ? "Save bank account" : "Save card"}
      </Button>
    </Form>
  );
}

function StripeForm(props: {
  session: HostedSession;
  publishableKey: string;
  clientSecret: string;
  account: string | null;
  onAttempt: () => void;
  onDone: (s: HostedSession) => void;
}) {
  let mountPoint: HTMLDivElement | undefined;
  const [ready, setReady] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  let stripe: StripeLike | null = null;
  let elements: StripeElementsLike | null = null;
  let element: { destroy(): void } | null = null;
  // a SetupIntent Stripe already confirmed cannot be confirmed again: a retry only finishes it
  let confirmed: string | null = null;

  onMount(async () => {
    try {
      stripe = await loadStripe(props.publishableKey, props.account);
      elements = stripe.elements({
        clientSecret: props.clientSecret,
        appearance: {
          theme: document.documentElement.classList.contains("light") ? "stripe" : "night",
        },
      });
      const payment = elements.create("payment");
      if (mountPoint) payment.mount(mountPoint);
      element = payment;
      setReady(true);
    } catch (e) {
      setError(problemMessage(e));
    }
  });
  onCleanup(() => element?.destroy());

  const submit = async () => {
    if (!stripe || !elements) return;
    props.onAttempt();
    setBusy(true);
    setError(null);
    try {
      if (!confirmed) {
        const checked = await elements.submit();
        if (checked.error) throw new Error(checked.error.message ?? "Check the details.");
        const result = await stripe.confirmSetup({
          elements,
          redirect: "if_required",
          confirmParams: { return_url: window.location.href },
        });
        if (result.error) throw new Error(result.error.message ?? "Stripe could not save it.");
        confirmed = result.setupIntent?.id ?? null;
        if (!confirmed) throw new Error("Stripe did not confirm it. Try again.");
      }
      props.onDone(await api.sessions.complete(props.session.id, { setup_intent: confirmed }));
    } catch (e) {
      setError(problemMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Form onSubmit={() => void submit()}>
      <div ref={mountPoint} class="min-h-24" />
      <Show when={error()}>
        <Alert tone="danger">{error()}</Alert>
      </Show>
      <Button type="submit" fullWidth loading={busy()} disabled={!ready()}>
        Save
      </Button>
    </Form>
  );
}
