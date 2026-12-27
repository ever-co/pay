// SPDX-License-Identifier: Apache-2.0
/** API keys: create (shown once), roll (shown once), revoke. Secret keys sit behind a warning. */

import type { ApiKey, ApiKeyKind } from "@ever-pay/api-client/types";
import {
  Alert,
  Badge,
  Button,
  Checkbox,
  Dialog,
  Form,
  InstantText,
  Loaded,
  RadioGroup,
  Section,
  Table,
  TextField,
} from "@ever-pay/kit";
import { createSignal, For, Show } from "solid-js";
import { ConfirmDialog, SecretOnce } from "../../components/common";
import { createAction } from "../../lib/actions";
import { api } from "../../lib/api";
import { useLoad, useSession } from "../../lib/session";

const SCOPES = [
  "flows:read",
  "flows:write",
  "payees:read",
  "payees:write",
  "payers:read",
  "payers:write",
  "charges:read",
  "events:read",
  "webhooks:write",
];

const KIND_LABEL: Record<ApiKeyKind, string> = {
  publishable: "Publishable",
  restricted: "Restricted",
  secret: "Secret",
};

export function ApiKeys() {
  const session = useSession();
  const [keys, { refetch }] = useLoad(() => api.apiKeys.list({ limit: 100 }));
  const [creating, setCreating] = createSignal(false);
  const [kind, setKind] = createSignal<ApiKeyKind>("restricted");
  const [name, setName] = createSignal("");
  const [scopes, setScopes] = createSignal<string[]>(["flows:read"]);
  const [shown, setShown] = createSignal<{ title: string; secret: string } | null>(null);
  const [confirm, setConfirm] = createSignal<{ key: ApiKey; action: "roll" | "revoke" } | null>(
    null,
  );

  const create = createAction(
    (k) =>
      api.apiKeys.create(
        {
          kind: kind(),
          name: name().trim() || undefined,
          scopes: kind() === "restricted" ? scopes() : undefined,
        },
        { idempotencyKey: k },
      ),
    { success: "Key created", failure: "Could not create the key" },
  );
  const roll = createAction((k, id: string) => api.apiKeys.roll(id, { idempotencyKey: k }), {
    success: "Key rolled; the old one stops working",
    failure: "Could not roll the key",
  });
  const revoke = createAction((k, id: string) => api.apiKeys.revoke(id, { idempotencyKey: k }), {
    success: "Key revoked",
    failure: "Could not revoke the key",
  });

  return (
    <>
      <Section
        title="API keys"
        description="Publishable keys go in browsers and widgets; restricted keys carry only the scopes you give them; secret keys can do everything."
        actions={<Button onClick={() => setCreating(true)}>Create a key</Button>}
      >
        <Show when={session.livemode()}>
          <Alert tone="warning" class="mb-4">
            You are in live mode: these keys move real money. Keep secret keys on your server.
          </Alert>
        </Show>
        <Loaded resource={keys} subject="API keys" onRetry={() => void refetch()}>
          {(list) => (
            <Table
              caption="API keys"
              rows={list().data}
              rowKey={(k) => k.id}
              empty={<p class="py-6 text-center text-sm text-muted-foreground">No keys yet.</p>}
              columns={[
                { header: "Name", cell: (k) => k.name ?? "Untitled" },
                {
                  header: "Kind",
                  cell: (k) => (
                    <Badge tone={k.kind === "secret" ? "warning" : "neutral"}>
                      {KIND_LABEL[k.kind]}
                    </Badge>
                  ),
                },
                {
                  header: "Key",
                  cell: (k) => <code class="text-xs">{`${k.prefix}_…${k.last4}`}</code>,
                },
                {
                  header: "Scopes",
                  wide: true,
                  cell: (k) =>
                    k.scopes.length
                      ? k.scopes.join(", ")
                      : k.kind === "restricted"
                        ? "None"
                        : "All",
                },
                {
                  header: "Last used",
                  wide: true,
                  cell: (k) => <InstantText value={k.last_used_at} />,
                },
                {
                  header: "",
                  cell: (k) => (
                    <Show when={k.status === "active"} fallback={<Badge>{k.status}</Badge>}>
                      <div class="flex gap-2">
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={() => setConfirm({ key: k, action: "roll" })}
                        >
                          Roll
                        </Button>
                        <Button
                          size="sm"
                          variant="ghost"
                          onClick={() => setConfirm({ key: k, action: "revoke" })}
                        >
                          Revoke
                        </Button>
                      </div>
                    </Show>
                  ),
                },
              ]}
            />
          )}
        </Loaded>
      </Section>

      <Dialog
        open={creating()}
        onOpenChange={setCreating}
        title="Create an API key"
        description="The key is shown once, right after it is created."
      >
        <Form
          onSubmit={async () => {
            const key = await create.act();
            if (key) {
              setCreating(false);
              setName("");
              if (key.secret)
                setShown({ title: `${KIND_LABEL[key.kind]} key`, secret: key.secret });
              void refetch();
            }
          }}
        >
          <TextField
            label="Name"
            value={name()}
            onChange={setName}
            placeholder="Backend, website widgets…"
          />
          <RadioGroup
            legend="Kind"
            name="kind"
            value={kind()}
            onChange={(v) => setKind(v as ApiKeyKind)}
            options={[
              {
                value: "publishable",
                label: "Publishable",
                description: "For browsers and widgets; reads what a widget shows.",
              },
              {
                value: "restricted",
                label: "Restricted",
                description: "Only the scopes you choose.",
              },
              {
                value: "secret",
                label: "Secret",
                description: "Everything, including moving money. Server-side only.",
              },
            ]}
          />
          <Show when={kind() === "restricted"}>
            <fieldset class="grid grid-cols-2 gap-2">
              <legend class="mb-1 text-xs font-medium">Scopes</legend>
              <For each={SCOPES}>
                {(scope) => (
                  <Checkbox
                    label={<code class="text-xs">{scope}</code>}
                    checked={scopes().includes(scope)}
                    onChange={(on) =>
                      setScopes(on ? [...scopes(), scope] : scopes().filter((s) => s !== scope))
                    }
                  />
                )}
              </For>
            </fieldset>
          </Show>
          <Show when={kind() === "secret"}>
            <Alert tone="warning">
              A secret key can open flows and refund charges. Never put it in a browser or an app.
            </Alert>
          </Show>
          <div class="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setCreating(false)}>
              Cancel
            </Button>
            <Button type="submit" loading={create.busy()}>
              Create key
            </Button>
          </div>
        </Form>
      </Dialog>

      <ConfirmDialog
        open={confirm() !== null}
        onOpenChange={(o) => !o && setConfirm(null)}
        title={confirm()?.action === "roll" ? "Roll this key?" : "Revoke this key?"}
        description={
          confirm()?.action === "roll"
            ? "A new key replaces it and is shown once; the old key stops working."
            : "Requests with this key are refused from now on. This cannot be undone."
        }
        confirmLabel={confirm()?.action === "roll" ? "Roll key" : "Revoke key"}
        destructive={confirm()?.action === "revoke"}
        busy={roll.busy() || revoke.busy()}
        onConfirm={async () => {
          const c = confirm();
          if (!c) return;
          if (c.action === "roll") {
            const k = await roll.act(c.key.id);
            if (k?.secret)
              setShown({ title: `New ${KIND_LABEL[k.kind].toLowerCase()} key`, secret: k.secret });
          } else {
            await revoke.act(c.key.id);
          }
          setConfirm(null);
          void refetch();
        }}
      />
      <Show when={shown()}>
        {(s) => (
          <SecretOnce
            open
            onOpenChange={(o) => !o && setShown(null)}
            title={s().title}
            secret={s().secret}
          />
        )}
      </Show>
    </>
  );
}
