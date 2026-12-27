// SPDX-License-Identifier: Apache-2.0
/** The events log (30 days): filter by type, inspect, redeliver. New events arrive live. */

import type { Event } from "@ever-pay/api-client/types";
import { Button, InstantText, Loaded, LoadMore, Section, Select } from "@ever-pay/kit";
import { createSignal, For, Show } from "solid-js";
import { createAction } from "../../lib/actions";
import { api } from "../../lib/api";
import { useRefresh } from "../../lib/live";
import { usePaged } from "../../lib/paged";
import { EVENT_TYPES } from "./Webhooks";

export function Events() {
  const [type, setType] = createSignal("");
  const list = usePaged<Event>(
    (cursor) => api.events.list({ limit: 25, cursor, type: type() || undefined }),
    type,
  );
  useRefresh(list.refetch);
  const [openId, setOpenId] = createSignal<string | null>(null);
  const redeliver = createAction(
    (key, id: string) => api.events.redeliver(id, {}, { idempotencyKey: key }),
    {
      success: "Sent again to your endpoints",
      failure: "Could not redeliver",
    },
  );

  return (
    <Section
      title="Events"
      description="Thin events: each names what happened and the object it happened to; open the object for its current state."
      actions={
        <Select
          label="Type"
          hideLabel
          class="w-60"
          value={type()}
          onChange={setType}
          options={[
            { value: "", label: "Every type" },
            ...EVENT_TYPES.map((t) => ({ value: t, label: t })),
          ]}
        />
      }
    >
      <Loaded resource={list.first} subject="events" onRetry={list.refetch}>
        {() => (
          <>
            <ul class="divide-y divide-border">
              <For
                each={list.items()}
                fallback={
                  <li class="py-6 text-center text-sm text-muted-foreground">No events.</li>
                }
              >
                {(e) => (
                  <li class="py-2">
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <button
                        type="button"
                        class="flex min-w-0 items-center gap-3 text-left text-sm hover:underline"
                        aria-expanded={openId() === e.id}
                        onClick={() => setOpenId(openId() === e.id ? null : e.id)}
                      >
                        <code class="text-xs">{e.type}</code>
                        <span class="truncate font-mono text-xs text-muted-foreground">
                          {e.related_object?.id ?? ""}
                        </span>
                      </button>
                      <span class="text-xs text-muted-foreground">
                        <InstantText value={e.created} />
                      </span>
                    </div>
                    <Show when={openId() === e.id}>
                      <div class="mt-2 space-y-2">
                        <pre class="max-h-80 overflow-auto rounded-lg bg-surface-secondary p-3 text-xs">
                          {JSON.stringify(e, null, 2)}
                        </pre>
                        <Button
                          size="sm"
                          variant="secondary"
                          loading={redeliver.busy()}
                          onClick={() => void redeliver.act(e.id)}
                        >
                          Redeliver to endpoints
                        </Button>
                      </div>
                    </Show>
                  </li>
                )}
              </For>
            </ul>
            <LoadMore hasMore={list.hasMore()} loading={list.loading()} onMore={list.more} />
          </>
        )}
      </Loaded>
    </Section>
  );
}
