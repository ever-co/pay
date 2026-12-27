// SPDX-License-Identifier: Apache-2.0
import { listAll } from "@ever-pay/api-client";
import { Button, Dialog, Loaded } from "@ever-pay/kit";
import { useParams } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { ConfirmDialog } from "../components/common";
import { type PayerData, PayerHome } from "../components/PayerHome";
import { copyText, createAction } from "../lib/actions";
import { api } from "../lib/api";
import { useDirectory } from "../lib/names";
import { safeUrl } from "../lib/safe-url";
import { useLoad } from "../lib/session";

export default function PayerPage() {
  const params = useParams();
  const names = useDirectory();
  const [data, { refetch }] = useLoad<PayerData, string>(
    async (id) => {
      const [payer, flows, charges, mandates] = await Promise.all([
        api.payers.retrieve(id),
        listAll((cursor) => api.flows.list({ payer: id, limit: 100, cursor }), 500),
        listAll((cursor) => api.payers.charges(id, { limit: 100, cursor }), 1000),
        api.mandates.list({ payer: id }).then(
          (l) => l.data,
          () => [],
        ),
      ]);
      return { payer, flows, charges, mandates };
    },
    () => params.id,
  );

  const [portalUrl, setPortalUrl] = createSignal<string | null>(null);
  const portal = createAction(
    (key) => api.payers.portalSession(params.id ?? "", { idempotencyKey: key }),
    {
      failure: "Could not create a portal link",
    },
  );
  const [offboarding, setOffboarding] = createSignal(false);
  const offboard = createAction(
    (key) => api.payers.offboard(params.id ?? "", { idempotencyKey: key }),
    {
      success: "Payer offboarded; their flows are closed",
      failure: "Could not offboard",
    },
  );

  return (
    <Loaded resource={data} subject="this payer" onRetry={() => void refetch()}>
      {(d) => (
        <>
          <PayerHome
            data={d()}
            refetch={() => void refetch()}
            payeeName={names.payeeName}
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
            description="Send it to the payer: it opens their charges, read-only, without an Ever Pay account. It expires."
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
            title={`Offboard ${d().payer.name}?`}
            description="Closes every flow they pay for, charging what was earned. Records stay."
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
