// SPDX-License-Identifier: Apache-2.0
/**
 * The staff console (pay-admin.ever.co, its own origin): accounts, reconciliation cases,
 * disputes with their evidence packs, plugin state and flags, the pipes notes catalogue, ledger
 * verification and the mirror check, and the audit log. Every staff action is an audit row on the
 * server. Read-mostly: the two buttons are the ledger walk and the mirror check.
 */

import { classifyProblem, createAdminClient, problemMessage } from "@ever-pay/api-client";
import type { LedgerVerification } from "@ever-pay/api-client/types";
import {
  Alert,
  Badge,
  Button,
  Card,
  CardContent,
  Detail,
  Form,
  formatMinor,
  InstantText,
  Loaded,
  Logo,
  PageHeader,
  ProblemState,
  Section,
  Table,
  TextField,
  Toaster,
  toast,
  toggleTheme,
} from "@ever-pay/kit";
import { A, Route, Router, type RouteSectionProps } from "@solidjs/router";
import { createResource, createSignal, For, type JSX, Show } from "solid-js";

const KEY = "ever-pay-admin-key";

function storedKey(): string {
  try {
    return sessionStorage.getItem(KEY) ?? "";
  } catch {
    return "";
  }
}

const [adminKey, setAdminKeySignal] = createSignal(storedKey());

function setAdminKey(value: string) {
  setAdminKeySignal(value);
  try {
    if (value) sessionStorage.setItem(KEY, value);
    else sessionStorage.removeItem(KEY);
  } catch {
    // storage blocked: the key lasts for this page only
  }
}

/** The staff client: the admin key when one is entered, else the staff session cookie. */
const client = () => createAdminClient({ apiKey: adminKey() || undefined });

const NAV = [
  { href: "/", label: "Overview", end: true },
  { href: "/accounts", label: "Accounts" },
  { href: "/reconciliation", label: "Reconciliation" },
  { href: "/disputes", label: "Disputes" },
  { href: "/plugins", label: "Plugins and flags" },
  { href: "/pipes", label: "Pipes notes" },
  { href: "/audit", label: "Audit log" },
];

/** A load that reloads when the admin key changes. */
function useAdmin<T>(load: (c: ReturnType<typeof createAdminClient>) => Promise<T>) {
  return createResource(client, load);
}

/** Shown when the server answers 403/401: staff only. */
function StaffGate(props: { error: unknown; retry: () => void }) {
  const [value, setValue] = createSignal("");
  const denied = () => {
    const kind = classifyProblem(props.error);
    return kind === "forbidden" || kind === "unauthenticated";
  };
  return (
    <Show
      when={denied()}
      fallback={<ProblemState error={props.error} subject="this" onRetry={props.retry} />}
    >
      <Card class="mx-auto max-w-md">
        <CardContent class="space-y-4 pt-6">
          <h2 class="text-lg font-semibold">Staff only</h2>
          <p class="text-sm text-muted-foreground">
            Sign in to the dashboard with a staff email on this host, or enter the deployment's
            admin key. The key stays in this tab only.
          </p>
          <Form
            onSubmit={() => {
              setAdminKey(value().trim());
              props.retry();
            }}
          >
            <TextField
              label="Admin key"
              type="password"
              value={value()}
              onChange={setValue}
              autocomplete="off"
            />
            <Button type="submit" disabled={value().trim().length < 32}>
              Use this key
            </Button>
          </Form>
        </CardContent>
      </Card>
    </Show>
  );
}

function Guarded<T>(props: {
  resource: ReturnType<typeof useAdmin<T>>[0];
  retry: () => void;
  subject: string;
  children: (value: () => NonNullable<T>) => JSX.Element;
}) {
  return (
    <Show
      when={!props.resource.error}
      fallback={<StaffGate error={props.resource.error} retry={props.retry} />}
    >
      <Loaded resource={props.resource} subject={props.subject} onRetry={props.retry}>
        {(v) => props.children(v)}
      </Loaded>
    </Show>
  );
}

function Layout(props: RouteSectionProps) {
  return (
    <div class="min-h-screen lg:flex">
      <aside class="border-b border-sidebar-border bg-sidebar lg:sticky lg:top-0 lg:h-screen lg:w-56 lg:shrink-0 lg:border-r lg:border-b-0">
        <div class="flex items-center gap-2 px-4 py-1.5 lg:py-3.5">
          <Logo />
          <span class="text-sm text-muted-foreground">staff</span>
        </div>
        <nav aria-label="Staff" class="flex gap-1 overflow-x-auto px-2 pb-2 lg:flex-col lg:px-3">
          <For each={NAV}>
            {(item) => (
              <A
                href={item.href}
                end={item.end}
                class="whitespace-nowrap rounded-md px-3 py-1.5 text-sm text-muted-foreground hover:bg-surface-secondary hover:text-foreground"
                activeClass="bg-surface-secondary !text-foreground font-medium"
              >
                {item.label}
              </A>
            )}
          </For>
        </nav>
      </aside>
      <div class="min-w-0 flex-1">
        <header class="flex items-center justify-end gap-2 border-b border-border px-4 py-3 sm:px-6">
          <Show when={adminKey()}>
            <Button variant="secondary" size="sm" onClick={() => setAdminKey("")}>
              Forget the admin key
            </Button>
          </Show>
          <Button
            variant="ghost"
            size="sm"
            onClick={toggleTheme}
            aria-label="Switch between dark and light"
          >
            Theme
          </Button>
        </header>
        <main class="mx-auto w-full max-w-6xl px-4 py-6 sm:px-6">{props.children}</main>
      </div>
    </div>
  );
}

function Overview() {
  const [data, { refetch }] = useAdmin((c) => c.overview());
  const [report, setReport] = createSignal<LedgerVerification | null>(null);
  const [busy, setBusy] = createSignal<"ledger" | "mirror" | null>(null);
  const verify = async () => {
    setBusy("ledger");
    try {
      setReport(await client().verifyLedger());
    } catch (e) {
      toast("The ledger walk failed", { description: problemMessage(e), tone: "danger" });
    } finally {
      setBusy(null);
    }
  };
  const mirror = async () => {
    setBusy("mirror");
    try {
      const r = await client().mirrorCheck();
      toast(
        r.cases_opened ? `${r.cases_opened} case(s) opened` : "The mirror check found nothing",
        { tone: "success" },
      );
      void refetch();
    } catch (e) {
      toast("The mirror check failed", { description: problemMessage(e), tone: "danger" });
    } finally {
      setBusy(null);
    }
  };
  return (
    <div>
      <PageHeader
        title="Overview"
        actions={
          <>
            <Button loading={busy() === "ledger"} onClick={() => void verify()}>
              Verify the ledger
            </Button>
            <Button variant="secondary" loading={busy() === "mirror"} onClick={() => void mirror()}>
              Run the mirror check
            </Button>
          </>
        }
      />
      <Guarded resource={data} retry={() => void refetch()} subject="the overview">
        {(d) => (
          <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
            <Stat label="Accounts" value={String(d().counts.accounts)} />
            <Stat label="Payees · payers" value={`${d().counts.payees} · ${d().counts.payers}`} />
            <Stat
              label="Flows running · paused"
              value={`${d().counts.flows_active} · ${d().counts.flows_paused}`}
            />
            <Stat label="Ledger entries" value={String(d().counts.ledger_entries)} />
            <Stat
              label="Charged (succeeded)"
              value={formatMinor(BigInt(d().counts.charges_succeeded_minor), "USD")}
            />
            <Stat
              label="Application fees"
              value={formatMinor(BigInt(d().counts.application_fees_minor), "USD")}
            />
            <Stat
              label="Open reconciliation cases"
              value={String(d().counts.open_cases)}
              warn={d().counts.open_cases > 0}
            />
            <Stat
              label="Open disputes"
              value={String(d().counts.open_disputes)}
              warn={d().counts.open_disputes > 0}
            />
          </div>
        )}
      </Guarded>
      <Show when={report()}>
        {(r) => (
          <Section
            title="Ledger verification"
            class="mt-6"
            description="Every shard walked: gapless sequences, each entry linked to the one before, every entry summing to zero, running totals matching the postings."
          >
            <Alert tone={r().findings.length ? "danger" : "success"} class="mb-4">
              {r().findings.length
                ? `${r().findings.length} finding(s) across ${r().shards} shard(s).`
                : `${r().entries} entries across ${r().shards} shard(s) check out.`}
            </Alert>
            <Show when={r().findings.length > 0}>
              <Table
                caption="Findings"
                rows={r().findings}
                rowKey={(f) => `${f.shard}:${f.seq}:${f.problem}`}
                columns={[
                  { header: "Shard", cell: (f) => <code class="text-xs">{f.shard}</code> },
                  { header: "Entry", cell: (f) => (f.seq === null ? "—" : String(f.seq)) },
                  { header: "Problem", cell: (f) => f.problem },
                ]}
              />
            </Show>
            <p class="mb-2 mt-4 text-xs font-medium text-muted-foreground">
              Shard heads (pin these elsewhere)
            </p>
            <dl>
              <For each={Object.entries(r().heads)}>
                {([shard, head]) => (
                  <Detail label={shard}>
                    <code class="break-all text-xs">{head}</code>
                  </Detail>
                )}
              </For>
            </dl>
          </Section>
        )}
      </Show>
    </div>
  );
}

function Stat(props: { label: string; value: string; warn?: boolean }) {
  return (
    <Card>
      <CardContent class="pt-5">
        <p class="text-xs text-muted-foreground">{props.label}</p>
        <p class={`money mt-1 text-2xl font-semibold ${props.warn ? "text-warning" : ""}`}>
          {props.value}
        </p>
      </CardContent>
    </Card>
  );
}

function Accounts() {
  const [data, { refetch }] = useAdmin((c) => c.accounts());
  return (
    <div>
      <PageHeader title="Accounts" description="Every tenancy, test and live twins." />
      <Section title="Accounts">
        <Guarded resource={data} retry={() => void refetch()} subject="accounts">
          {(d) => (
            <Table
              caption="Accounts"
              rows={d().data}
              rowKey={(a) => a.id}
              columns={[
                { header: "Name", cell: (a) => a.name },
                {
                  header: "Mode",
                  cell: (a) => (
                    <Badge tone={a.mode === "live" ? "success" : "warning"}>{a.mode}</Badge>
                  ),
                },
                {
                  header: "Ever's fee",
                  cell: (a) => (
                    <span class="money">
                      {formatMinor((12_000n * BigInt(a.ever_fee_ppm)) / 1_000_000n, "USD")} per hour
                      on a $120.00 per hour flow
                    </span>
                  ),
                },
                { header: "Created", cell: (a) => <InstantText value={a.created_at} /> },
                { header: "Id", wide: true, cell: (a) => <code class="text-xs">{a.id}</code> },
              ]}
            />
          )}
        </Guarded>
      </Section>
    </div>
  );
}

function Reconciliation() {
  const [data, { refetch }] = useAdmin((c) => c.reconciliationCases());
  return (
    <div>
      <PageHeader
        title="Reconciliation"
        description="Cases the daily mirror check opened: Ever's ledger against each payee's provider figures."
      />
      <Section title="Cases">
        <Guarded resource={data} retry={() => void refetch()} subject="reconciliation cases">
          {(d) => (
            <Table
              caption="Reconciliation cases"
              rows={d().data}
              rowKey={(c) => c.id}
              empty={
                <p class="py-6 text-center text-sm text-muted-foreground">
                  No cases. The ledger and the rails agree.
                </p>
              }
              columns={[
                { header: "Opened", cell: (c) => <InstantText value={c.opened_at} /> },
                { header: "Rail", cell: (c) => c.rail },
                { header: "Position", cell: (c) => <code class="text-xs">{c.position}</code> },
                {
                  header: "Ledger",
                  numeric: true,
                  cell: (c) => formatMinor(BigInt(c.ledger_minor), c.currency),
                },
                {
                  header: "Rail",
                  numeric: true,
                  cell: (c) => formatMinor(BigInt(c.rail_minor), c.currency),
                },
                {
                  header: "Difference",
                  numeric: true,
                  cell: (c) => formatMinor(BigInt(c.rail_minor - c.ledger_minor), c.currency),
                },
                {
                  header: "Status",
                  cell: (c) => (
                    <Badge tone={c.status === "open" ? "warning" : "success"}>{c.status}</Badge>
                  ),
                },
              ]}
            />
          )}
        </Guarded>
      </Section>
    </div>
  );
}

function Disputes() {
  const [data, { refetch }] = useAdmin((c) => c.disputes());
  return (
    <div>
      <PageHeader
        title="Disputes"
        description="On a direct pipe the payee is the merchant of record; Ever supplies the evidence pack."
      />
      <Section title="Disputes">
        <Guarded resource={data} retry={() => void refetch()} subject="disputes">
          {(d) => (
            <Table
              caption="Disputes"
              rows={d().data}
              rowKey={(x) => x.id}
              empty={<p class="py-6 text-center text-sm text-muted-foreground">No disputes.</p>}
              columns={[
                { header: "Opened", cell: (x) => <InstantText value={x.opened_at} /> },
                {
                  header: "Amount",
                  numeric: true,
                  cell: (x) => formatMinor(BigInt(x.amount_minor), "USD"),
                },
                {
                  header: "Status",
                  cell: (x) => (
                    <Badge tone={x.status === "open" ? "warning" : "neutral"}>
                      {x.outcome ?? x.status}
                    </Badge>
                  ),
                },
                { header: "Evidence due", cell: (x) => <InstantText value={x.evidence_due_at} /> },
                {
                  header: "Charge",
                  wide: true,
                  cell: (x) => <code class="text-xs">{x.charge_id}</code>,
                },
                {
                  header: "Evidence",
                  cell: (x) => (
                    <a
                      class="text-primary hover:underline"
                      href={client().evidenceUrl(x.id)}
                      target="_blank"
                      rel="noopener"
                    >
                      Evidence pack
                    </a>
                  ),
                },
              ]}
            />
          )}
        </Guarded>
      </Section>
    </div>
  );
}

function Plugins() {
  const [data, { refetch }] = useAdmin((c) => c.plugins());
  return (
    <div>
      <PageHeader
        title="Plugins and flags"
        description="What this deployment loaded, and its flags. Every flag is off unless the operator turned it on."
      />
      <Guarded resource={data} retry={() => void refetch()} subject="plugins">
        {(d) => (
          <>
            <Section title="Plugins">
              <Table
                caption="Plugins"
                rows={d().data}
                rowKey={(p) => p.id}
                columns={[
                  { header: "Plugin", cell: (p) => <code class="text-xs">{p.id}</code> },
                  { header: "Version", cell: (p) => p.version },
                  { header: "What it does", cell: (p) => p.description },
                ]}
              />
            </Section>
            <Section title="Flags" description={`Holding level: ${d().holding_level}.`}>
              <div class="flex flex-wrap gap-2">
                <For each={Object.entries(d().flags)}>
                  {([flag, on]) => (
                    <Badge tone={on ? "warning" : "neutral"}>
                      {flag} {on ? "on" : "off"}
                    </Badge>
                  )}
                </For>
              </div>
            </Section>
          </>
        )}
      </Guarded>
    </div>
  );
}

function PipeNotes() {
  const [data, { refetch }] = useAdmin((c) => c.pipeNotes());
  return (
    <div>
      <PageHeader
        title="Pipes notes"
        description="Every funding shape this deployment registers, with the note the pipe editor and the docs print."
      />
      <Guarded resource={data} retry={() => void refetch()} subject="the notes catalogue">
        {(d) => (
          <div class="space-y-3">
            <Show when={d().notes_version}>
              <p class="text-xs text-muted-foreground">Catalogue version {d().notes_version}</p>
            </Show>
            <For each={d().data}>
              {(shape) => (
                <Card>
                  <CardContent class="space-y-2 pt-5">
                    <div class="flex flex-wrap items-center gap-2">
                      <code class="text-sm font-medium">{shape.id}</code>
                      <Badge>{shape.class}</Badge>
                      <Badge tone={shape.implemented ? "success" : "neutral"}>
                        {shape.implemented ? "Built" : "Notes only"}
                      </Badge>
                      <For each={shape.flags_required}>
                        {(f) => <Badge tone="warning">needs {f}</Badge>}
                      </For>
                    </div>
                    <p class="text-sm">{shape.note}</p>
                    <p class="text-xs text-muted-foreground">
                      Rail {shape.rail} · modes {shape.modes.join(", ")}
                    </p>
                  </CardContent>
                </Card>
              )}
            </For>
          </div>
        )}
      </Guarded>
    </div>
  );
}

function Audit() {
  const [data, { refetch }] = useAdmin((c) => c.audit());
  return (
    <div>
      <PageHeader
        title="Audit log"
        description="Every action, by whom, and whether it was allowed."
      />
      <Section title="Latest">
        <Guarded resource={data} retry={() => void refetch()} subject="the audit log">
          {(d) => (
            <Table
              caption="Audit log"
              rows={d().data}
              rowKey={(e) => e.id}
              columns={[
                { header: "When", cell: (e) => <InstantText value={e.at} /> },
                { header: "Who", cell: (e) => e.actor },
                { header: "Action", cell: (e) => <code class="text-xs">{e.action}</code> },
                {
                  header: "On",
                  wide: true,
                  cell: (e) => (e.object_type ? `${e.object_type} ${e.object_id ?? ""}` : "—"),
                },
                {
                  header: "Decision",
                  cell: (e) => (
                    <Badge tone={e.decision === "allowed" ? "success" : "danger"}>
                      {e.decision}
                    </Badge>
                  ),
                },
              ]}
            />
          )}
        </Guarded>
      </Section>
    </div>
  );
}

export function App() {
  return (
    <>
      <Router root={Layout}>
        <Route path="/" component={Overview} />
        <Route path="/accounts" component={Accounts} />
        <Route path="/reconciliation" component={Reconciliation} />
        <Route path="/disputes" component={Disputes} />
        <Route path="/plugins" component={Plugins} />
        <Route path="/pipes" component={PipeNotes} />
        <Route path="/audit" component={Audit} />
        <Route
          path="*404"
          component={() => <p class="text-sm text-muted-foreground">Nothing here.</p>}
        />
      </Router>
      <Toaster />
    </>
  );
}
