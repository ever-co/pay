// SPDX-License-Identifier: Apache-2.0
/**
 * Sign in with each provider the deployment offers (`GET /v1/meta` `sign_in_providers`, in its
 * order: Ever ID first unless the server's switch says otherwise), or — when this deployment has
 * `EVER_PAY_DEV_LOGIN=1` (`dev_login`) — with an email, no password (self-host, local). A server
 * that predates `sign_in_providers` offers its one provider at `/auth/login`. Under them, the
 * operator's own Terms and Privacy Policy, when the deployment names them.
 */

import { problemMessage, type SignInProvider } from "@ever-pay/api-client";
import { Alert, Button, Card, CardContent, Form, Logo, TextField } from "@ever-pay/kit";
import { useNavigate, useSearchParams } from "@solidjs/router";
import { createResource, createSignal, For, type JSX, Show } from "solid-js";
import { api, setSessionEnded } from "../lib/api";
import { hub } from "../lib/live";
import { useSession } from "../lib/session";

export default function SignIn() {
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const session = useSession();
  const [meta] = createResource(() => api.meta.retrieve().catch(() => null));
  const [email, setEmail] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const returnTo = () => {
    const r = typeof params.return_to === "string" ? params.return_to : "/";
    return r.startsWith("/") && !r.startsWith("//") ? r : "/";
  };
  const devLogin = () => meta()?.dev_login === true || meta()?.sign_in === "dev";
  /** The sign-in buttons, in order. None while `meta` loads, so no button flashes and changes. */
  const buttons = (): { text: string; path: string }[] => {
    const m = meta();
    if (m === undefined) return [];
    // the server did not answer: `/auth/login` starts whichever provider it offers
    if (m === null) return [{ text: "Sign in", path: "/auth/login" }];
    const offered: SignInProvider[] =
      m.sign_in_providers ??
      (m.sign_in === undefined || m.sign_in === "rauthy"
        ? [{ id: "rauthy", label: "Rauthy", login_url: "/auth/login" }]
        : []);
    return offered.map((p) => ({ text: `Sign in with ${p.label}`, path: p.login_url }));
  };

  const submit = async () => {
    if (!email().includes("@")) {
      setError("Enter your email.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.auth.devLogin(email().trim());
      setSessionEnded(false);
      session.refresh();
      hub.reconnect();
      navigate(returnTo(), { replace: true });
    } catch (e) {
      setError(problemMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <main class="flex min-h-screen items-center justify-center p-4">
      <Card class="w-full max-w-sm">
        <CardContent class="space-y-5 pt-6">
          <div class="space-y-3">
            <Logo class="self-start" label={null} />
            <h1 class="text-xl font-semibold">Sign in to Ever Pay</h1>
          </div>
          <p class="text-sm text-muted-foreground">Pay for time as it happens.</p>
          <Show when={buttons().length > 0}>
            <div class="space-y-2">
              <For each={buttons()}>
                {(b, i) => (
                  <Button
                    fullWidth
                    variant={i() === 0 ? "brand" : "secondary"}
                    onClick={() => window.location.assign(api.auth.loginUrl(returnTo(), b.path))}
                  >
                    {b.text}
                  </Button>
                )}
              </For>
            </div>
          </Show>
          <Show when={devLogin()}>
            <Form onSubmit={() => void submit()} class="space-y-3 border-t border-border pt-4">
              <p class="text-xs text-muted-foreground">
                Development sign-in is on for this server: an email signs you in, no password.
              </p>
              <TextField
                label="Email"
                type="email"
                autocomplete="email"
                value={email()}
                onChange={setEmail}
                error={error()}
              />
              <Button type="submit" fullWidth loading={busy()}>
                Sign in
              </Button>
            </Form>
          </Show>
          <Show when={meta()?.sign_in === "none"}>
            <Alert tone="warning">
              Sign-in is not configured on this server. An operator can set up Ever ID or Rauthy,
              or turn on development sign-in.
            </Alert>
          </Show>
          <LegalNotice terms={meta()?.terms_url} privacy={meta()?.privacy_url} />
        </CardContent>
      </Card>
    </main>
  );
}

/**
 * What signing in means. Each document is named only with an address to read it at, so nobody is
 * told they agree to a page they cannot open.
 */
function LegalNotice(props: { terms?: string | null; privacy?: string | null }) {
  return (
    <Show when={props.terms || props.privacy}>
      <p class="text-xs text-muted-foreground">
        By continuing you{" "}
        <Show when={props.terms}>
          {(url) => (
            <>
              agree to the <DocumentLink href={url()}>Terms</DocumentLink>
            </>
          )}
        </Show>
        <Show when={props.terms && props.privacy}> and </Show>
        <Show when={props.privacy}>
          {(url) => (
            <>
              acknowledge the <DocumentLink href={url()}>Privacy Policy</DocumentLink>
            </>
          )}
        </Show>
        .
      </p>
    </Show>
  );
}

function DocumentLink(props: { href: string; children: JSX.Element }) {
  return (
    <a class="underline" href={props.href} target="_blank" rel="noopener">
      {props.children}
    </a>
  );
}
