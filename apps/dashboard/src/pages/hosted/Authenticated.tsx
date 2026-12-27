// SPDX-License-Identifier: Apache-2.0
/**
 * `/p/authenticated` — where the card's bank sends the payer back after its security check
 * (3D Secure): the Stripe rail's `authentication_return_url`. The payer is often signed out, so the
 * page stands outside the shell. It confirms nothing at the server: the result of the check
 * reaches Ever Pay through the rail and the flow (or the save-method session) the payer came from,
 * never through this URL, and no session id travels with it. Stripe appends the intent's id and
 * its client secret to the query; the page reads only `redirect_status`, shows none of the query,
 * and replaces its back/forward history entry with one without the query as soon as it mounts.
 */

import { Alert } from "@ever-pay/kit";
import { useLocation, useNavigate } from "@solidjs/router";
import { onMount, Show } from "solid-js";
import { checkFailed, HostedFrame } from "./HostedFrame";

/**
 * What the return URL says about the check: `succeeded` or `failed` only when Stripe said so;
 * otherwise `finished` (a redirect from the bank's page often carries no `redirect_status`).
 */
export function checkOutcome(search: string): "succeeded" | "failed" | "finished" {
  const status = new URLSearchParams(search).get("redirect_status");
  if (checkFailed(status)) return "failed";
  return status === "succeeded" ? "succeeded" : "finished";
}

export default function HostedAuthenticated() {
  const location = useLocation();
  const navigate = useNavigate();
  // read once: the query is dropped below and the outcome must not change with it
  const outcome = checkOutcome(location.search);

  onMount(() => {
    if (location.search) navigate(location.pathname, { replace: true, scroll: false });
  });

  return (
    <Show
      when={outcome === "failed"}
      fallback={
        <HostedFrame title="Check finished">
          <Show
            when={outcome === "succeeded"}
            fallback={
              <Alert tone="info">
                You are back from your bank's security check. You can close this window and go back
                to where you started.
              </Alert>
            }
          >
            <Alert tone="success">
              Your bank's security check went through. You can close this window and go back to
              where you started.
            </Alert>
          </Show>
          <p class="text-sm text-muted-foreground">Nothing else is needed on this page.</p>
        </HostedFrame>
      }
    >
      <HostedFrame title="Check not completed">
        <Alert tone="warning">
          Your bank's security check did not go through. Close this window, go back to where you
          started and try again.
        </Alert>
      </HostedFrame>
    </Show>
  );
}
