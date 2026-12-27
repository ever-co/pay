// SPDX-License-Identifier: Apache-2.0
/**
 * One flow: the earned ticker, the state line, the actions (pause, resume, change the rate,
 * close — each with a reason the other party sees, each a plain HTTPS POST), the fees per second
 * and per hour with the rail's cost and who pays it, the segments timeline, checkpoints, charges
 * and the activity feed.
 */

import { instantToMs, listAll } from "@ever-pay/api-client";
import type { Charge, Checkpoint, Event, Flow, RatePer, Segment } from "@ever-pay/api-client/types";
import {
  Alert,
  Badge,
  Button,
  Card,
  CardContent,
  Detail,
  Dialog,
  EarnedTicker,
  FeeText,
  Form,
  flowStateLine,
  formatDurationSeconds,
  formatIsoDuration,
  formatRailCost,
  formatRate,
  InstantText,
  Loaded,
  MoneyText,
  nextChargeText,
  PageHeader,
  RateText,
  Section,
  Select,
  Table,
  TextField,
  TickerPauseButton,
} from "@ever-pay/kit";
import { syncSource } from "@ever-pay/live/solid";
import { useParams } from "@solidjs/router";
import { createComputed, createSignal, For, Show } from "solid-js";
import { ConfirmDialog, FlowStatusBadge, LiveNote } from "../components/common";
import { ChargesTable } from "../components/tables";
import { createAction } from "../lib/actions";
import { api } from "../lib/api";
import { freezeAfter, ingestSyncs, useFlowSync, useRefresh, useTopics } from "../lib/live";
import { useDirectory } from "../lib/names";
import { useLoad } from "../lib/session";

interface FlowData {
  flow: Flow;
  segments: Segment[];
  checkpoints: Checkpoint[];
  charges: Charge[];
  events: Event[];
}

export default function FlowPage() {
  const params = useParams();
  const names = useDirectory();
  const [data, { refetch }] = useLoad<FlowData, string>(
    async (id) => {
      const [flow, segments, checkpoints, charges, events] = await Promise.all([
        api.flows.retrieve(id),
        listAll((cursor) => api.flows.segments(id, { limit: 100, cursor }), 1000),
        api.flows.checkpoints(id, { limit: 50 }).then((l) => l.data),
        listAll((cursor) => api.flows.charges(id, { limit: 100, cursor }), 500),
        api.events.list({ related_object: id, limit: 25 }).then(
          (l) => l.data,
          () => [],
        ),
      ]);
      return { flow, segments, checkpoints, charges, events };
    },
    () => params.id,
  );
  useTopics(() => (params.id ? [`flow:${params.id}`] : []));
  useRefresh(() => void refetch());

  return (
    <Loaded resource={data} subject="this flow" onRetry={() => void refetch()}>
      {(d) => <FlowView data={d()} refetch={() => void refetch()} names={names} />}
    </Loaded>
  );
}

function FlowView(props: {
  data: FlowData;
  refetch: () => void;
  names: ReturnType<typeof useDirectory>;
}) {
  const f = () => props.data.flow;
  createComputed(() => ingestSyncs([f().sync]));
  const sync = useFlowSync(() => f().id);
  const payer = () => props.names.payerName(f().payer);
  const payee = () => props.names.payeeName(f().payee);
  const failed = () => props.data.charges.find((c) => c.status === "failed") ?? null;
  const methodKind = () => (f().funding?.mode === "charge" ? "us_bank_account" : "card");
  const closed = () => f().status === "closed";

  const [dialog, setDialog] = createSignal<"pause" | "resume" | "close" | "rate" | null>(null);
  const done = () => {
    setDialog(null);
    props.refetch();
  };
  const pause = createAction(
    (key, reason: string) =>
      api.flows.pause(f().id, { reason: reason || undefined }, { idempotencyKey: key }),
    {
      success: "Flow paused",
      failure: "Could not pause",
    },
  );
  const resume = createAction(
    (key, reason: string) =>
      api.flows.resume(f().id, { reason: reason || undefined }, { idempotencyKey: key }),
    {
      success: "Flow resumed",
      failure: "Could not resume",
    },
  );
  const close = createAction(
    (key, reason: string) =>
      api.flows.close(f().id, { reason: reason || undefined }, { idempotencyKey: key }),
    {
      success: "Flow closed",
      failure: "Could not close",
    },
  );
  const [newAmount, setNewAmount] = createSignal("");
  const [newPer, setNewPer] = createSignal<RatePer>("hour");
  const [rateReason, setRateReason] = createSignal("");
  const setRate = createAction(
    (key) =>
      api.flows.setRate(
        f().id,
        {
          rate: { amount: newAmount().trim(), currency: f().rate.currency, per: newPer() },
          reason: rateReason().trim() || undefined,
        },
        { idempotencyKey: key },
      ),
    { success: "Rate changed", failure: "Could not change the rate" },
  );

  return (
    <div>
      <PageHeader
        title={`${payer()} → ${payee()}`}
        eyebrow={
          <span class="flex flex-wrap items-center gap-2">
            <FlowStatusBadge status={f().status} />
            <span class="font-mono text-xs">{f().id}</span>
            <LiveNote />
          </span>
        }
        description={<RateText rate={f().rate} />}
        actions={
          <Show when={!closed()}>
            <Show
              when={f().status === "active"}
              fallback={
                <Button onClick={() => setDialog("resume")} disabled={f().status === "frozen"}>
                  Resume
                </Button>
              }
            >
              <Button variant="secondary" onClick={() => setDialog("pause")}>
                Pause
              </Button>
            </Show>
            <Button
              variant="secondary"
              onClick={() => {
                setNewAmount(f().rate.amount);
                setNewPer(f().rate.per);
                setDialog("rate");
              }}
            >
              Change rate
            </Button>
            <Button variant="ghost" onClick={() => setDialog("close")}>
              Close
            </Button>
          </Show>
        }
      />

      <Alert
        tone={f().status === "active" ? "success" : f().status === "closed" ? "info" : "warning"}
        class="mb-4"
      >
        {flowStateLine(f(), {
          payerName: payer(),
          failedCharge: failed(),
          methodKind: methodKind(),
        })}
      </Alert>

      <div class="mb-6 grid gap-4 lg:grid-cols-3">
        <Card class="lg:col-span-2">
          <CardContent class="flex flex-wrap items-start justify-between gap-4 pt-5">
            <EarnedTicker
              source={() => {
                const s = sync();
                return s ? syncSource(s) : null;
              }}
              currency={f().rate.currency}
              freezeAfter={freezeAfter}
              state={
                f().status === "active" ? "Running" : flowStateLine(f(), { payerName: payer() })
              }
              footnote={
                <Show
                  when={f().status === "active" && f().sync.stops_at}
                  fallback={<span>Rounded down to the cent.</span>}
                >
                  <span>
                    Rounded down to the cent; it stops on its own at{" "}
                    <InstantText value={f().sync.stops_at} /> unless the next block is authorized.
                  </span>
                </Show>
              }
            />
            <TickerPauseButton />
          </CardContent>
        </Card>
        <Card>
          <CardContent class="pt-5">
            <dl>
              <Detail label="Charged so far">
                <MoneyText money={f().charged} />
              </Detail>
              <Detail label="Next charge">
                <span class="money">{nextChargeText(f().next_charge)}</span>
              </Detail>
              <Detail label="Funding">
                {f().funding?.mode === "charge"
                  ? `A debit each ${formatIsoDuration(f().funding?.cadence ?? "P1D")}`
                  : `Card blocks of ${formatIsoDuration(f().funding?.cadence ?? "PT1H")}`}
              </Detail>
              <Detail label="Time source">
                {f().time_source.kind === "heartbeat"
                  ? `Heartbeats, lease ${formatIsoDuration((f().time_source as { lease: string }).lease)}`
                  : "The clock"}
              </Detail>
              <Show when={f().cap}>
                {(cap) => (
                  <Detail label="Cap">
                    <MoneyText money={cap()} />
                  </Detail>
                )}
              </Show>
              <Detail label="Opened">
                <InstantText value={f().opened_at ?? f().starts_at ?? f().created} />
              </Detail>
              <Show when={f().reference}>
                <Detail label="Reference">{f().reference}</Detail>
              </Show>
            </dl>
          </CardContent>
        </Card>
      </div>

      <Section
        title="Fees"
        description="Every fee is money per second and per hour. The rail's cost is its own line, with who pays it."
      >
        <dl>
          <Detail label="Ever's fee">
            <FeeText fee={f().fees.ever} />
          </Detail>
          <Detail label="Platform fee">
            <FeeText fee={f().fees.application} />
          </Detail>
          <Show when={f().fees.surcharge}>
            {(s) => (
              <Detail label="Surcharge (the payer pays on top)">
                <FeeText fee={s()} />
              </Detail>
            )}
          </Show>
          <For each={f().fees.rail} fallback={<Detail label="Rail cost">None quoted</Detail>}>
            {(r) => (
              <Detail label="Rail cost">
                <span>{formatRailCost(r)}</span>
                <span class="block text-xs text-muted-foreground">{r.note}</span>
              </Detail>
            )}
          </For>
        </dl>
      </Section>

      <Section title="Segments" description="Each stretch of time at one rate and state.">
        <Timeline segments={props.data.segments} />
        <Table
          caption="Segments"
          rows={props.data.segments}
          rowKey={(s) => String(s.seq ?? s.id ?? s.from)}
          columns={[
            { header: "From", cell: (s) => <InstantText value={s.from} /> },
            {
              header: "Through",
              cell: (s) =>
                s.through ? <InstantText value={s.through} /> : <Badge tone="info">Now</Badge>,
            },
            { header: "State", cell: (s) => s.state },
            {
              header: "Length",
              numeric: true,
              cell: (s) =>
                formatDurationSeconds(
                  ((s.through ? instantToMs(s.through) : Date.now()) - instantToMs(s.from)) / 1000,
                ),
            },
            {
              header: "Rate",
              wide: true,
              cell: (s) => (s.rate ? formatRate(s.rate) : formatRate(f().rate)),
            },
            { header: "Reason", wide: true, cell: (s) => s.reason ?? "" },
          ]}
        />
      </Section>

      <Section
        title="Checkpoints"
        description="What each checkpoint booked: gross, fees, and what the payee receives."
      >
        <Table
          caption="Checkpoints"
          rows={props.data.checkpoints}
          rowKey={(c) => c.id}
          empty={<p class="py-6 text-center text-sm text-muted-foreground">No checkpoints yet.</p>}
          columns={[
            { header: "Through", cell: (c) => <InstantText value={c.through} /> },
            { header: "Gross", numeric: true, cell: (c) => <MoneyText money={c.gross} /> },
            { header: "Ever fee", numeric: true, cell: (c) => <MoneyText money={c.fees.ever} /> },
            {
              header: "Platform fee",
              numeric: true,
              wide: true,
              cell: (c) => <MoneyText money={c.fees.application} />,
            },
            { header: "To the payee", numeric: true, cell: (c) => <MoneyText money={c.net} /> },
            { header: "Why", wide: true, cell: (c) => c.reason.replace(/_/g, " ") },
          ]}
        />
      </Section>

      <Section title="Charges">
        <ChargesTable charges={props.data.charges} showAuthorizations />
      </Section>

      <Section
        title="Activity"
        description="Pauses, rate changes, charges and checkpoints, newest first."
      >
        <Table
          caption="Activity"
          rows={props.data.events}
          rowKey={(e) => e.id}
          empty={<p class="py-6 text-center text-sm text-muted-foreground">Nothing yet.</p>}
          columns={[
            { header: "When", cell: (e) => <InstantText value={e.created} /> },
            { header: "What", cell: (e) => <code class="text-xs">{e.type}</code> },
            {
              header: "Reason",
              cell: (e) =>
                typeof e.data?.reason === "string" ? e.data.reason.replace(/_/g, " ") : "",
            },
          ]}
        />
      </Section>

      <ConfirmDialog
        open={dialog() === "pause"}
        onOpenChange={(o) => !o && setDialog(null)}
        title="Pause this flow?"
        description="Accrual stops now. What accrued in the running block is charged; nothing more until it resumes."
        confirmLabel="Pause"
        withReason
        busy={pause.busy()}
        onConfirm={async (reason) => (await pause.act(reason)) && done()}
      />
      <ConfirmDialog
        open={dialog() === "resume"}
        onOpenChange={(o) => !o && setDialog(null)}
        title="Resume this flow?"
        description={
          f().paused_reason === "charge_failed"
            ? "Make sure the payment method is fixed first, or the next charge fails again."
            : "Accrual starts again now."
        }
        confirmLabel="Resume"
        withReason
        busy={resume.busy()}
        onConfirm={async (reason) => (await resume.act(reason)) && done()}
      />
      <ConfirmDialog
        open={dialog() === "close"}
        onOpenChange={(o) => !o && setDialog(null)}
        title="Close this flow?"
        description="Closing is final. What accrued is charged; the authorization's remainder is released."
        confirmLabel="Close flow"
        destructive
        withReason
        busy={close.busy()}
        onConfirm={async (reason) => (await close.act(reason)) && done()}
      />
      <Dialog
        open={dialog() === "rate"}
        onOpenChange={(o) => !o && setDialog(null)}
        title="Change the rate"
        description="The new rate applies from now; earlier time keeps its rate."
      >
        <Form onSubmit={async () => (await setRate.act()) && done()}>
          <div class="grid grid-cols-2 gap-3">
            <TextField
              label={`New rate (${f().rate.currency})`}
              value={newAmount()}
              onChange={setNewAmount}
              inputMode="decimal"
            />
            <Select
              label="Per"
              value={newPer()}
              onChange={(v) => setNewPer(v as RatePer)}
              options={[
                { value: "hour", label: "per hour" },
                { value: "minute", label: "per minute" },
                { value: "second", label: "per second" },
                { value: "day", label: "per day" },
              ]}
            />
          </div>
          <TextField
            label="Reason (optional; the other party sees it)"
            value={rateReason()}
            onChange={setRateReason}
            multiline
          />
          <div class="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setDialog(null)}>
              Cancel
            </Button>
            <Button
              type="submit"
              loading={setRate.busy()}
              disabled={!/^\d+(\.\d{1,2})?$/.test(newAmount().trim())}
            >
              Change rate
            </Button>
          </div>
        </Form>
      </Dialog>
    </div>
  );
}

/** A proportional bar of the segments (accruing, paused) over the flow's life. */
function Timeline(props: { segments: Segment[] }) {
  const sorted = () => [...props.segments].sort((a, b) => (a.from < b.from ? -1 : 1));
  const span = () => {
    const s = sorted();
    if (s.length === 0) return null;
    const start = instantToMs(s[0]?.from ?? "");
    const last = s[s.length - 1];
    const end = last?.through ? instantToMs(last.through) : Date.now();
    return { start, total: Math.max(1, end - start) };
  };
  return (
    <Show when={span()}>
      {(sp) => (
        <div class="mb-4">
          <div
            class="flex h-3 w-full overflow-hidden rounded-full bg-surface-secondary"
            aria-hidden="true"
          >
            <For each={sorted()}>
              {(seg) => {
                const width = () =>
                  (((seg.through ? instantToMs(seg.through) : Date.now()) - instantToMs(seg.from)) /
                    sp().total) *
                  100;
                return (
                  <div
                    class={seg.state === "accruing" ? "bg-success/70" : "bg-warning/60"}
                    style={{ width: `${Math.max(0.5, width())}%` }}
                    title={`${seg.state}`}
                  />
                );
              }}
            </For>
          </div>
          <p class="mt-1 text-xs text-muted-foreground">
            <span class="mr-3">
              <span
                class="mr-1 inline-block h-2 w-2 rounded-full bg-success/70"
                aria-hidden="true"
              />
              Accruing
            </span>
            <span>
              <span
                class="mr-1 inline-block h-2 w-2 rounded-full bg-warning/60"
                aria-hidden="true"
              />
              Paused
            </span>
          </p>
        </div>
      )}
    </Show>
  );
}
