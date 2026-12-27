// SPDX-License-Identifier: Apache-2.0
/**
 * Test clocks (test mode only): freeze time, attach payers, payees and flows to the clock, then
 * advance it and see every event that fired — a month of streaming in seconds. The MVP surface has
 * no list route, so the clocks made in this browser are remembered locally when the server cannot
 * list them (docs/runbooks/frontend.md).
 */

import { instantToMs, nsToInstant } from "@ever-pay/api-client";
import type { Event, TestClock } from "@ever-pay/api-client/types";
import {
  Alert,
  Button,
  Card,
  CardContent,
  Form,
  formatInstant,
  InstantText,
  Loaded,
  Section,
  Table,
  TextField,
} from "@ever-pay/kit";
import { createSignal, For, Show } from "solid-js";
import { createAction } from "../../lib/actions";
import { api } from "../../lib/api";
import { useLoad, useSession } from "../../lib/session";

const KEY = "ever-pay-test-clocks";

/** What each clock's last advance fired, by clock id. */
const [firedByClock, setFiredByClock] = createSignal<Record<string, Event[]>>({});

function remembered(): string[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "[]") as string[];
  } catch {
    return [];
  }
}

function remember(ids: string[]) {
  try {
    localStorage.setItem(KEY, JSON.stringify([...new Set(ids)].slice(0, 50)));
  } catch {
    // storage blocked
  }
}

function toLocalInput(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function fromLocalInput(value: string): string {
  return nsToInstant(BigInt(new Date(value).getTime()) * 1_000_000n);
}

export function TestClocks() {
  const session = useSession();
  const [clocks, { refetch }] = useLoad<TestClock[]>(async () => {
    try {
      const list = await api.testClocks.list({ limit: 50 });
      return list.data.filter((c) => c.status !== "deleted");
    } catch {
      const found = await Promise.all(
        remembered().map((id) => api.testClocks.retrieve(id).catch(() => null)),
      );
      return found.filter((c): c is TestClock => c !== null && c.status !== "deleted");
    }
  });
  const [name, setName] = createSignal("");
  const [frozen, setFrozen] = createSignal(toLocalInput(Date.now()));
  const create = createAction(
    (key) =>
      api.testClocks.create(
        { frozen_time: fromLocalInput(frozen()), name: name().trim() || undefined },
        { idempotencyKey: key },
      ),
    { success: "Test clock created", failure: "Could not create the test clock" },
  );

  return (
    <Show
      when={!session.livemode()}
      fallback={
        <Alert tone="info">
          Test clocks are for test mode. Switch to test at the top of the page.
        </Alert>
      }
    >
      <Section
        title="Test clocks"
        description="Create payers, payees and flows with test_clock set to a clock's id; advancing it runs accrual, checkpoints, charge blocks and windows, and fires every webhook that would have fired. Forward only, up to 90 days at a time."
      >
        <Form
          class="mb-6 grid items-end gap-3 sm:grid-cols-[1fr_1fr_auto]"
          onSubmit={async () => {
            const c = await create.act();
            if (c) {
              remember([c.id, ...remembered()]);
              setName("");
              void refetch();
            }
          }}
        >
          <TextField label="Name (optional)" value={name()} onChange={setName} />
          <TextField
            label="Frozen at"
            type="datetime-local"
            value={frozen()}
            onChange={setFrozen}
          />
          <Button type="submit" loading={create.busy()}>
            Create a clock
          </Button>
        </Form>
        <Loaded resource={clocks} subject="test clocks" onRetry={() => void refetch()}>
          {(list) => (
            <div class="space-y-4">
              <For
                each={list()}
                fallback={<p class="text-sm text-muted-foreground">No test clocks yet.</p>}
              >
                {(clock) => <ClockCard clock={clock} onChange={() => void refetch()} />}
              </For>
            </div>
          )}
        </Loaded>
      </Section>
    </Show>
  );
}

function ClockCard(props: { clock: TestClock; onChange: () => void }) {
  // Kept outside the card: a refetch after an advance re-creates the card.
  const fired = () => firedByClock()[props.clock.id] ?? null;
  const setFired = (events: Event[]) =>
    setFiredByClock((all) => ({ ...all, [props.clock.id]: events }));
  const [custom, setCustom] = createSignal(
    toLocalInput(instantToMs(props.clock.frozen_time) + 86_400_000),
  );
  const advance = createAction(
    async (key, to: string) => {
      const before = Date.now();
      const clock = await api.testClocks.advance(props.clock.id, to, { idempotencyKey: key });
      // What fired: the server's own report when it sends one, else the events tagged with the clock.
      let events = clock.last_advance?.events ?? null;
      if (!events) {
        events = await api.events
          .list({ test_clock: props.clock.id, limit: 100 })
          .then((l) => l.data)
          .catch(() =>
            api.events
              .list({ limit: 100 })
              .then((l) => l.data.filter((e) => instantToMs(e.created) >= before - 1000)),
          );
      }
      setFired(events ?? []);
      return clock;
    },
    {
      success: (c) => `Advanced to ${formatInstant(c.frozen_time)}`,
      failure: "Could not advance the clock",
    },
  );
  const remove = createAction(
    (key) => api.testClocks.delete(props.clock.id, { idempotencyKey: key }),
    {
      success: "Test clock deleted, with its objects",
      failure: "Could not delete the clock",
    },
  );
  const by = (ms: number) =>
    nsToInstant(BigInt(instantToMs(props.clock.frozen_time) + ms) * 1_000_000n);

  return (
    <Card>
      <CardContent class="space-y-3 pt-5">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div>
            <p class="font-medium">{props.clock.name ?? "Test clock"}</p>
            <p class="font-mono text-xs text-muted-foreground">{props.clock.id}</p>
            <p class="mt-1 text-sm">
              Frozen at <InstantText value={props.clock.frozen_time} />
            </p>
          </div>
          <Button
            size="sm"
            variant="ghost"
            loading={remove.busy()}
            onClick={async () => (await remove.act()) && props.onChange()}
          >
            Delete
          </Button>
        </div>
        <div class="flex flex-wrap items-end gap-2">
          <Button
            size="sm"
            variant="secondary"
            loading={advance.busy()}
            onClick={async () => (await advance.act(by(3_600_000))) && props.onChange()}
          >
            +1 hour
          </Button>
          <Button
            size="sm"
            variant="secondary"
            loading={advance.busy()}
            onClick={async () => (await advance.act(by(86_400_000))) && props.onChange()}
          >
            +1 day
          </Button>
          <Button
            size="sm"
            variant="secondary"
            loading={advance.busy()}
            onClick={async () => (await advance.act(by(7 * 86_400_000))) && props.onChange()}
          >
            +1 week
          </Button>
          <Button
            size="sm"
            variant="secondary"
            loading={advance.busy()}
            onClick={async () => (await advance.act(by(30 * 86_400_000))) && props.onChange()}
          >
            +30 days
          </Button>
          <Form
            class="flex items-end gap-2"
            onSubmit={async () => (await advance.act(fromLocalInput(custom()))) && props.onChange()}
          >
            <TextField
              label="Advance to"
              type="datetime-local"
              value={custom()}
              onChange={setCustom}
            />
            <Button size="sm" type="submit" loading={advance.busy()}>
              Advance
            </Button>
          </Form>
        </div>
        <Show when={fired()}>
          {(events) => (
            <div>
              <p class="mb-1 text-xs font-medium text-muted-foreground">
                What fired ({events().length})
              </p>
              <Table
                caption="Events the advance fired"
                rows={events()}
                rowKey={(e) => e.id}
                empty={<p class="py-3 text-sm text-muted-foreground">Nothing fired.</p>}
                columns={[
                  { header: "Event", cell: (e) => <code class="text-xs">{e.type}</code> },
                  {
                    header: "About",
                    cell: (e) => (
                      <span class="font-mono text-xs">{e.related_object?.id ?? ""}</span>
                    ),
                  },
                  { header: "At", cell: (e) => <InstantText value={e.created} /> },
                ]}
              />
            </div>
          )}
        </Show>
      </CardContent>
    </Card>
  );
}
