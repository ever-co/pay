// SPDX-License-Identifier: Apache-2.0
import { listAll } from "@ever-pay/api-client";
import { Button, Dialog, Loaded } from "@ever-pay/kit";
import { useParams } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { ConfirmDialog } from "../components/common";
import { type PayeeData, PayeeHome } from "../components/PayeeHome";
import { copyText, createAction } from "../lib/actions";
import { api } from "../lib/api";
import { useDirectory } from "../lib/names";
import { safeUrl } from "../lib/safe-url";
import { useLoad } from "../lib/session";

export default function PayeePage() {
  const params = useParams();
  const names = useDirectory();
  const [data, { refetch }] = useLoad<PayeeData, string>(
    async (id) => {
      const [payee, balance, flows, charges] = await Promise.all([
        api.payees.retrieve(id),
        api.payees.balance(id),
        listAll((cursor) => api.flows.list({ payee: id, limit: 100, cursor }), 500),
        listAll((cursor) => api.payees.charges(id, { limit: 100, cursor }), 1000),
      ]);
      return { payee, balance, flows, charges };
    },
    () => params.id,
  );

  const [portalUrl, setPortalUrl] = createSignal<string | null>(null);
  const portal = createAction(
    (key) => api.payees.portalSession(params.id ?? "", { idempotencyKey: key }),
    {
      failure: "Could not create a portal link",
    },
  );
  const [offboarding, setOffboarding] = createSignal(false);
  const offboard = createAction(
    (key) => api.payees.offboard(params.id ?? "", { idempotencyKey: key }),
    {
      success: "Payee offboarded; their flows are closed",
      failure: "Could not offboard",
    },
  );

  return (
    <Loaded resource={data} subject="this payee" onRetry={() => void refetch()}>
      {(d) => (
        <>
          <PayeeHome
            data={d()}
            refetch={() => void refetch()}
            payerName={names.payerName}
            actions={
              <>
                <Button
                  variant="secondary"
                  loading={portal.busy()}
                  onClick={async () => {
                    const s = await portal.act();
                    if (s) setPortalUrl(safeUrl(s.url));
                  }}
                >
                  Portal link
                </Button>
                <Button variant="ghost" onClick={() => setOffboarding(true)}>
                  Offboard
                </Button>
              </>
            }
          />
          <Dialog
            open={portalUrl() !== null}
            onOpenChange={(o) => !o && setPortalUrl(null)}
            title="A link to their own view"
            description="Send it to the payee: it opens their earnings, read-only, without an Ever Pay account. It expires."
            footer={
              <>
                <Button
                  variant="secondary"
                  onClick={() => void copyText(portalUrl() ?? "", "Link copied")}
                >
                  Copy link
                </Button>
                <Button onClick={() => setPortalUrl(null)}>Done</Button>
              </>
            }
          >
            <Show when={portalUrl()}>
              {(url) => (
                <input
                  readOnly
                  aria-label="Portal link"
                  value={url()}
                  class="w-full rounded-lg border border-input bg-card px-3 py-2 font-mono text-xs"
                />
              )}
            </Show>
          </Dialog>
          <ConfirmDialog
            open={offboarding()}
            onOpenChange={setOffboarding}
            title={`Offboard ${d().payee.name}?`}
            description="Closes every flow to them and disconnects their Stripe account. Records stay."
            confirmLabel="Offboard"
            destructive
            busy={offboard.busy()}
            onConfirm={async () => {
              if (await offboard.act()) {
                setOffboarding(false);
                void refetch();
              }
            }}
          />
        </>
      )}
    </Loaded>
  );
}
