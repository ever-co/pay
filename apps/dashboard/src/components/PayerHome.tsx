// SPDX-License-Identifier: Apache-2.0
/**
 * The payer view, next-charge-first (doc 10 §3, spec 006 FR-068): *next charge: $120.00 at
 * 15:00 · charged today · this week*, never a draining counter (the per-second counter is a
 * drill-down the payer opts into). One card for the saved payment method with its mandate text
 * verbatim, the cadence in words and what happens when a charge fails. Then the flows with pause
 * reasons, the charges, the mandates and a statement. Used by the account's payer page and by the
 * payer's own portal.
 */

import type { Charge, Flow, Mandate, Payer } from "@ever-pay/api-client/types";
import {
  Alert,
  Badge,
  Button,
  Card,
  CardContent,
  Detail,
  EarnedTicker,
  FAILURE_BEHAVIOUR,
  flowStateLine,
  formatInstant,
  formatMoney,
  formatRate,
  InstantText,
  MoneyText,
  methodLabel,
  methodNoun,
  PageHeader,
  payerCadenceSentence,
  Section,
  Table,
  TickerPauseButton,
} from "@ever-pay/kit";
import { earnedNano } from "@ever-pay/live";
import type { TickerSource } from "@ever-pay/live/solid";
import { createComputed, createSignal, For, type JSX, Show } from "solid-js";
import { createAction } from "../lib/actions";
import { api } from "../lib/api";
import { useGo } from "../lib/go";
import { freezeAfter, hub, ingestSyncs, useRefresh, useSyncs, useTopics } from "../lib/live";
import { ConfirmDialog, LiveNote } from "./common";
import { StatementSection } from "./StatementSection";
import { ChargesTable, FlowsTable } from "./tables";

export interface PayerData {
  payer: Payer;
  flows: Flow[];
  charges: Charge[];
  mandates: Mandate[];
}

export function PayerHome(props: {
  data: PayerData;
  refetch: () => void;
  self?: boolean;
  readOnly?: boolean;
  payeeName: (id: string) => string;
  actions?: JSX.Element;
}) {
  const d = () => props.data;
  const go = useGo();
  useTopics(() => [`payer:${d().payer.id}`]);
  useRefresh(props.refetch);

  const method = () => d().payer.payment_methods.find((m) => m.status === "active") ?? null;
  const next = () => d().payer.charges.next;
  const paused = () => d().flows.filter((f) => f.status === "paused" || f.status === "frozen");
  const running = () => d().flows.filter((f) => f.status === "active");
  const failedCharge = (f: Flow) =>
    d().charges.find((c) => c.flow === f.id && c.status === "failed");

  // The per-second counter is a drill-down, opt-in (doc 10 §3): accrued on running flows.
  const [showCounter, setShowCounter] = createSignal(false);
  const [tick, setTick] = createSignal(0);
  useSyncs(() => setTick((n) => n + 1));
  createComputed(() => ingestSyncs(d().flows.map((f) => f.sync)));
  const counter = (): TickerSource | null => {
    tick();
    const flows = d().flows.filter((f) => f.status !== "closed");
    const syncs = flows.map((f) => hub.sync(f.id)).filter((s) => s !== undefined);
    if (syncs.length === 0) return null;
    return {
      earnedNano: (t) => syncs.reduce((sum, s) => sum + earnedNano(s, t), 0n),
      ticking: syncs.some((s) => s.accruing),
    };
  };

  const change = createAction(
    async (key, kind: "card" | "us_bank_account") => {
      const s = await api.payers.setupSession(
        d().payer.id,
        { kind, return_url: window.location.href },
        { idempotencyKey: key },
      );
      go(s.url);
      return s;
    },
    { failure: "Could not open the secure form" },
  );
  const [removing, setRemoving] = createSignal(false);
  const remove = createAction(
    (key) => {
      const pm = method();
      if (!pm) throw new Error("Nothing to remove.");
      return api.payers.removePaymentMethod(d().payer.id, pm.id, { idempotencyKey: key });
    },
    { success: "Payment method removed", failure: "Could not remove it" },
  );
  const revoke = createAction(
    (key, id: string) => api.mandates.revoke(id, { idempotencyKey: key }),
    {
      success: "Mandate revoked",
      failure: "Could not revoke the mandate",
    },
  );

  return (
    <div>
      <PageHeader
        title={props.self ? "Your charges" : d().payer.name}
        eyebrow={<LiveNote />}
        description={props.self ? d().payer.name : (d().payer.email ?? undefined)}
        actions={props.actions}
      />

      {/* The next charge first; today and this week beside it. */}
      <Card class="mb-6">
        <CardContent class="pt-5">
          <div class="flex flex-wrap items-end gap-x-10 gap-y-4">
            <div>
              <p class="text-xs font-medium text-muted-foreground">Next charge</p>
              <Show
                when={next()}
                fallback={<p class="mt-1 text-2xl font-semibold">None scheduled</p>}
              >
                {(n) => (
                  <p class="money mt-1 text-3xl font-semibold tracking-tight">
                    {formatMoney(n().amount)}
                    <span class="text-base font-normal text-muted-foreground">
                      {" "}
                      at {formatInstant(n().at)}
                    </span>
                  </p>
                )}
              </Show>
              <Show when={next()?.up_to}>
                <p class="text-xs text-muted-foreground">
                  At most; less if work stops before then.
                </p>
              </Show>
            </div>
            <div>
              <p class="text-xs text-muted-foreground">Charged today</p>
              <p class="money text-lg">
                <MoneyText money={d().payer.charges.today} />
              </p>
            </div>
            <div>
              <p class="text-xs text-muted-foreground">This week</p>
              <p class="money text-lg">
                <MoneyText money={d().payer.charges.this_week} />
              </p>
            </div>
          </div>
          <div class="mt-4">
            <Button
              variant="link"
              class="h-auto p-0 text-xs"
              onClick={() => setShowCounter(!showCounter())}
              aria-expanded={showCounter()}
            >
              {showCounter() ? "Hide the per-second counter" : "Show the per-second counter"}
            </Button>
            <Show when={showCounter()}>
              <div class="mt-3 flex flex-wrap items-end gap-4">
                <EarnedTicker
                  size="headline"
                  label="Accrued on your flows so far"
                  currency={running()[0]?.rate.currency ?? "USD"}
                  source={counter}
                  freezeAfter={freezeAfter}
                  state={running().length ? "Running" : "Not running"}
                />
                <TickerPauseButton />
              </div>
            </Show>
          </div>
        </CardContent>
      </Card>

      <For each={paused()}>
        {(f) => (
          <Alert tone="warning" class="mb-3">
            {flowStateLine(f, {
              payerName: d().payer.name,
              failedCharge: failedCharge(f),
              methodKind: method()?.kind,
              self: props.self,
            })}
          </Alert>
        )}
      </For>

      {/* One card: the method, the cadence, the failure behaviour. */}
      <Section
        title="Payment method"
        description="Saved once; charged on each payee's own Stripe account for the seconds worked."
        actions={
          <Show when={!props.readOnly}>
            <div class="flex flex-wrap gap-2">
              <Button
                variant="secondary"
                loading={change.busy()}
                onClick={() => void change.act(method()?.kind ?? "card")}
              >
                {method() ? `Change ${methodNoun(method()?.kind)}` : "Save a card"}
              </Button>
              <Show when={!method()}>
                <Button variant="secondary" onClick={() => void change.act("us_bank_account")}>
                  Save a bank account
                </Button>
              </Show>
            </div>
          </Show>
        }
      >
        <Show
          when={method()}
          fallback={
            <Alert tone="warning">
              No payment method saved. Flows cannot open until one is saved.
            </Alert>
          }
        >
          {(pm) => (
            <div class="space-y-3">
              <dl>
                <Detail label="Saved">
                  {methodLabel(pm())}
                  <Show when={pm().exp_month && pm().exp_year}>
                    <span class="text-muted-foreground">
                      {" "}
                      · expires {pm().exp_month}/{pm().exp_year}
                    </span>
                  </Show>
                </Detail>
                <Detail label="Cadence">{payerCadenceSentence(pm().kind)}</Detail>
                <Detail label="If a charge fails">{FAILURE_BEHAVIOUR}</Detail>
              </dl>
              <Show when={pm().mandate}>
                {(m) => (
                  <div class="rounded-lg border border-border bg-surface-secondary p-3">
                    <p class="text-xs font-medium text-muted-foreground">
                      The authorization you gave on {formatInstant(m().accepted_at)}
                    </p>
                    <p class="mt-1 whitespace-pre-line text-sm">{m().text}</p>
                  </div>
                )}
              </Show>
              <Show when={!props.readOnly}>
                <Button variant="ghost" size="sm" onClick={() => setRemoving(true)}>
                  Remove this {methodNoun(pm().kind)}
                </Button>
              </Show>
            </div>
          )}
        </Show>
      </Section>

      <Section
        title="Flows"
        description="Each payee, the rate, the state and the next charge. Open one to pause, resume, change the rate or close it."
      >
        <FlowsTable flows={d().flows} payeeName={props.payeeName} show="payee" ticking={false} />
      </Section>

      <Section title="Charges" description="Every charge, with its receipt.">
        <ChargesTable charges={d().charges} party={(c) => props.payeeName(c.payee)} />
      </Section>

      <Show when={d().mandates.length > 0}>
        <Section
          title="Mandates"
          description="Standing permissions you gave platforms and agents to open flows for you."
        >
          <Table
            caption="Mandates"
            rows={d().mandates}
            rowKey={(m) => m.id}
            columns={[
              { header: "Granted to", cell: (m) => m.grantee.account ?? m.grantee.key ?? "—" },
              { header: "Up to", cell: (m) => (m.max_rate ? formatRate(m.max_rate) : "Any rate") },
              { header: "Expires", cell: (m) => <InstantText value={m.expires_at} /> },
              {
                header: "Status",
                cell: (m) => (
                  <Badge tone={m.revoked_at ? "neutral" : "success"}>
                    {m.revoked_at ? "Revoked" : "Active"}
                  </Badge>
                ),
              },
              {
                header: "",
                cell: (m) => (
                  <Show when={!m.revoked_at && !props.readOnly}>
                    <Button
                      size="sm"
                      variant="secondary"
                      loading={revoke.busy()}
                      onClick={async () => (await revoke.act(m.id)) && props.refetch()}
                    >
                      Revoke
                    </Button>
                  </Show>
                ),
              },
            ]}
          />
        </Section>
      </Show>

      <StatementSection
        party={d().payer.id}
        charges={d().charges}
        flows={d().flows}
        counterparty={(c) => props.payeeName(c.payee)}
      />

      <ConfirmDialog
        open={removing()}
        onOpenChange={setRemoving}
        title="Remove this payment method?"
        description="Running flows pause at their next charge until another method is saved."
        confirmLabel="Remove"
        destructive
        busy={remove.busy()}
        onConfirm={async () => {
          if (await remove.act()) {
            setRemoving(false);
            props.refetch();
          }
        }}
      />
    </div>
  );
}
