// SPDX-License-Identifier: Apache-2.0
/**
 * The payee view, ticker-first (doc 10 §2, spec 006 FR-067): the live **earned** number ticking
 * to the second, the promise beneath it, period totals beside it, then **charged so far** and
 * **in your Stripe balance** as separate numbers, the Stripe dashboard link, the connect state,
 * the flows with their state lines, the charges and a monthly statement. Used by the account's
 * payee page and by the payee's own portal.
 */

import { instantToMs, msToNs } from "@ever-pay/api-client";
import type { Charge, Flow, Payee, PayeeBalance } from "@ever-pay/api-client/types";
import {
  Alert,
  Badge,
  Button,
  Card,
  CardContent,
  connectStatusText,
  EARNED_HELP,
  EarnedTicker,
  flowStateLine,
  formatAsOf,
  formatMinor,
  LinkButton,
  MoneyText,
  nextChargeText,
  PAYEE_PROMISE,
  PageHeader,
  PROVIDER_FIGURES_NOTE,
  possessive,
  Section,
  STRIPE_DASHBOARD_LINE,
  standingText,
  TickerPauseButton,
} from "@ever-pay/kit";
import { EarnedTotal } from "@ever-pay/live";
import { type TickerSource, totalSource } from "@ever-pay/live/solid";
import { createComputed, createSignal, For, type JSX, Show } from "solid-js";
import { createAction } from "../lib/actions";
import { api } from "../lib/api";
import { useGo } from "../lib/go";
import { freezeAfter, ingestSyncs, useRefresh, useSyncs, useTopics } from "../lib/live";
import { safeUrl } from "../lib/safe-url";
import { ConfirmDialog, LiveNote } from "./common";
import { StatementSection } from "./StatementSection";
import { ChargesTable, FlowsTable } from "./tables";

export interface PayeeData {
  payee: Payee;
  balance: PayeeBalance;
  flows: Flow[];
  charges: Charge[];
}

/** Sums succeeded captures and charges since an instant (refunds subtract). */
function chargedSince(charges: Charge[], fromMs: number): bigint {
  let total = 0n;
  for (const c of charges) {
    if (c.status !== "succeeded" || c.kind === "authorize") continue;
    if (instantToMs(c.created) < fromMs) continue;
    const minor = BigInt(c.amount.minor);
    total += c.kind === "refund" ? -minor : minor;
  }
  return total;
}

/** The server's lower-case label as a heading, or the fallback. */
function sentenceCase(label: string | undefined, fallback: string): string {
  return label ? label.charAt(0).toUpperCase() + label.slice(1) : fallback;
}

function startOfToday(): number {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

function startOfWeek(): number {
  const d = new Date(startOfToday());
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return d.getTime();
}

export function PayeeHome(props: {
  data: PayeeData;
  refetch: () => void;
  /** The payee's own view (the portal): "your", and no account actions. */
  self?: boolean;
  /** Portal sessions are read-only. */
  readOnly?: boolean;
  payerName: (id: string) => string;
  actions?: JSX.Element;
}) {
  const d = () => props.data;
  const go = useGo();
  useTopics(() => [`payee:${d().payee.id}`]);
  useRefresh(props.refetch);

  // The ticking total: the server's floored `earned` plus each running flow's exact accrual since.
  const [source, setSource] = createSignal<TickerSource | null>(null);
  let total: EarnedTotal | null = null;
  createComputed(() => {
    const b = d().balance;
    ingestSyncs(b.live);
    total = new EarnedTotal(b.earned, b.live, msToNs(Date.now()));
    setSource(totalSource(total));
  });
  useSyncs((sync) => {
    if (!total) return;
    if (total.update(sync)) setSource(totalSource(total));
    else if (d().flows.some((f) => f.id === sync.flow)) props.refetch();
  });

  const name = () => d().payee.name;
  const promise = () =>
    props.self
      ? PAYEE_PROMISE
      : `Every second is billed to the payer and lands in ${possessive(name())} own Stripe account.`;
  const running = () => d().flows.filter((f) => f.status === "active");
  const paused = () => d().flows.filter((f) => f.status === "paused" || f.status === "frozen");
  const nextCharge = () =>
    running()
      .map((f) => f.next_charge)
      .filter((n) => n !== null)
      .sort((a, b) => (a.at < b.at ? -1 : 1))[0] ?? null;
  const currency = () => d().balance.earned.currency;
  const failedCharge = (f: Flow) =>
    d().charges.find((c) => c.flow === f.id && c.status === "failed");
  const connected = () => d().payee.connect.status === "connected";
  const labels = () => d().balance.labels ?? {};

  const connect = createAction(
    async (key) => {
      const s = await api.payees.connectSession(
        d().payee.id,
        { return_url: window.location.href },
        { idempotencyKey: key },
      );
      go(s.url);
      return s;
    },
    { failure: "Could not start connecting" },
  );
  const [confirmDisconnect, setConfirmDisconnect] = createSignal(false);
  const disconnect = createAction(
    (key) => api.payees.disconnect(d().payee.id, { idempotencyKey: key }),
    {
      success: "Stripe account disconnected",
      failure: "Could not disconnect",
    },
  );

  return (
    <div>
      <PageHeader
        title={props.self ? "Your earnings" : name()}
        eyebrow={
          <span class="flex flex-wrap items-center gap-2">
            <Badge tone={d().payee.standing === "can_receive" ? "success" : "warning"}>
              {standingText(d().payee.standing)}
            </Badge>
            <LiveNote />
          </span>
        }
        description={props.self ? name() : (d().payee.email ?? undefined)}
        actions={props.actions}
      />

      {/* The ticker, anchored: earned, the promise, the period totals. */}
      <Card class="mb-6">
        <CardContent class="pt-5">
          <div class="flex flex-wrap items-start justify-between gap-6">
            <div class="min-w-0">
              <EarnedTicker
                source={source}
                currency={currency()}
                freezeAfter={freezeAfter}
                label={sentenceCase(labels().earned, "Earned")}
                state={running().length ? "Running" : "Not running"}
                footnote={
                  <span>
                    {running().length
                      ? `${running().length} flow${running().length === 1 ? "" : "s"} running`
                      : "Nothing is running right now"}
                  </span>
                }
              />
              <p class="mt-3 max-w-xl text-sm">{promise()}</p>
              <details class="mt-2 max-w-xl text-xs text-muted-foreground">
                <summary class="cursor-pointer">How earned is counted</summary>
                <p class="mt-1">{EARNED_HELP}</p>
              </details>
            </div>
            <div class="flex flex-col items-end gap-3">
              <TickerPauseButton />
              <dl class="text-right text-sm">
                <dt class="text-xs text-muted-foreground">Charged today</dt>
                <dd class="money">
                  {formatMinor(chargedSince(d().charges, startOfToday()), currency())}
                </dd>
                <dt class="mt-2 text-xs text-muted-foreground">This week</dt>
                <dd class="money">
                  {formatMinor(chargedSince(d().charges, startOfWeek()), currency())}
                </dd>
              </dl>
            </div>
          </div>
        </CardContent>
      </Card>

      <For each={paused()}>
        {(f) => (
          <Alert tone="warning" class="mb-3">
            {flowStateLine(f, {
              payerName: props.payerName(f.payer),
              failedCharge: failedCharge(f),
              methodKind: f.funding?.mode === "charge" ? "us_bank_account" : "card",
            })}
          </Alert>
        )}
      </For>

      {/* Three honest numbers, three separate accounts. */}
      <div class="mb-6 grid gap-4 md:grid-cols-2">
        <Card>
          <CardContent class="pt-5">
            <p class="text-xs font-medium text-muted-foreground">
              {sentenceCase(labels().charged, "Charged so far")}
            </p>
            <p class="money mt-1 text-2xl font-semibold">
              <MoneyText money={d().balance.charged} />
            </p>
            <p class="mt-1 text-xs text-muted-foreground">
              What has actually been charged to payers: captured blocks and settled windows.
            </p>
            <p class="mt-2 text-sm">
              Next charge: <span class="money">{nextChargeText(nextCharge())}</span>
            </p>
          </CardContent>
        </Card>
        <Card>
          <CardContent class="pt-5">
            <p class="text-xs font-medium text-muted-foreground">
              {props.self ? "In your Stripe balance" : `In ${possessive(name())} Stripe balance`}
            </p>
            <Show
              when={d().balance.provider_balance}
              fallback={
                <p class="mt-1 text-sm text-muted-foreground">
                  {connected() ? "Not mirrored yet." : "Connect a Stripe account to see it."}
                </p>
              }
            >
              {(pb) => (
                <>
                  <p class="money mt-1 text-2xl font-semibold">
                    <MoneyText money={pb().available} />{" "}
                    <span class="text-sm font-normal text-muted-foreground">available</span>
                  </p>
                  <p class="money text-sm text-muted-foreground">
                    <MoneyText money={pb().pending} /> pending · {formatAsOf(pb().as_of)}
                  </p>
                  <p class="mt-1 text-xs text-muted-foreground">
                    {props.self
                      ? PROVIDER_FIGURES_NOTE
                      : "Stripe's own figures for their account, mirrored here."}
                  </p>
                </>
              )}
            </Show>
            <Show when={safeUrl(d().payee.connect.dashboard_url)}>
              {(url) => (
                <p class="mt-2 text-sm">
                  <a
                    class="text-primary hover:underline"
                    href={url()}
                    target="_blank"
                    rel="noopener"
                  >
                    {props.self
                      ? STRIPE_DASHBOARD_LINE
                      : "Payouts, instant payouts, disputes and tax forms are in their Stripe dashboard."}{" "}
                    →
                  </a>
                </p>
              )}
            </Show>
          </CardContent>
        </Card>
      </div>

      <Section
        title="Stripe account"
        description={
          connected()
            ? props.self
              ? "On this pipe you are Stripe's own customer: Ever Pay moves no money of yours."
              : "On this pipe the payee is Stripe's own customer: Ever Pay moves no money of theirs."
            : "Connecting a Stripe account is the whole onboarding: Stripe's own page, an existing account or a new one."
        }
        actions={
          <Show when={!props.readOnly}>
            <Show
              when={connected()}
              fallback={
                <Button loading={connect.busy()} onClick={() => void connect.act()}>
                  {d().payee.connect.status === "needs_connect"
                    ? "Connect a Stripe account"
                    : "Reconnect"}
                </Button>
              }
            >
              <Button variant="secondary" onClick={() => setConfirmDisconnect(true)}>
                Disconnect
              </Button>
            </Show>
          </Show>
        }
      >
        <p class="text-sm">
          <Badge tone={connected() ? "success" : "warning"}>
            {connectStatusText(d().payee.connect.status)}
          </Badge>
          <Show when={d().payee.connect.account_id}>
            <span class="ml-2 font-mono text-xs text-muted-foreground">
              {d().payee.connect.account_id}
            </span>
          </Show>
        </p>
        <Show when={connected() && safeUrl(d().payee.connect.dashboard_url)}>
          {(url) => (
            <LinkButton
              class="mt-3"
              variant="secondary"
              size="sm"
              href={url() as string}
              target="_blank"
              rel="noopener"
            >
              Open the Stripe dashboard
            </LinkButton>
          )}
        </Show>
      </Section>

      <Section title="Flows" description="Each payer, the rate, the state and the next charge.">
        <FlowsTable flows={d().flows} payerName={props.payerName} show="payer" />
      </Section>

      <Section title="Charges" description="Every charge made on your account, with its status.">
        <ChargesTable charges={d().charges} party={(c) => props.payerName(c.payer)} />
      </Section>

      <StatementSection
        party={d().payee.id}
        charges={d().charges}
        flows={d().flows}
        counterparty={(c) => props.payerName(c.payer)}
      />

      <ConfirmDialog
        open={confirmDisconnect()}
        onOpenChange={setConfirmDisconnect}
        title="Disconnect the Stripe account?"
        description="Running flows pause until an account is connected again. What has been earned stays earned."
        confirmLabel="Disconnect"
        destructive
        busy={disconnect.busy()}
        onConfirm={async () => {
          if (await disconnect.act()) {
            setConfirmDisconnect(false);
            props.refetch();
          }
        }}
      />
    </div>
  );
}
