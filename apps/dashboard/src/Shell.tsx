// SPDX-License-Identifier: Apache-2.0
/**
 * The signed-in shell: navigation, the account and its test/live switch, the live state, the
 * theme toggle and sign-out. Pages render in the content canvas.
 */

import { classifyProblem } from "@ever-pay/api-client";
import {
  Alert,
  Button,
  cn,
  Loading,
  Logo,
  ProblemState,
  Segmented,
  toast,
  toggleTheme,
} from "@ever-pay/kit";
import { A, type RouteSectionProps, useLocation, useNavigate } from "@solidjs/router";
import { createEffect, For, Show } from "solid-js";
import { LiveNote } from "./components/common";
import { sessionEnded } from "./lib/api";
import { useTopics } from "./lib/live";
import { useSession } from "./lib/session";

const NAV = [
  { href: "/", label: "Overview", end: true },
  { href: "/payees", label: "Payees" },
  { href: "/payers", label: "Payers" },
  { href: "/flows", label: "Flows" },
  { href: "/pipes", label: "Pipes" },
  { href: "/developers", label: "Developers" },
];

export function Shell(props: RouteSectionProps) {
  const session = useSession();
  const navigate = useNavigate();
  const location = useLocation();

  const unauthenticated = () =>
    sessionEnded() || (session.me.error && classifyProblem(session.me.error) === "unauthenticated");

  createEffect(() => {
    if (unauthenticated()) {
      const back = `${location.pathname}${location.search}`;
      navigate(`/sign-in?return_to=${encodeURIComponent(back)}`, { replace: true });
    } else if (session.me.latest?.party) {
      // A portal session sees only its own party's page.
      navigate("/p/portal", { replace: true });
    }
  });

  useTopics(() => (session.me.latest && !session.me.latest.party ? ["account"] : []));

  const switchMode = async (mode: string) => {
    try {
      await session.switchMode(mode === "live" ? "live" : "test");
      toast(mode === "live" ? "Switched to live" : "Switched to test", { tone: "success" });
    } catch (e) {
      toast("Could not switch", {
        description: e instanceof Error ? e.message : String(e),
        tone: "danger",
      });
    }
  };

  const signOut = async () => {
    await session.signOut();
    navigate("/sign-in", { replace: true });
  };

  return (
    <Show
      when={session.me.latest}
      fallback={
        <Show
          when={session.me.error && !unauthenticated()}
          fallback={<Loading label="Signing in" />}
        >
          <div class="mx-auto max-w-lg p-6">
            <ProblemState
              error={session.me.error}
              subject="your account"
              onRetry={session.refresh}
            />
          </div>
        </Show>
      }
    >
      {(me) => (
        <div class="min-h-screen lg:flex">
          <a
            href="#main"
            class="sr-only focus:not-sr-only focus:absolute focus:left-2 focus:top-2 focus:z-50 focus:rounded focus:bg-background focus:px-3 focus:py-2"
          >
            Skip to content
          </a>
          <aside class="border-b border-sidebar-border bg-sidebar lg:sticky lg:top-0 lg:h-screen lg:w-56 lg:shrink-0 lg:border-r lg:border-b-0">
            <div class="flex items-center gap-2 px-4 py-1.5 lg:py-3.5">
              <Logo />
            </div>
            <nav aria-label="Main" class="flex gap-1 overflow-x-auto px-2 pb-2 lg:flex-col lg:px-3">
              <For each={NAV}>
                {(item) => (
                  <A
                    href={item.href}
                    end={item.end}
                    class="whitespace-nowrap rounded-md px-3 py-1.5 text-sm text-muted-foreground hover:bg-surface-secondary hover:text-foreground"
                    activeClass="bg-surface-secondary !text-foreground font-medium"
                  >
                    {item.label}
                  </A>
                )}
              </For>
            </nav>
          </aside>
          <div class="min-w-0 flex-1">
            <header class="flex flex-wrap items-center justify-between gap-3 border-b border-border px-4 py-3 sm:px-6">
              <div class="flex min-w-0 items-center gap-3">
                <span class="truncate text-sm font-medium">{me().account.name}</span>
                <Segmented
                  label="Mode"
                  value={me().account.livemode ? "live" : "test"}
                  options={[
                    { value: "test", label: "Test" },
                    { value: "live", label: "Live" },
                  ]}
                  onChange={(v) => void switchMode(v)}
                />
                <LiveNote />
              </div>
              <div class="flex items-center gap-2">
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={toggleTheme}
                  aria-label="Switch between dark and light"
                >
                  Theme
                </Button>
                <Show when={me().user}>
                  {(user) => (
                    <span class="hidden text-xs text-muted-foreground sm:inline">
                      {user().email}
                    </span>
                  )}
                </Show>
                <Button variant="secondary" size="sm" onClick={() => void signOut()}>
                  Sign out
                </Button>
              </div>
            </header>
            <Show when={!me().account.livemode}>
              <div class="border-b border-warning/30 bg-warning/10 px-4 py-1.5 text-xs sm:px-6">
                Test mode — the fake rail scripts every outcome and moves no money.
              </div>
            </Show>
            <main id="main" class={cn("mx-auto w-full max-w-6xl px-4 py-6 sm:px-6")}>
              <Show when={session.meta.error}>
                <Alert tone="warning" class="mb-4">
                  This server's settings could not be read; some choices may be missing.
                </Alert>
              </Show>
              {props.children}
            </main>
          </div>
        </div>
      )}
    </Show>
  );
}
