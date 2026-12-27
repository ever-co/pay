// SPDX-License-Identifier: Apache-2.0
/**
 * The pipe editor (doc 10 §3.1): a form rendered from the pipe's settings; **as each setting is
 * chosen, its compliance note appears beside it** — never behind a tooltip. A choice whose flags
 * are off shows the flag, what it creates, and that the pipe cannot be used until the deployment
 * turns it on. Notes come from `POST /v1/pipes/preview` (live, as settings change); the bundled
 * catalogue covers a server that cannot preview yet. No fee here is a percentage: the sample shows
 * Ever's fee per second and per hour, and the rail's cost as its own line with who pays it.
 */

import { FALLBACK_PIPE_NOTES, problemMessage } from "@ever-pay/api-client";
import type {
  ComplianceNote,
  CostPayer,
  FlowQuote,
  FundingMode,
  FxPoint,
  HoldingLevel,
  PayoutControl,
  PipePreview,
  PipeSettings,
  ReleasePolicy,
} from "@ever-pay/api-client/types";
import {
  Alert,
  Badge,
  Button,
  Card,
  CardContent,
  Checkbox,
  Detail,
  FeeText,
  Form,
  formatRailCost,
  PageHeader,
  Select,
  type SelectOption,
  TextField,
} from "@ever-pay/kit";
import { useNavigate, useParams } from "@solidjs/router";
import { createEffect, createSignal, For, type JSX, on, onCleanup, Show } from "solid-js";
import { createAction } from "../lib/actions";
import { api } from "../lib/api";
import { useLoad, useSession } from "../lib/session";

interface Draft {
  name: string;
  funding_shape: string;
  holding_level: HoldingLevel;
  funding_rail: string;
  payout_rail: string;
  funding_modes: FundingMode[];
  rail_cost_payer: CostPayer;
  payout_control: PayoutControl;
  fx_point: FxPoint;
  release_policy: ReleasePolicy;
  currency: string;
  default: boolean;
}

const DEFAULT_DRAFT: Draft = {
  name: "",
  funding_shape: "stripe_direct",
  holding_level: "party",
  funding_rail: "stripe",
  payout_rail: "stripe",
  funding_modes: ["reserve", "charge"],
  rail_cost_payer: "payee",
  payout_control: "rail_schedule",
  fx_point: "transfer",
  release_policy: "tiered_at_risk",
  currency: "USD",
  default: false,
};

const SHAPE_LABELS: Record<string, string> = {
  stripe_direct: "Stripe direct — the payee is the merchant",
  polar_usage: "Polar usage — the payee is the merchant on Polar",
  stripe_cash_balance: "Stripe cash balance — a prefunded customer balance",
  stripe_card_reserve: "Stripe card reserve",
  stripe_connected_payer_debit: "Stripe connected payer debit",
  moov_wallet: "Moov balance",
  arrears_destination_charge: "Arrears destination charge",
  platform_prepay: "Platform prepay",
  own_account: "Your own account",
  digital_dollar: "Digital dollar",
};

const OPTIONS: Record<string, SelectOption[]> = {
  holding_level: [
    { value: "party", label: "Party — money moves between the parties' own accounts" },
    { value: "platform", label: "Platform — money rests on Ever's platform account" },
    { value: "own", label: "Own — your own accounts" },
  ],
  rail_cost_payer: [
    { value: "payee", label: "The payee" },
    { value: "payer", label: "The payer" },
    { value: "platform", label: "The platform" },
  ],
  payout_control: [
    { value: "rail_schedule", label: "The payee's own provider schedule" },
    { value: "ever_triggered", label: "Ever triggers payouts" },
  ],
  fx_point: [
    { value: "transfer", label: "At each settlement window" },
    { value: "payout", label: "At payout" },
  ],
  release_policy: [
    { value: "tiered_at_risk", label: "Tiered, at Ever's risk" },
    { value: "finality_wait", label: "Wait for finality" },
  ],
};

const MODES: { value: FundingMode; label: string }[] = [
  { value: "reserve", label: "Reserve — authorize a block, capture what accrued" },
  { value: "charge", label: "Charge — one debit per window" },
  { value: "prefund", label: "Prefund — the payer funds ahead" },
  { value: "arrears", label: "Arrears — charged after the fact" },
  { value: "manual", label: "Manual" },
];

export default function PipeEditor() {
  const params = useParams();
  const isNew = () => !params.id || params.id === "new";
  const session = useSession();
  const navigate = useNavigate();
  const [pipe] = useLoad(
    (id: string) => api.pipes.retrieve(id),
    () => (isNew() ? null : params.id),
  );
  const [draft, setDraft] = createSignal<Draft>({ ...DEFAULT_DRAFT });
  createEffect(
    on(
      () => pipe.latest,
      (p) => {
        if (p) {
          setDraft({
            name: p.name,
            funding_shape: p.funding_shape,
            holding_level: p.holding_level,
            funding_rail: p.funding_rail,
            payout_rail: p.payout_rail,
            funding_modes: p.funding_modes,
            rail_cost_payer: p.rail_cost_payer,
            payout_control: p.payout_control,
            fx_point: p.fx_point,
            release_policy: p.release_policy,
            currency: p.currency,
            default: p.default,
          });
        }
      },
    ),
  );
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) =>
    setDraft((d) => ({ ...d, [key]: value }));

  // Live notes for the draft, from the server; the bundled catalogue while it answers or if it can't.
  const [preview, setPreview] = createSignal<PipePreview | null>(null);
  createEffect(
    on(draft, (d) => {
      const timer = setTimeout(() => {
        const { name: _n, default: _d, ...settings } = d;
        api.pipes.preview(settings as PipeSettings).then(setPreview, () => setPreview(null));
      }, 200);
      onCleanup(() => clearTimeout(timer));
    }),
  );
  const notesFor = (setting: string, value: string): ComplianceNote[] => {
    const server = preview()?.compliance_notes.filter(
      (n) => n.setting === setting && n.value === value,
    );
    if (server?.length) return server;
    const catalogue = session.meta.latest?.pipe_notes ?? FALLBACK_PIPE_NOTES;
    const found = catalogue.filter((n) => n.setting === setting && n.value === value);
    if (found.length) return found;
    if (setting === "funding_shape") {
      const shape = session.meta.latest?.shapes?.find((s) => s.id === value);
      if (shape)
        return [{ setting, value, text: shape.note, flags_required: shape.flags_required }];
    }
    return [];
  };

  const shapes = (): SelectOption[] => {
    const registered = session.meta.latest?.shapes;
    const ids = registered?.length ? registered.map((s) => s.id) : Object.keys(SHAPE_LABELS);
    return ids.map((id) => {
      const s = registered?.find((x) => x.id === id);
      return {
        value: id,
        label: SHAPE_LABELS[id] ?? id,
        description:
          s && !s.implemented
            ? "Registered with its note; refuses flows until it is built"
            : undefined,
      };
    });
  };
  const rails = (): SelectOption[] => {
    const ids = new Set<string>(["stripe"]);
    for (const r of session.meta.latest?.rails ?? []) ids.add(r.id);
    if (session.meta.latest?.test_rail) ids.add(session.meta.latest.test_rail);
    return [...ids].map((id) => ({ value: id, label: id === "fake" ? "fake (test rail)" : id }));
  };

  // A sample: Ever's fee for a $120.00/h flow on this pipe, per second and per hour.
  const [sample, setSample] = createSignal("120.00");
  const [quote, setQuote] = createSignal<FlowQuote | null>(null);
  createEffect(
    on(sample, (amount) => {
      if (!/^\d+(\.\d{1,2})?$/.test(amount)) return;
      const timer = setTimeout(() => {
        api.flows
          .quote({
            payer: "",
            payee: "",
            pipe: isNew() ? undefined : params.id,
            rate: { amount, currency: draft().currency, per: "hour" },
          })
          .then(setQuote, () => setQuote(null));
      }, 300);
      onCleanup(() => clearTimeout(timer));
    }),
  );

  const save = createAction(
    (key) => {
      const d = draft();
      return isNew()
        ? api.pipes.create(d, { idempotencyKey: key })
        : api.pipes.update(params.id ?? "", d, { idempotencyKey: key });
    },
    { success: (p) => `${p.name} saved`, failure: "Could not save the pipe" },
  );

  const flagsOff = () => (preview()?.flags_required ?? []).filter((f) => !session.flag(f));

  return (
    <div>
      <PageHeader
        title={isNew() ? "New pipe" : (pipe.latest?.name ?? "Pipe")}
        description="Every setting shows its compliance note as you choose it. The notes are part of the form."
      />
      <Form
        onSubmit={async () => {
          const p = await save.act();
          if (p && isNew()) navigate(`/pipes/${p.id}`, { replace: true });
        }}
      >
        <Card>
          <CardContent class="space-y-6 pt-5">
            <Setting label="Name">
              <TextField
                label="Name"
                hideLabel
                value={draft().name}
                onChange={(v) => set("name", v)}
                required
              />
            </Setting>

            <Setting
              label="Funding shape"
              notes={notesFor("funding_shape", draft().funding_shape)}
              flagOn={session.flag}
            >
              <Select
                label="Funding shape"
                hideLabel
                value={draft().funding_shape}
                onChange={(v) => set("funding_shape", v)}
                options={shapes()}
              />
            </Setting>

            <Setting
              label="Who holds the money"
              notes={notesFor("holding_level", draft().holding_level)}
              flagOn={session.flag}
            >
              <Select
                label="Holding level"
                hideLabel
                value={draft().holding_level}
                onChange={(v) => set("holding_level", v as HoldingLevel)}
                options={OPTIONS.holding_level ?? []}
              />
            </Setting>

            <Setting label="Rails" notes={[]}>
              <div class="grid gap-3 sm:grid-cols-2">
                <Select
                  label="Funding rail"
                  value={draft().funding_rail}
                  onChange={(v) => set("funding_rail", v)}
                  options={rails()}
                />
                <Select
                  label="Payout rail"
                  value={draft().payout_rail}
                  onChange={(v) => set("payout_rail", v)}
                  options={rails()}
                />
              </div>
            </Setting>

            <Setting
              label="Funding modes"
              notes={draft().funding_modes.flatMap((m) => notesFor("funding_modes", m))}
              flagOn={session.flag}
            >
              <div class="space-y-2">
                <For each={MODES}>
                  {(m) => (
                    <Checkbox
                      label={m.label}
                      checked={draft().funding_modes.includes(m.value)}
                      onChange={(on) =>
                        set(
                          "funding_modes",
                          on
                            ? [...draft().funding_modes, m.value]
                            : draft().funding_modes.filter((x) => x !== m.value),
                        )
                      }
                    />
                  )}
                </For>
              </div>
            </Setting>

            <Setting
              label="Who pays the rail's cost"
              notes={notesFor("rail_cost_payer", draft().rail_cost_payer)}
              flagOn={session.flag}
            >
              <Select
                label="Rail cost paid by"
                hideLabel
                value={draft().rail_cost_payer}
                onChange={(v) => set("rail_cost_payer", v as CostPayer)}
                options={OPTIONS.rail_cost_payer ?? []}
              />
            </Setting>

            <Setting
              label="Payouts"
              notes={notesFor("payout_control", draft().payout_control)}
              flagOn={session.flag}
            >
              <Select
                label="Payout control"
                hideLabel
                value={draft().payout_control}
                onChange={(v) => set("payout_control", v as PayoutControl)}
                options={OPTIONS.payout_control ?? []}
              />
            </Setting>

            <Setting
              label="Currency conversion"
              notes={notesFor("fx_point", draft().fx_point)}
              flagOn={session.flag}
            >
              <Select
                label="FX point"
                hideLabel
                value={draft().fx_point}
                onChange={(v) => set("fx_point", v as FxPoint)}
                options={OPTIONS.fx_point ?? []}
              />
            </Setting>

            <Setting
              label="Release"
              notes={notesFor("release_policy", draft().release_policy)}
              flagOn={session.flag}
            >
              <Select
                label="Release policy"
                hideLabel
                value={draft().release_policy}
                onChange={(v) => set("release_policy", v as ReleasePolicy)}
                options={OPTIONS.release_policy ?? []}
              />
            </Setting>

            <Setting label="Default">
              <Checkbox
                label="Use this pipe for payers who do not name one"
                checked={draft().default}
                onChange={(v) => set("default", v)}
              />
            </Setting>
          </CardContent>
        </Card>

        <Show when={preview()?.refusal}>
          {(r) => (
            <Alert tone="danger" title="A flow on this pipe would be refused">
              {r().detail} ({r().slug})
            </Alert>
          )}
        </Show>
        <Show when={flagsOff().length > 0 && !preview()?.refusal}>
          <Alert tone="warning" title="Needs flags that are off">
            {flagsOff().join(", ")}: this pipe can be saved but not used until the deployment turns
            them on.
          </Alert>
        </Show>

        <Card>
          <CardContent class="space-y-3 pt-5">
            <h2 class="text-base font-semibold">Fees on this pipe</h2>
            <p class="text-sm text-muted-foreground">
              Every fee is shown per second and per hour, on every flow. Try a rate:
            </p>
            <TextField
              label="Sample rate (per hour)"
              value={sample()}
              onChange={setSample}
              inputMode="decimal"
              class="max-w-48"
            />
            <Show
              when={quote()}
              fallback={
                <p class="text-xs text-muted-foreground">
                  The fee appears here for the sample rate.
                </p>
              }
            >
              {(q) => (
                <dl>
                  <Detail label="Ever's fee">
                    <FeeText fee={q().fees.ever} />
                  </Detail>
                  <For each={q().fees.rail}>
                    {(r) => <Detail label="Rail cost">{formatRailCost(r)}</Detail>}
                  </For>
                </dl>
              )}
            </Show>
          </CardContent>
        </Card>

        <Show when={save.error()}>
          <Alert tone="danger">{problemMessage(save.error())}</Alert>
        </Show>
        <div class="flex justify-end gap-2">
          <Button variant="secondary" onClick={() => navigate("/pipes")}>
            Cancel
          </Button>
          <Button type="submit" loading={save.busy()} disabled={!draft().name.trim()}>
            {isNew() ? "Create pipe" : "Save pipe"}
          </Button>
        </div>
      </Form>
    </div>
  );
}

/** One setting: the control on the left, its notes beside it (never behind a tooltip). */
function Setting(props: {
  label: string;
  notes?: ComplianceNote[];
  flagOn?: (flag: string) => boolean;
  children: JSX.Element;
}) {
  return (
    <div class="grid gap-3 border-b border-border pb-5 last:border-0 last:pb-0 md:grid-cols-2">
      <div>
        <p class="mb-1.5 text-xs font-medium">{props.label}</p>
        {props.children}
      </div>
      <div class="space-y-2" aria-live="polite">
        <For each={props.notes ?? []}>
          {(note) => (
            <div class="rounded-lg border border-border bg-surface-secondary p-3 text-sm">
              <p>{note.text}</p>
              <Show when={note.flags_required.length > 0}>
                <div class="mt-2 flex flex-wrap gap-1.5">
                  <For each={note.flags_required}>
                    {(flag) => (
                      <Badge tone={props.flagOn?.(flag) ? "success" : "warning"}>
                        {flag} {props.flagOn?.(flag) ? "on" : "off"}
                      </Badge>
                    )}
                  </For>
                </div>
                <Show when={note.flags_required.some((f) => !props.flagOn?.(f))}>
                  <p class="mt-2 text-xs text-muted-foreground">
                    This deployment has the flag off: a pipe with this setting is refused
                    (pipe_requires_flag) until it is turned on, and when it is, the deployment
                    prints who holds the money at boot.
                  </p>
                </Show>
              </Show>
            </div>
          )}
        </For>
      </div>
    </div>
  );
}
