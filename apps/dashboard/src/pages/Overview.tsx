// SPDX-License-Identifier: Apache-2.0
/** The account at a glance: what is running, what was charged, what needs attention. */

import { instantToMs, listAll } from "@ever-pay/api-client";
import type { Charge, Event, Flow } from "@ever-pay/api-client/types";
import {
  Alert,
  Card,
  CardContent,
  EarnedTicker,
  flowStateLine,
  formatMinor,
  InstantText,
  LinkButton,
  Loaded,
  nextChargeText,
  PageHeader,
  Section,
  Table,
  TickerPauseButton,
} from "@ever-pay/kit";
import { earnedNano } from "@ever-pay/live";
import type { TickerSource } from "@ever-pay/live/solid";
import { createComputed, createSignal, For, Show } from "solid-js";
import { LiveNote } from "../components/common";
import { FlowsTable } from "../components/tables";
import { api } from "../lib/api";
import { freezeAfter, hub, ingestSyncs, useRefresh, useSyncs } from "../lib/live";
import { useDirectory } from "../lib/names";
import { useLoad } from "../lib/session";

interface OverviewData {
  flows: Flow[];
  charges: Charge[];
  events: Event[];
}

function today(): number {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

export default function Overview() {
  const names = useDirectory();
  const [data, { refetch }] = useLoad<OverviewData>(async () => {
    const [flows, charges, events] = await Promise.all([
      listAll((cursor) => api.flows.list({ limit: 100, cursor }), 500),
      api.charges.list({ limit: 100 }),
      api.events.list({ limit: 10 }),
    ]);
    return { flows, charges: charges.data, events: events.data };
  });
  useRefresh(() => {
    void refetch();
    void names.refetch();
  });

  const running = () => data.latest?.flows.filter((f) => f.status === "active") ?? [];
  const attention = () =>
    data.latest?.flows.filter((f) => f.status === "paused" || f.status === "frozen") ?? [];
  const currency = () => running()[0]?.rate.currency ?? "USD";
  const chargedToday = () =>
    (data.latest?.charges ?? [])
      .filter(
        (c) =>
          c.status === "succeeded" && c.kind !== "authorize" && instantToMs(c.created) >= today(),
      )
      .reduce((s, c) => s + (c.kind === "refund" ? -1n : 1n) * BigInt(c.amount.minor), 0n);
  const failedToday = () =>
    (data.latest?.charges ?? []).filter(
      (c) => c.status === "failed" && instantToMs(c.created) >= today(),
    ).length;
  const earningPerHour = () =>
    running().reduce(
      (s, f) => s + (BigInt(f.rate_exact.num) * 3_600n) / BigInt(f.rate_exact.den),
      0n,
    );
  const nextCharge = () =>
    running()
      .map((f) => f.next_charge)
      .filter((n) => n !== null)
      .sort((a, b) => (a.at < b.at ? -1 : 1))[0] ?? null;

  // Earned across the running flows, ticking from their syncs.
  const [tick, setTick] = createSignal(0);
  useSyncs(() => setTick((n) => n + 1));
  createComputed(() => ingestSyncs(running().map((f) => f.sync)));
  const source = (): TickerSource | null => {
    tick();
    const syncs = running()
      .map((f) => hub.sync(f.id))
      .filter((s) => s !== undefined);
    if (syncs.length === 0) return null;
    return {
      earnedNano: (t) => syncs.reduce((sum, s) => sum + earnedNano(s, t), 0n),
      ticking: syncs.some((s) => s.accruing),
    };
  };

  return (
    <div>
      <PageHeader
        title="Overview"
        eyebrow={<LiveNote />}
        actions={
          <>
            <LinkButton href="/flows?open=1">Open a flow</LinkButton>
            <LinkButton variant="secondary" href="/developers/test-clocks">
              Test clocks
            </LinkButton>
          </>
        }
      />
      <Loaded resource={data} subject="the overview" onRetry={() => void refetch()}>
        {(d) => (
          <>
            <div class="mb-6 grid gap-4 lg:grid-cols-3">
              <Card class="lg:col-span-2">
                <CardContent class="flex flex-wrap items-start justify-between gap-4 pt-5">
                  <EarnedTicker
                    source={source}
                    currency={currency()}
                    freezeAfter={freezeAfter}
                    label="Earned on the running flows"
                    state={`${running().length} running`}
                    footnote={
                      <span class="money">
                        {running().length} running · earning{" "}
                        {formatMinor(earningPerHour(), currency())} per hour
                      </span>
                    }
                  />
                  <TickerPauseButton />
                </CardContent>
              </Card>
              <Card>
                <CardContent class="space-y-3 pt-5 text-sm">
                  <div>
                    <p class="text-xs text-muted-foreground">Next charge</p>
                    <p class="money text-lg">{nextChargeText(nextCharge())}</p>
                  </div>
                  <div>
                    <p class="text-xs text-muted-foreground">Charged today</p>
                    <p class="money text-lg">{formatMinor(chargedToday(), currency())}</p>
                  </div>
                  <div>
                    <p class="text-xs text-muted-foreground">Failed charges today</p>
                    <p class="money text-lg">{failedToday()}</p>
                  </div>
                </CardContent>
              </Card>
            </div>

            <Show when={attention().length > 0}>
              <Section title="Needs attention" description="Paused flows and why.">
                <ul class="space-y-2">
                  <For each={attention()}>
                    {(f) => (
                      <li>
                        <Alert tone="warning">
                          <a class="font-medium hover:underline" href={`/flows/${f.id}`}>
                            {names.payerName(f.payer)} → {names.payeeName(f.payee)}
                          </a>
                          <p>
                            {flowStateLine(f, {
                              payerName: names.payerName(f.payer),
                              methodKind: f.funding?.mode === "charge" ? "us_bank_account" : "card",
                            })}
                          </p>
                        </Alert>
                      </li>
                    )}
                  </For>
                </ul>
              </Section>
            </Show>

            <Section
              title="Running flows"
              actions={
                <LinkButton variant="secondary" size="sm" href="/flows">
                  All flows
                </LinkButton>
              }
            >
              <FlowsTable
                flows={running()}
                payerName={names.payerName}
                payeeName={names.payeeName}
              />
            </Section>

            <Section
              title="Recent events"
              actions={
                <LinkButton variant="secondary" size="sm" href="/developers/events">
                  Events log
                </LinkButton>
              }
            >
              <Table
                caption="Recent events"
                rows={d().events}
                rowKey={(e) => e.id}
                empty={<p class="py-6 text-center text-sm text-muted-foreground">No events yet.</p>}
                columns={[
                  { header: "When", cell: (e) => <InstantText value={e.created} /> },
                  { header: "Event", cell: (e) => <code class="text-xs">{e.type}</code> },
                  {
                    header: "About",
                    cell: (e) => (
                      <span class="font-mono text-xs text-muted-foreground">
                        {e.related_object?.id ?? ""}
                      </span>
                    ),
                  },
                ]}
              />
            </Section>
          </>
        )}
      </Loaded>
    </div>
  );
}
