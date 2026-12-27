// SPDX-License-Identifier: Apache-2.0
/** One webhook endpoint: its deliveries, redelivery, secret rotation, enable/disable, delete. */

import {
  Badge,
  Button,
  Detail,
  InstantText,
  Loaded,
  PageHeader,
  Section,
  Table,
} from "@ever-pay/kit";
import { useNavigate, useParams } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { ConfirmDialog, SecretOnce } from "../../components/common";
import { createAction } from "../../lib/actions";
import { api } from "../../lib/api";
import { useRefresh } from "../../lib/live";
import { useLoad } from "../../lib/session";

export default function WebhookEndpointPage() {
  const params = useParams();
  const navigate = useNavigate();
  const [endpoint, { refetch }] = useLoad(
    (id: string) => api.webhookEndpoints.retrieve(id),
    () => params.id,
  );
  const [deliveries, { refetch: refetchDeliveries }] = useLoad(
    (id: string) => api.webhookEndpoints.deliveries(id, { limit: 50 }),
    () => params.id,
  );
  useRefresh(() => void refetchDeliveries());
  const [secret, setSecret] = createSignal<string | null>(null);
  const [rotating, setRotating] = createSignal(false);
  const [deleting, setDeleting] = createSignal(false);

  const rotate = createAction(
    (key) => api.webhookEndpoints.rotateSecret(params.id ?? "", { idempotencyKey: key }),
    {
      success: "Secret rotated; the old one keeps working for 24 hours",
      failure: "Could not rotate the secret",
    },
  );
  const toggle = createAction(
    (key, enabled: boolean) =>
      api.webhookEndpoints.update(
        params.id ?? "",
        { status: enabled ? "enabled" : "disabled" },
        { idempotencyKey: key },
      ),
    {
      success: (e) => (e.status === "enabled" ? "Endpoint enabled" : "Endpoint disabled"),
      failure: "Could not update",
    },
  );
  const remove = createAction(
    (key) => api.webhookEndpoints.delete(params.id ?? "", { idempotencyKey: key }),
    {
      success: "Endpoint deleted",
      failure: "Could not delete",
    },
  );
  const redeliver = createAction(
    (key, event: string) =>
      api.events.redeliver(event, { endpoint: params.id }, { idempotencyKey: key }),
    { success: "Sent again", failure: "Could not redeliver" },
  );

  return (
    <Loaded resource={endpoint} subject="this endpoint" onRetry={() => void refetch()}>
      {(ep) => (
        <div>
          <PageHeader
            title="Webhook endpoint"
            eyebrow={
              <a class="hover:underline" href="/developers/webhooks">
                ← Webhooks
              </a>
            }
            description={<span class="break-all font-mono text-xs">{ep().url}</span>}
            actions={
              <>
                <Button variant="secondary" onClick={() => setRotating(true)}>
                  Rotate secret
                </Button>
                <Button
                  variant="secondary"
                  loading={toggle.busy()}
                  onClick={async () =>
                    (await toggle.act(ep().status !== "enabled")) && void refetch()
                  }
                >
                  {ep().status === "enabled" ? "Disable" : "Enable"}
                </Button>
                <Button variant="ghost" onClick={() => setDeleting(true)}>
                  Delete
                </Button>
              </>
            }
          />
          <Section title="Details">
            <dl>
              <Detail label="Status">
                <Badge tone={ep().status === "enabled" ? "success" : "neutral"}>
                  {ep().status === "enabled" ? "Enabled" : "Disabled"}
                </Badge>
              </Detail>
              <Detail label="Events">
                {ep().enabled_events.includes("*") ? "All" : ep().enabled_events.join(", ")}
              </Detail>
              <Detail label="Description">{ep().description ?? "—"}</Detail>
              <Detail label="Added">
                <InstantText value={ep().created} />
              </Detail>
            </dl>
          </Section>
          <Section
            title="Deliveries"
            description="Each attempt to deliver an event here, newest first."
          >
            <Loaded
              resource={deliveries}
              subject="deliveries"
              onRetry={() => void refetchDeliveries()}
            >
              {(list) => (
                <Table
                  caption="Deliveries"
                  rows={list().data}
                  rowKey={(d) => d.id}
                  empty={
                    <p class="py-6 text-center text-sm text-muted-foreground">
                      Nothing delivered yet.
                    </p>
                  }
                  columns={[
                    { header: "When", cell: (d) => <InstantText value={d.created} /> },
                    { header: "Event", cell: (d) => <code class="text-xs">{d.event_type}</code> },
                    {
                      header: "Result",
                      cell: (d) => (
                        <Badge
                          tone={
                            d.status === "succeeded"
                              ? "success"
                              : d.status === "failed"
                                ? "danger"
                                : "info"
                          }
                        >
                          {d.response_status ? `${d.status} · ${d.response_status}` : d.status}
                        </Badge>
                      ),
                    },
                    { header: "Attempts", numeric: true, cell: (d) => String(d.attempts) },
                    {
                      header: "Next attempt",
                      wide: true,
                      cell: (d) => <InstantText value={d.next_attempt_at} />,
                    },
                    {
                      header: "",
                      cell: (d) => (
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={async () =>
                            (await redeliver.act(d.event)) && void refetchDeliveries()
                          }
                        >
                          Redeliver
                        </Button>
                      ),
                    },
                  ]}
                />
              )}
            </Loaded>
          </Section>
          <ConfirmDialog
            open={rotating()}
            onOpenChange={setRotating}
            title="Rotate the signing secret?"
            description="A new secret signs every delivery from now on; the old one is accepted for 24 hours too, so you can deploy the new one."
            confirmLabel="Rotate"
            busy={rotate.busy()}
            onConfirm={async () => {
              const e = await rotate.act();
              setRotating(false);
              if (e?.secret) setSecret(e.secret);
            }}
          />
          <ConfirmDialog
            open={deleting()}
            onOpenChange={setDeleting}
            title="Delete this endpoint?"
            description="Nothing more is sent to it."
            confirmLabel="Delete"
            destructive
            busy={remove.busy()}
            onConfirm={async () => {
              if (await remove.act()) navigate("/developers/webhooks", { replace: true });
            }}
          />
          <Show when={secret()}>
            {(s) => (
              <SecretOnce
                open
                onOpenChange={(o) => !o && setSecret(null)}
                title="New signing secret"
                secret={s()}
              />
            )}
          </Show>
        </div>
      )}
    </Loaded>
  );
}
