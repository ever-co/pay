// SPDX-License-Identifier: Apache-2.0
/** The hosted pages' frame: the Ever Pay mark, who the page is for, and the way back. */

import type { HostedSession } from "@ever-pay/api-client/types";
import { Badge, Card, CardContent, Logo } from "@ever-pay/kit";
import { type JSX, Show } from "solid-js";
import { safeUrl } from "../../lib/safe-url";

export function HostedFrame(props: {
  title: string;
  session?: HostedSession;
  children: JSX.Element;
}) {
  return (
    <main class="flex min-h-screen items-start justify-center p-4 sm:items-center">
      <Card class="w-full max-w-md">
        <CardContent class="space-y-4 pt-6">
          <div class="flex items-center justify-between gap-2">
            <Logo />
            <Show when={props.session?.rail === "fake"}>
              <Badge tone="warning">Test rail</Badge>
            </Show>
          </div>
          <h1 class="text-xl font-semibold">{props.title}</h1>
          {props.children}
        </CardContent>
      </Card>
    </main>
  );
}

/**
 * Whether Stripe's `redirect_status` on a return from the bank's security check (3D Secure) says
 * the check did not go through. A missing status says nothing either way.
 */
export function checkFailed(redirectStatus: string | null): boolean {
  return (
    redirectStatus === "failed" ||
    redirectStatus === "requires_payment_method" ||
    redirectStatus === "canceled"
  );
}

/** Where to send the browser when the page is done: the session's return URL, if it is http(s). */
export function returnTarget(session: HostedSession | undefined): string | null {
  return safeUrl(session?.return_url);
}
