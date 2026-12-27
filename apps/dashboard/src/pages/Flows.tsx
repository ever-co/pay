// SPDX-License-Identifier: Apache-2.0
/** Every flow, by state, and opening one — with its fees per second and per hour before it opens. */

import { EverPayError, problemMessage } from "@ever-pay/api-client";
import type { Flow, FlowQuote, OpenFlowParams, RatePer } from "@ever-pay/api-client/types";
import {
  Alert,
  Button,
  Detail,
  Dialog,
  FeeText,
  Form,
  formatRailCost,
  Loaded,
  LoadMore,
  PageHeader,
  Section,
  Segmented,
  Select,
  TextField,
} from "@ever-pay/kit";
import { useNavigate, useSearchParams } from "@solidjs/router";
import { createEffect, createSignal, For, on, onCleanup, Show } from "solid-js";
import { LiveNote } from "../components/common";
import { FlowsTable } from "../components/tables";
import { createAction } from "../lib/actions";
import { api } from "../lib/api";
import { useRefresh } from "../lib/live";
import { useDirectory } from "../lib/names";
import { usePaged } from "../lib/paged";

const PER: { value: RatePer; label: string }[] = [
  { value: "hour", label: "per hour" },
  { value: "minute", label: "per minute" },
  { value: "second", label: "per second" },
  { value: "day", label: "per day" },
];

export default function Flows() {
  const [params, setParams] = useSearchParams();
  const status = () => (typeof params.status === "string" ? params.status : "all");
  const names = useDirectory();
  const list = usePaged<Flow>(
    (cursor) =>
      api.flows.list({ limit: 50, cursor, status: status() === "all" ? undefined : status() }),
    status,
  );
  useRefresh(list.refetch, (e) => e.type.startsWith("flow.") || e.type.startsWith("charge."));

  return (
    <div>
      <PageHeader
        title="Flows"
        description="Money moving from a payer to a payee at a rate, to the second."
        eyebrow={<LiveNote />}
        actions={<Button onClick={() => setParams({ open: "1" })}>Open a flow</Button>}
      />
      <div class="mb-4">
        <Segmented
          label="Show"
          value={status()}
          onChange={(v) => setParams({ status: v === "all" ? undefined : v })}
          options={[
            { value: "all", label: "All" },
            { value: "active", label: "Running" },
            { value: "paused", label: "Paused" },
            { value: "closed", label: "Closed" },
          ]}
        />
      </div>
      <Section
        title={
          status() === "all"
            ? "All flows"
            : `${status().charAt(0).toUpperCase()}${status().slice(1)} flows`
        }
      >
        <Loaded resource={list.first} subject="flows" onRetry={list.refetch}>
          {() => (
            <>
              <FlowsTable
                flows={list.items()}
                payerName={names.payerName}
                payeeName={names.payeeName}
              />
              <LoadMore hasMore={list.hasMore()} loading={list.loading()} onMore={list.more} />
            </>
          )}
        </Loaded>
      </Section>
      <OpenFlowDialog
        open={params.open === "1"}
        onOpenChange={(o) => setParams({ open: o ? "1" : undefined })}
        names={names}
      />
    </div>
  );
}

function OpenFlowDialog(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  names: ReturnType<typeof useDirectory>;
}) {
  const navigate = useNavigate();
  const [payer, setPayer] = createSignal<string | null>(null);
  const [payee, setPayee] = createSignal<string | null>(null);
  const [pipe, setPipe] = createSignal<string | null>(null);
  const [amount, setAmount] = createSignal("120.00");
  const [per, setPer] = createSignal<RatePer>("hour");
  const [cap, setCap] = createSignal("");
  const [reference, setReference] = createSignal("");
  const [quote, setQuote] = createSignal<FlowQuote | null>(null);
  const [quoteError, setQuoteError] = createSignal<string | null>(null);

  const dir = () => props.names.dir.latest;
  const payers = () =>
    [...(dir()?.payers.values() ?? [])].map((p) => ({ value: p.id, label: p.name }));
  const payees = () =>
    [...(dir()?.payees.values() ?? [])].map((p) => ({
      value: p.id,
      label: p.name,
      description: p.connect.status === "connected" ? undefined : "Has not connected Stripe yet",
    }));
  const pipes = () =>
    [...(dir()?.pipes.values() ?? [])].map((p) => ({
      value: p.id,
      label: p.name,
      disabled: !p.usable,
    }));

  const params = (): OpenFlowParams | null => {
    const a = amount().trim();
    if (!payer() || !payee() || !/^\d+(\.\d{1,2})?$/.test(a)) return null;
    return {
      payer: payer() ?? "",
      payee: payee() ?? "",
      pipe: pipe() ?? undefined,
      rate: { amount: a, currency: "USD", per: per() },
      cap: cap().trim() ? { amount: cap().trim(), currency: "USD" } : undefined,
      reference: reference().trim() || undefined,
    };
  };

  // The quote: fees per second and per hour, the rail cost and who pays it, before anything opens.
  createEffect(
    on(params, (p) => {
      setQuote(null);
      setQuoteError(null);
      if (!p) return;
      const timer = setTimeout(() => {
        api.flows.quote(p).then(setQuote, (e) => setQuoteError(problemMessage(e)));
      }, 300);
      onCleanup(() => clearTimeout(timer));
    }),
  );

  const open = createAction(
    (key) => {
      const p = params();
      if (!p) throw new Error("Choose a payer, a payee and a rate.");
      return api.flows.open(p, { idempotencyKey: key });
    },
    { success: "Flow opened", failure: "Could not open the flow" },
  );
  const refusal = () => {
    const e = open.error();
    if (!(e instanceof EverPayError)) return null;
    if (e.slug === "payee_not_connected")
      return { text: e.detail, href: `/payees/${payee()}`, label: "Connect their Stripe account" };
    if (e.slug === "payer_has_no_payment_method")
      return { text: e.detail, href: `/payers/${payer()}`, label: "Save a payment method" };
    return { text: problemMessage(e), href: null, label: "" };
  };

  return (
    <Dialog
      open={props.open}
      onOpenChange={props.onOpenChange}
      title="Open a flow"
      description="Money starts accruing to the second from the moment it opens."
      class="max-w-xl"
    >
      <Form
        onSubmit={async () => {
          const flow = await open.act();
          if (flow) {
            props.onOpenChange(false);
            navigate(`/flows/${flow.id}`);
          }
        }}
      >
        <Select
          label="Payer"
          value={payer()}
          onChange={setPayer}
          options={payers()}
          placeholder="Who pays"
        />
        <Select
          label="Payee"
          value={payee()}
          onChange={setPayee}
          options={payees()}
          placeholder="Who is paid"
        />
        <div class="grid grid-cols-2 gap-3">
          <TextField label="Rate (USD)" value={amount()} onChange={setAmount} inputMode="decimal" />
          <Select label="Per" value={per()} onChange={(v) => setPer(v as RatePer)} options={PER} />
        </div>
        <Select
          label="Pipe"
          value={pipe()}
          onChange={setPipe}
          options={pipes()}
          placeholder="The payer's default"
          description="Leave empty to use the payer's default pipe."
        />
        <div class="grid grid-cols-2 gap-3">
          <TextField
            label="Cap (optional, USD)"
            value={cap()}
            onChange={setCap}
            inputMode="decimal"
            description="The flow stops when it reaches this."
          />
          <TextField label="Reference (optional)" value={reference()} onChange={setReference} />
        </div>

        <Show when={quote()}>
          {(q) => (
            <div class="rounded-lg border border-border bg-surface-secondary p-3 text-sm">
              <p class="mb-1 text-xs font-medium text-muted-foreground">Before it opens</p>
              <dl>
                <Detail label="Ever's fee">
                  <FeeText fee={q().fees.ever} />
                </Detail>
                <Show when={q().fees.application}>
                  {(f) => (
                    <Detail label="Platform fee">
                      <FeeText fee={f()} />
                    </Detail>
                  )}
                </Show>
                <For each={q().fees.rail}>
                  {(r) => <Detail label="Rail cost">{formatRailCost(r)}</Detail>}
                </For>
              </dl>
              <For each={q().compliance_notes}>
                {(n) => <p class="mt-2 text-xs text-muted-foreground">{n.text}</p>}
              </For>
            </div>
          )}
        </Show>
        <Show when={quoteError()}>
          <p class="text-xs text-muted-foreground">No quote yet: {quoteError()}</p>
        </Show>
        <Show when={refusal()}>
          {(r) => (
            <Alert tone="danger">
              {r().text}
              <Show when={r().href}>
                {(href) => (
                  <a class="ml-1 underline" href={href()}>
                    {r().label}
                  </a>
                )}
              </Show>
            </Alert>
          )}
        </Show>
        <div class="flex justify-end gap-2">
          <Button variant="secondary" onClick={() => props.onOpenChange(false)}>
            Cancel
          </Button>
          <Button type="submit" loading={open.busy()} disabled={!params()}>
            Open flow
          </Button>
        </div>
      </Form>
    </Dialog>
  );
}
