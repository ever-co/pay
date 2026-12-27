// SPDX-License-Identifier: Apache-2.0
/** Webhook endpoints: add one (signing secret shown once), then open it for deliveries. */

import {
  Badge,
  Button,
  Checkbox,
  Dialog,
  Form,
  Loaded,
  Section,
  Table,
  TextField,
} from "@ever-pay/kit";
import { createSignal, For, Show } from "solid-js";
import { SecretOnce } from "../../components/common";
import { createAction } from "../../lib/actions";
import { api } from "../../lib/api";
import { useLoad } from "../../lib/session";

export const EVENT_TYPES = [
  "flow.opened",
  "flow.paused",
  "flow.resumed",
  "flow.rate_changed",
  "flow.checkpointed",
  "flow.closed",
  "charge.authorized",
  "charge.succeeded",
  "charge.failed",
  "charge.refunded",
  "payee.connected",
  "payee.disconnected",
  "payer.payment_method_saved",
  "payer.payment_method_removed",
  "dispute.opened",
  "dispute.closed",
];

export function Webhooks() {
  const [endpoints, { refetch }] = useLoad(() => api.webhookEndpoints.list({ limit: 100 }));
  const [open, setOpen] = createSignal(false);
  const [url, setUrl] = createSignal("https://");
  const [description, setDescription] = createSignal("");
  const [all, setAll] = createSignal(true);
  const [events, setEvents] = createSignal<string[]>([]);
  const [secret, setSecret] = createSignal<string | null>(null);
  const create = createAction(
    (key) =>
      api.webhookEndpoints.create(
        {
          url: url().trim(),
          description: description().trim() || undefined,
          enabled_events: all() ? ["*"] : events(),
        },
        { idempotencyKey: key },
      ),
    { success: "Endpoint added", failure: "Could not add the endpoint" },
  );

  return (
    <>
      <Section
        title="Webhook endpoints"
        description="Signed with Standard Webhooks headers; retried for 72 hours in live mode; replay any delivery."
        actions={<Button onClick={() => setOpen(true)}>Add an endpoint</Button>}
      >
        <Loaded resource={endpoints} subject="webhook endpoints" onRetry={() => void refetch()}>
          {(list) => (
            <Table
              caption="Webhook endpoints"
              rows={list().data}
              rowKey={(e) => e.id}
              href={(e) => `/developers/webhooks/${e.id}`}
              empty={
                <p class="py-6 text-center text-sm text-muted-foreground">No endpoints yet.</p>
              }
              columns={[
                {
                  header: "URL",
                  cell: (e) => <span class="break-all font-mono text-xs">{e.url}</span>,
                },
                {
                  header: "Events",
                  cell: (e) =>
                    e.enabled_events.includes("*") ? "All" : `${e.enabled_events.length} types`,
                },
                {
                  header: "Status",
                  cell: (e) => (
                    <Badge tone={e.status === "enabled" ? "success" : "neutral"}>
                      {e.status === "enabled" ? "Enabled" : "Disabled"}
                    </Badge>
                  ),
                },
                { header: "Description", wide: true, cell: (e) => e.description ?? "" },
              ]}
            />
          )}
        </Loaded>
      </Section>

      <Dialog open={open()} onOpenChange={setOpen} title="Add a webhook endpoint" class="max-w-xl">
        <Form
          onSubmit={async () => {
            const ep = await create.act();
            if (ep) {
              setOpen(false);
              if (ep.secret) setSecret(ep.secret);
              void refetch();
            }
          }}
        >
          <TextField label="URL" type="url" value={url()} onChange={setUrl} required />
          <TextField
            label="Description (optional)"
            value={description()}
            onChange={setDescription}
          />
          <Checkbox label="Send every event type" checked={all()} onChange={setAll} />
          <Show when={!all()}>
            <fieldset class="grid grid-cols-2 gap-2">
              <legend class="mb-1 text-xs font-medium">Event types</legend>
              <For each={EVENT_TYPES}>
                {(type) => (
                  <Checkbox
                    label={<code class="text-xs">{type}</code>}
                    checked={events().includes(type)}
                    onChange={(on) =>
                      setEvents(on ? [...events(), type] : events().filter((t) => t !== type))
                    }
                  />
                )}
              </For>
            </fieldset>
          </Show>
          <div class="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button type="submit" loading={create.busy()} disabled={!/^https?:\/\/.+/.test(url())}>
              Add endpoint
            </Button>
          </div>
        </Form>
      </Dialog>
      <Show when={secret()}>
        {(s) => (
          <SecretOnce
            open
            onOpenChange={(o) => !o && setSecret(null)}
            title="Signing secret"
            secret={s()}
            note="Verify every delivery with it. It is shown once; rotate it to get a new one."
          />
        )}
      </Show>
    </>
  );
}
