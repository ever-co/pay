// SPDX-License-Identifier: Apache-2.0
/**
 * A dev mock of the Ever Pay server: an in-memory backend behind a `fetch` function, so the whole
 * dashboard runs with no Rust server (`pnpm --filter @ever-pay/dashboard dev:mock`). Seeded with
 * a $120/h flow ticking on the fake rail, a paused flow whose bank debit failed, keys, a webhook
 * endpoint with deliveries, and the admin catalogue.
 *
 * The accrual arithmetic is the engine's (doc 04 §3.1): `floor(num × Δ / den)` per accruing
 * segment in `bigint`, checkpointed once a minute, so the mock's syncs are the same shape and
 * the same numbers a real server would send. It is a development aid, not a reference: the shared
 * vectors in `contracts/vectors/ticker.json` are the reference.
 */

import { minorToDecimal } from "./decimal";
import { msToNs, nsToInstant } from "./instant";
import { FALLBACK_PIPE_NOTES } from "./notes";
import type {
  AdminAccount,
  AdminDispute,
  AdminOverview,
  ApiKey,
  AuditEntry,
  Charge,
  Checkpoint,
  ComplianceNote,
  Dispute,
  Event,
  Flow,
  FlowFees,
  FundingShape,
  HostedSession,
  LedgerVerification,
  List,
  Meta,
  Payee,
  PayeeBalance,
  Payer,
  PaymentMethod,
  Pipe,
  RateParams,
  ReconciliationCase,
  Reservation,
  Segment,
  SignInProvider,
  Sync,
  TestClock,
  WebhookDelivery,
  WebhookEndpoint,
} from "./types";

const S = 1_000_000_000n;
const MIN = 60n * S;
const HOUR = 60n * MIN;
const NANO = 1_000_000_000n;

// ── Notes catalogue (doc 10 §3.1, doc 08 §2) ──────────────────────────────────

export const MOCK_PIPE_NOTES: ComplianceNote[] = FALLBACK_PIPE_NOTES;

const SHAPES: FundingShape[] = [
  ["stripe_direct", "direct", "stripe", ["reserve", "charge"], [], true],
  ["polar_usage", "direct", "polar", ["charge"], [], false],
  [
    "stripe_cash_balance",
    "balance",
    "stripe",
    ["prefund"],
    ["BALANCE_PIPES", "EVER_PAY_HOLDING=platform"],
    false,
  ],
  ["stripe_card_reserve", "balance", "stripe", ["reserve"], ["BALANCE_PIPES"], false],
  ["arrears_destination_charge", "balance", "stripe", ["arrears"], ["BALANCE_PIPES"], false],
  ["platform_prepay", "balance", "stripe", ["prefund"], ["BALANCE_PIPES", "PREPAY_TO_EVER"], false],
].map(([id, cls, rail, modes, flags, implemented]) => ({
  id: id as string,
  class: cls as string,
  rail: rail as string,
  modes: modes as FundingShape["modes"],
  flags_required: flags as string[],
  implemented: implemented as boolean,
  note:
    FALLBACK_PIPE_NOTES.find((n) => n.setting === "funding_shape" && n.value === id)?.text ??
    "Registered with its note; refuses flows until it is built.",
}));

const FLAGS: Record<string, boolean> = {
  BALANCE_PIPES: false,
  EVER_TRIGGERED_PAYOUTS: false,
  "EVER_PAY_HOLDING=platform": false,
  PREPAY_TO_EVER: false,
  PAYEE_RESERVES: false,
  CLIFFS_PENDING: false,
  EVALUATOR_RELEASE: false,
  ESCROW: false,
  WITHHOLD_FILER: false,
  W2_PAYROLL: false,
  OWN_ACCOUNTS: false,
  DIGITAL_DOLLAR_CUSTODY: false,
};

const CARD_TERMS =
  "You authorize the payee to charge this card for the time worked at the agreed rate: the amount is the rate times the seconds worked, in blocks of up to one hour. The first block is authorized in advance and only the time worked is captured. To stop charges, pause or close the flow.";
const ACH_MANDATE =
  "By saving this bank account you authorize debits for the time worked at the agreed rate, once a day, by the payee's connected accounts. Amounts vary with the time worked. You will be told 7 days before any change in timing. You may revoke this authorization by closing your flows.";

// ── Internal records ──────────────────────────────────────────────────────────

interface Seg {
  id: string;
  from: bigint;
  through: bigint | null;
  state: "accruing" | "paused" | "closed";
  reason: string | null;
  num: bigint;
  den: bigint;
  rate: RateParams;
}

interface FlowRec {
  id: string;
  created: bigint;
  payer: string;
  payee: string;
  pipe: string;
  status: Flow["status"];
  paused_reason: Flow["paused_reason"];
  rate: RateParams;
  num: bigint;
  den: bigint;
  mode: "reserve" | "charge";
  /** Length of a block (reserve) or window (charge). */
  blockNs: bigint;
  blockStart: bigint;
  reservation: string | null;
  declineNext: boolean;
  segments: Seg[];
  closedAt: bigint | null;
  reference: string | null;
  metadata: Record<string, string>;
  checkpoints: Checkpoint[];
  /** Cents booked by checkpoints so far. */
  settledMinor: bigint;
}

interface Dataset {
  livemode: boolean;
  account: { id: string; name: string };
  pipes: Pipe[];
  payees: Payee[];
  payers: Payer[];
  flows: FlowRec[];
  charges: Charge[];
  reservations: Reservation[];
  events: Event[];
  keys: ApiKey[];
  endpoints: WebhookEndpoint[];
  deliveries: WebhookDelivery[];
  clocks: TestClock[];
  disputes: Dispute[];
  sessions: Map<string, HostedSession & { target: string }>;
}

class MockProblem extends Error {
  constructor(
    readonly status: number,
    readonly slug: string,
    readonly detail: string,
    readonly extra: Record<string, unknown> = {},
  ) {
    super(detail);
  }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

let counter = 0;
const ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
function mkId(prefix: string): string {
  counter += 1;
  let n = counter;
  let tail = "";
  for (let i = 0; i < 10; i++) {
    tail = (ALPHABET[n % 32] ?? "0") + tail;
    n = Math.floor(n / 32);
  }
  // Deterministic, so the same seed gives the same ids after a reload (portal links keep working).
  return `${prefix}_01JMOCK${tail}`;
}

function gcd(a: bigint, b: bigint): bigint {
  let x = a < 0n ? -a : a;
  let y = b < 0n ? -b : b;
  while (y) [x, y] = [y, x % y];
  return x || 1n;
}

const PER_SECONDS: Record<string, bigint> = {
  second: 1n,
  minute: 60n,
  hour: 3600n,
  day: 86_400n,
  week: 604_800n,
  month: 2_592_000n,
};

/** `$120.00 per hour` → nanominor per nanosecond = minor per second, reduced (`10/3`). */
export function rateExactOf(rate: RateParams): { num: bigint; den: bigint } {
  const [whole = "0", frac = ""] = rate.amount.split(".");
  const minor = BigInt(whole + frac.padEnd(2, "0").slice(0, 2));
  const den = PER_SECONDS[rate.per] ?? 3600n;
  const g = gcd(minor, den);
  return { num: minor / g, den: den / g };
}

function money(minor: bigint, currency = "USD") {
  return { amount: minorToDecimal(minor, currency), currency, minor: Number(minor) };
}

function accrued(rec: FlowRec, t: bigint): bigint {
  let total = 0n;
  for (const s of rec.segments) {
    if (s.state !== "accruing") continue;
    const end = s.through === null ? t : s.through < t ? s.through : t;
    if (end > s.from) total += (s.num * (end - s.from)) / s.den;
  }
  return total;
}

function stopsAt(rec: FlowRec): bigint | null {
  if (rec.status !== "active") return null;
  return rec.mode === "reserve" ? rec.blockStart + rec.blockNs : null;
}

function settledThrough(rec: FlowRec, now: bigint): bigint {
  if (rec.status !== "active") {
    let through: bigint = rec.created;
    for (const s of rec.segments)
      if (s.state === "accruing" && s.through !== null) through = s.through;
    return through;
  }
  const minute = (now / MIN) * MIN;
  const stop = stopsAt(rec);
  let t = minute < rec.created ? rec.created : minute;
  if (stop !== null && t > stop) t = stop;
  return t;
}

function syncOf(rec: FlowRec, now: bigint): Sync {
  const through = settledThrough(rec, now);
  const total = accrued(rec, through);
  const stop = stopsAt(rec);
  return {
    flow: rec.id,
    settled: minorToDecimal(total / NANO, rec.rate.currency),
    residue_nano: (total % NANO).toString(),
    rate: { num: rec.num.toString(), den: rec.den.toString() },
    currency: rec.rate.currency,
    state: rec.status === "active" ? "accruing" : rec.status === "closed" ? "closed" : "paused",
    settled_through: nsToInstant(through),
    stops_at: stop === null ? null : nsToInstant(stop),
    server_now: nsToInstant(now),
    paused_reason: rec.paused_reason,
  };
}

function feesOf(rec: FlowRec): FlowFees {
  const bps = 50n; // 0.5 in hundredths; never shown as a fraction, only as money per second/hour
  const perHourMinor = (rec.num * bps * 3600n) / (rec.den * 10_000n);
  const perSecondMicro = (rec.num * bps * 1_000_000n) / (rec.den * 10_000n * 100n);
  const g = gcd(rec.num * bps, rec.den * 10_000n);
  const cur = rec.rate.currency;
  const blockMinor = (rec.num * rec.blockNs) / (rec.den * NANO);
  return {
    ever: {
      per_second: `0.${perSecondMicro.toString().padStart(6, "0")}`,
      per_hour: minorToDecimal(perHourMinor, cur),
      currency: cur,
      rate_exact: {
        num: ((rec.num * bps) / g).toString(),
        den: ((rec.den * 10_000n) / g).toString(),
      },
    },
    application: null,
    surcharge: null,
    rail:
      rec.mode === "reserve"
        ? [
            {
              event: "card_block_capture",
              amount: minorToDecimal((blockMinor * 29n) / 1000n + 30n, cur),
              currency: cur,
              paid_by: "payee",
              note: `Stripe's processing fee on a $${minorToDecimal(blockMinor, cur)} capture, as published 2026-10-31`,
            },
          ]
        : [
            {
              event: "bank_debit",
              amount: "5.00",
              currency: cur,
              paid_by: "payee",
              note: "Stripe's ACH Direct Debit fee, capped at $5.00 per debit, as published 2026-10-31",
            },
          ],
  };
}

// ── The backend ───────────────────────────────────────────────────────────────

type Listener = (
  message: { kind: "sync"; flow: FlowRec } | { kind: "event"; event: Event },
) => void;

export interface MockBackend {
  /** A `fetch` that answers the Ever Pay routes. */
  fetch: typeof fetch;
  /** Moves every flow forward to now (block captures, window debits). */
  tick(): void;
  /** Nanoseconds the mock considers "now". */
  now(): bigint;
}

export interface MockOptions {
  /** Wall-clock source in ms (tests pass a fake). */
  clock?: () => number;
  /** Delay per response in ms, so loading states are visible. Default 0. */
  latencyMs?: number;
  /** Start signed in (default true). */
  signedIn?: boolean;
  /**
   * The sign-in buttons `GET /v1/meta` offers, in order (default none: the dev email login only,
   * since the mock has no identity provider to send the browser to).
   */
  signInProviders?: SignInProvider[];
  /** The operator's Terms and Privacy Policy `GET /v1/meta` names (default none). */
  termsUrl?: string;
  privacyUrl?: string;
}

export function createMockBackend(options: MockOptions = {}): MockBackend {
  const clock = options.clock ?? (() => Date.now());
  const now = () => msToNs(clock());
  const listeners = new Set<Listener>();
  const idempotency = new Map<string, { status: number; body: unknown }>();
  let signedIn = options.signedIn ?? true;
  let mode: "test" | "live" = "test";
  let portalParty: { kind: "payee" | "payer"; id: string } | null = null;
  let eventSeq = 0;
  const eventLog: { seq: number; message: Parameters<Listener>[0] }[] = [];

  const datasets = { test: seed(false), live: seed(true) };
  const ds = () => datasets[mode];

  function broadcast(message: Parameters<Listener>[0]) {
    eventSeq += 1;
    eventLog.push({ seq: eventSeq, message });
    if (eventLog.length > 500) eventLog.shift();
    for (const l of listeners) l(message);
  }

  function emit(
    d: Dataset,
    type: string,
    related: { id: string; type: string },
    data: Record<string, unknown>,
  ) {
    const event: Event = {
      id: mkId("evt"),
      object: "event",
      type,
      created: nsToInstant(now()),
      livemode: d.livemode,
      related_object: { ...related, url: `/v1/${related.type}s/${related.id}` },
      data,
    };
    d.events.unshift(event);
    for (const ep of d.endpoints) {
      if (ep.status !== "enabled") continue;
      if (!ep.enabled_events.includes("*") && !ep.enabled_events.includes(type)) continue;
      d.deliveries.unshift({
        id: mkId("whd"),
        object: "webhook_delivery",
        endpoint: ep.id,
        event: event.id,
        event_type: type,
        status: "succeeded",
        response_status: 200,
        attempts: 1,
        next_attempt_at: null,
        created: event.created,
      });
    }
    if (d === ds()) broadcast({ kind: "event", event });
    return event;
  }

  function pushSync(d: Dataset, rec: FlowRec) {
    if (d === ds()) broadcast({ kind: "sync", flow: rec });
  }

  // ── seeding ────────────────────────────────────────────────────────────────

  function seed(livemode: boolean): Dataset {
    const t0 = now();
    const pipe: Pipe = {
      id: mkId("pipe"),
      object: "pipe",
      created: nsToInstant(t0 - 30n * 24n * HOUR),
      livemode,
      metadata: {},
      name: "Stripe direct",
      holding_level: "party",
      funding_shape: "stripe_direct",
      funding_rail: livemode ? "stripe" : "fake",
      payout_rail: livemode ? "stripe" : "fake",
      funding_modes: ["reserve", "charge"],
      rail_cost_payer: "payee",
      payout_control: "rail_schedule",
      fx_point: "transfer",
      release_policy: "tiered_at_risk",
      currency: "USD",
      flags_required: [],
      usable: true,
      default: true,
      compliance_notes: [],
    };
    pipe.compliance_notes = notesFor(pipe);
    const d: Dataset = {
      livemode,
      account: { id: livemode ? "acct_01JMOCKLIVE" : "acct_01JMOCKTEST", name: "Northwind Studio" },
      pipes: [pipe],
      payees: [],
      payers: [],
      flows: [],
      charges: [],
      reservations: [],
      events: [],
      keys: [],
      endpoints: [],
      deliveries: [],
      clocks: [],
      disputes: [],
      sessions: new Map(),
    };
    if (livemode) return d;

    const created = (agoNs: bigint) => nsToInstant(t0 - agoNs);
    const alice: Payee = {
      id: mkId("pye"),
      object: "payee",
      created: created(20n * 24n * HOUR),
      livemode,
      metadata: {},
      name: "Alice Martin",
      email: "alice@example.com",
      external_id: "freelancer-17",
      country: "US",
      connect: {
        provider: "stripe",
        account_id: "acct_1MockAlice",
        status: "connected",
        dashboard_url: "https://dashboard.stripe.com/test/dashboard",
      },
      standing: "can_receive",
    };
    const bo: Payee = {
      id: mkId("pye"),
      object: "payee",
      created: created(3n * 24n * HOUR),
      livemode,
      metadata: {},
      name: "Bo Chen",
      email: "bo@example.com",
      external_id: null,
      country: "US",
      connect: {
        provider: "stripe",
        account_id: null,
        status: "needs_connect",
        dashboard_url: null,
      },
      standing: "needs_connect",
    };
    d.payees.push(alice, bo);

    const card: PaymentMethod = {
      id: mkId("pm"),
      object: "payment_method",
      created: created(10n * 24n * HOUR),
      livemode,
      metadata: {},
      kind: "card",
      brand: "visa",
      last4: "4242",
      exp_month: 12,
      exp_year: 2029,
      mandate: { accepted_at: created(10n * 24n * HOUR), text: CARD_TERMS },
      status: "active",
      usable_on: [alice.id],
    };
    const bank: PaymentMethod = {
      id: mkId("pm"),
      object: "payment_method",
      created: created(5n * 24n * HOUR),
      livemode,
      metadata: {},
      kind: "us_bank_account",
      brand: "STRIPE TEST BANK",
      last4: "6789",
      exp_month: null,
      exp_year: null,
      mandate: { accepted_at: created(5n * 24n * HOUR), text: ACH_MANDATE },
      status: "active",
      usable_on: [alice.id],
    };
    const acme: Payer = {
      id: mkId("pyr"),
      object: "payer",
      created: created(12n * 24n * HOUR),
      livemode,
      metadata: {},
      name: "Acme Inc.",
      email: "billing@acme.example",
      external_id: "client-acme",
      default_pipe: pipe.id,
      payment_methods: [card],
      charges: { next: null, today: money(0n), this_week: money(0n) },
    };
    const globex: Payer = {
      id: mkId("pyr"),
      object: "payer",
      created: created(6n * 24n * HOUR),
      livemode,
      metadata: {},
      name: "Globex LLC",
      email: "ap@globex.example",
      external_id: null,
      default_pipe: pipe.id,
      payment_methods: [bank],
      charges: { next: null, today: money(0n), this_week: money(0n) },
    };
    d.payers.push(acme, globex);

    // The $120/h flow: opened 2 h 14 m 32 s ago, two captured blocks, the third block running.
    const open1 = t0 - (2n * HOUR + 14n * MIN + 32n * S);
    const r1 = { amount: "120.00", currency: "USD", per: "hour" } as const;
    const e1 = rateExactOf(r1);
    const flow1: FlowRec = {
      id: mkId("flow"),
      created: open1,
      payer: acme.id,
      payee: alice.id,
      pipe: pipe.id,
      status: "active",
      paused_reason: null,
      rate: { ...r1 },
      ...e1,
      mode: "reserve",
      blockNs: HOUR,
      blockStart: open1,
      reservation: null,
      declineNext: false,
      segments: [
        {
          id: mkId("seg"),
          from: open1,
          through: null,
          state: "accruing",
          reason: null,
          ...e1,
          rate: { ...r1 },
        },
      ],
      closedAt: null,
      reference: "contract:atlas-42",
      metadata: { project: "Atlas" },
      checkpoints: [],
      settledMinor: 0n,
    };
    authorizeBlock(d, flow1, open1);

    // A $45/h flow by bank debit, paused 3 h ago when its daily debit failed.
    const open2 = t0 - 27n * HOUR;
    const pause2 = t0 - 3n * HOUR;
    const r2 = { amount: "45.00", currency: "USD", per: "hour" } as const;
    const e2 = rateExactOf(r2);
    const flow2: FlowRec = {
      id: mkId("flow"),
      created: open2,
      payer: globex.id,
      payee: alice.id,
      pipe: pipe.id,
      status: "paused",
      paused_reason: "charge_failed",
      rate: { ...r2 },
      ...e2,
      mode: "charge",
      blockNs: 24n * HOUR,
      blockStart: pause2,
      reservation: null,
      declineNext: false,
      segments: [
        {
          id: mkId("seg"),
          from: open2,
          through: pause2,
          state: "accruing",
          reason: null,
          ...e2,
          rate: { ...r2 },
        },
        {
          id: mkId("seg"),
          from: pause2,
          through: null,
          state: "paused",
          reason: "charge_failed",
          ...e2,
          rate: { ...r2 },
        },
      ],
      closedAt: null,
      reference: null,
      metadata: {},
      checkpoints: [],
      settledMinor: 0n,
    };
    const debit = makeCharge(d, flow2, "charge", accrued(flow2, pause2) / NANO, open2, pause2);
    debit.status = "failed";
    debit.failure = { code: "account_closed", next_action_url: "/p/save-method/cs_01JMOCKFIX" };
    debit.created = nsToInstant(pause2);

    // A closed flow to Bo, for the history.
    const open3 = t0 - 5n * 24n * HOUR;
    const close3 = open3 + 90n * MIN;
    const r3 = { amount: "80.00", currency: "USD", per: "hour" } as const;
    const e3 = rateExactOf(r3);
    const flow3: FlowRec = {
      id: mkId("flow"),
      created: open3,
      payer: acme.id,
      payee: bo.id,
      pipe: pipe.id,
      status: "closed",
      paused_reason: null,
      rate: { ...r3 },
      ...e3,
      mode: "reserve",
      blockNs: HOUR,
      blockStart: close3,
      reservation: null,
      declineNext: false,
      segments: [
        {
          id: mkId("seg"),
          from: open3,
          through: close3,
          state: "accruing",
          reason: null,
          ...e3,
          rate: { ...r3 },
        },
      ],
      closedAt: close3,
      reference: null,
      metadata: {},
      checkpoints: [],
      settledMinor: 0n,
    };
    d.flows.push(flow1, flow2, flow3);
    makeCharge(d, flow3, "capture", 8000n, open3, open3 + HOUR).created = nsToInstant(open3 + HOUR);
    makeCharge(d, flow3, "capture", 4000n, open3 + HOUR, close3).created = nsToInstant(close3);

    // Bring flow 1 up to now: two captures and the third block authorized.
    advanceFlow(d, flow1, t0, true);

    // Events (oldest first, so the log reads newest first).
    const ev = (type: string, related: { id: string; type: string }, ago: bigint) => {
      const e: Event = {
        id: mkId("evt"),
        object: "event",
        type,
        created: nsToInstant(t0 - ago),
        livemode,
        related_object: { ...related, url: `/v1/${related.type}s/${related.id}` },
        data: {},
      };
      d.events.unshift(e);
      return e;
    };
    ev("payee.connected", { id: alice.id, type: "payee" }, 20n * 24n * HOUR);
    ev("payer.payment_method_saved", { id: acme.id, type: "payer" }, 10n * 24n * HOUR);
    ev("flow.opened", { id: flow2.id, type: "flow" }, 27n * HOUR);
    ev("charge.failed", { id: debit.id, type: "charge" }, 3n * HOUR);
    ev("flow.paused", { id: flow2.id, type: "flow" }, 3n * HOUR);
    ev("flow.opened", { id: flow1.id, type: "flow" }, 2n * HOUR + 14n * MIN + 32n * S);
    d.events.sort((a, b) => (a.created < b.created ? 1 : -1));

    d.keys.push(
      {
        id: mkId("key"),
        object: "api_key",
        created: created(15n * 24n * HOUR),
        livemode,
        metadata: {},
        name: "Website widgets",
        kind: "publishable",
        scopes: [],
        prefix: "pk_test",
        last4: "Wq3d",
        last_used_at: created(2n * MIN),
        status: "active",
      },
      {
        id: mkId("key"),
        object: "api_key",
        created: created(15n * 24n * HOUR),
        livemode,
        metadata: {},
        name: "Backend",
        kind: "secret",
        scopes: [],
        prefix: "sk_test",
        last4: "9fK2",
        last_used_at: created(40n * MIN),
        status: "active",
      },
    );
    const ep: WebhookEndpoint = {
      id: mkId("we"),
      object: "webhook_endpoint",
      created: created(14n * 24n * HOUR),
      livemode,
      metadata: {},
      url: "https://northwind.example/hooks/ever-pay",
      description: "Production handler",
      enabled_events: ["*"],
      status: "enabled",
    };
    d.endpoints.push(ep);
    for (const e of d.events.slice(0, 6)) {
      const failed = e.type === "charge.failed";
      d.deliveries.push({
        id: mkId("whd"),
        object: "webhook_delivery",
        endpoint: ep.id,
        event: e.id,
        event_type: e.type,
        status: failed ? "failed" : "succeeded",
        response_status: failed ? 500 : 200,
        attempts: failed ? 3 : 1,
        next_attempt_at: failed ? nsToInstant(t0 + 20n * MIN) : null,
        created: e.created,
      });
    }
    d.disputes.push({
      id: mkId("dsp"),
      object: "dispute",
      charge: d.charges.find((c) => c.flow === flow3.id)?.id ?? "",
      amount: money(4000n),
      status: "needs_response",
      reason: "product_not_received",
      evidence_due_by: nsToInstant(t0 + 6n * 24n * HOUR),
      evidence_export: null,
      created: created(24n * HOUR),
      livemode,
    });
    return d;
  }

  // ── engine-ish transitions ─────────────────────────────────────────────────

  function makeCharge(
    d: Dataset,
    rec: FlowRec,
    kind: Charge["kind"],
    minor: bigint,
    from: bigint,
    through: bigint,
  ): Charge {
    const charge: Charge = {
      id: mkId("chg"),
      object: "charge",
      flow: rec.id,
      payer: rec.payer,
      payee: rec.payee,
      pipe: rec.pipe,
      kind,
      amount: money(minor, rec.rate.currency),
      application_fee: money(
        kind === "authorize" ? 0n : (minor * 50n) / 10_000n,
        rec.rate.currency,
      ),
      rail_cost:
        kind === "authorize"
          ? null
          : money(
              rec.mode === "reserve" ? (minor * 29n) / 1000n + 30n : minor > 0n ? 500n : 0n,
              rec.rate.currency,
            ),
      rail_cost_paid_by: kind === "authorize" ? null : "payee",
      status: "succeeded",
      provider_ref: `${kind === "charge" ? "py" : "pi"}_mock${counter}`,
      block: { from: nsToInstant(from), through: nsToInstant(through) },
      failure: null,
      created: nsToInstant(from),
      livemode: d.livemode,
      receipt_url: null,
    };
    d.charges.unshift(charge);
    return charge;
  }

  function authorizeBlock(d: Dataset, rec: FlowRec, at: bigint) {
    rec.blockStart = at;
    const blockMinor = (rec.num * rec.blockNs) / (rec.den * NANO);
    const auth = makeCharge(d, rec, "authorize", blockMinor, at, at + rec.blockNs);
    auth.status = "pending";
    const rsv: Reservation = {
      id: mkId("rsv"),
      object: "reservation",
      created: nsToInstant(at),
      livemode: d.livemode,
      metadata: {},
      payer: rec.payer,
      payee: rec.payee,
      flow: rec.id,
      amount: money(blockMinor, rec.rate.currency),
      captured: null,
      expires_at: nsToInstant(at + 7n * 24n * HOUR),
      status: "active",
    };
    d.reservations.unshift(rsv);
    rec.reservation = rsv.id;
  }

  /** Books the cents accrued since the last checkpoint (doc 04 §3.3; the fee leg is the plug). */
  function checkpoint(rec: FlowRec, through: bigint, charge: string | null, reason: string) {
    const totalMinor = accrued(rec, through) / NANO;
    const gross = totalMinor - rec.settledMinor;
    rec.settledMinor = totalMinor;
    const payee = (gross * 9_950n) / 10_000n;
    const fee = gross - payee;
    const cur = rec.rate.currency;
    rec.checkpoints.unshift({
      id: mkId("chk"),
      object: "checkpoint",
      flow: rec.id,
      through: nsToInstant(through),
      gross: money(gross, cur),
      fees: { ever: money(fee, cur), application: money(0n, cur), surcharge: money(0n, cur) },
      net: money(payee, cur),
      charge,
      reason,
      created: nsToInstant(through),
    });
  }

  /** Captures what accrued in the running block [blockStart, at) and settles the reservation. */
  function captureBlock(d: Dataset, rec: FlowRec, at: bigint, silent: boolean) {
    const minor = accrued(rec, at) / NANO - accrued(rec, rec.blockStart) / NANO;
    const auth = d.charges.find(
      (c) => c.flow === rec.id && c.kind === "authorize" && c.status === "pending",
    );
    if (auth) auth.status = "succeeded";
    const rsv = d.reservations.find((r) => r.id === rec.reservation);
    if (rec.declineNext) {
      rec.declineNext = false;
      const failed = makeCharge(
        d,
        rec,
        rec.mode === "reserve" ? "capture" : "charge",
        minor,
        rec.blockStart,
        at,
      );
      failed.status = "failed";
      failed.failure = { code: "card_declined", next_action_url: "/p/save-method/cs_01JMOCKFIX" };
      failed.created = nsToInstant(at);
      if (rsv) rsv.status = "declined";
      pauseAt(d, rec, at, "charge_failed");
      if (!silent) {
        emit(d, "charge.failed", { id: failed.id, type: "charge" }, { flow: rec.id });
        emit(d, "flow.paused", { id: rec.id, type: "flow" }, { reason: "charge_failed" });
      }
      return;
    }
    const charge = makeCharge(
      d,
      rec,
      rec.mode === "reserve" ? "capture" : "charge",
      minor,
      rec.blockStart,
      at,
    );
    charge.created = nsToInstant(at);
    if (rsv) {
      rsv.status = "captured";
      rsv.captured = money(minor, rec.rate.currency);
    }
    rec.reservation = null;
    checkpoint(rec, at, charge.id, "block_end");
    if (!silent) emit(d, "charge.succeeded", { id: charge.id, type: "charge" }, { flow: rec.id });
  }

  function advanceFlow(d: Dataset, rec: FlowRec, to: bigint, silent = false) {
    let moved = false;
    while (rec.status === "active" && to >= rec.blockStart + rec.blockNs) {
      const end = rec.blockStart + rec.blockNs;
      captureBlock(d, rec, end, silent);
      if (rec.status === "active") {
        if (rec.mode === "reserve") authorizeBlock(d, rec, end);
        else rec.blockStart = end;
      }
      moved = true;
    }
    if (moved && !silent) pushSync(d, rec);
  }

  function pauseAt(d: Dataset, rec: FlowRec, at: bigint, reason: Flow["paused_reason"]) {
    const open = rec.segments.find((s) => s.through === null);
    if (open) open.through = at;
    rec.segments.push({
      id: mkId("seg"),
      from: at,
      through: null,
      state: "paused",
      reason,
      num: rec.num,
      den: rec.den,
      rate: { ...rec.rate },
    });
    rec.status = "paused";
    rec.paused_reason = reason;
    void d;
  }

  function tick() {
    const t = now();
    for (const d of [datasets.test, datasets.live])
      for (const rec of d.flows) advanceFlow(d, rec, t);
  }

  // ── views ──────────────────────────────────────────────────────────────────

  function flowView(d: Dataset, rec: FlowRec): Flow {
    const t = now();
    const total = accrued(rec, t);
    const cur = rec.rate.currency;
    const charged = d.charges
      .filter((c) => c.flow === rec.id && c.status === "succeeded" && c.kind !== "authorize")
      .reduce((s, c) => s + BigInt(c.amount.minor), 0n);
    const lastCharge = d.charges.find(
      (c) => c.flow === rec.id && c.status === "succeeded" && c.kind !== "authorize",
    );
    const blockMinor = (rec.num * rec.blockNs) / (rec.den * NANO);
    return {
      id: rec.id,
      object: "flow",
      created: nsToInstant(rec.created),
      livemode: d.livemode,
      metadata: rec.metadata,
      payer: rec.payer,
      payee: rec.payee,
      pipe: rec.pipe,
      status: rec.status,
      paused_reason: rec.paused_reason,
      rate: { ...rec.rate, rate_exact: { num: rec.num.toString(), den: rec.den.toString() } },
      rate_exact: { num: rec.num.toString(), den: rec.den.toString() },
      time_source: { kind: "clock" },
      starts_at: nsToInstant(rec.created),
      ends_at: null,
      cap: null,
      accrued: { amount: minorToDecimal(total / NANO, cur), currency: cur, as_of: nsToInstant(t) },
      charged: {
        amount: minorToDecimal(charged, cur),
        currency: cur,
        through: lastCharge ? lastCharge.block.through : null,
      },
      next_charge:
        rec.status === "active"
          ? {
              at: nsToInstant(rec.blockStart + rec.blockNs),
              amount: money(blockMinor, cur),
              kind: rec.mode === "reserve" ? "capture" : "charge",
              reservation: rec.reservation,
            }
          : null,
      fees: feesOf(rec),
      funding: {
        mode: rec.mode,
        rail: "fake",
        cadence: rec.mode === "reserve" ? "PT1H" : "P1D",
      },
      opened_at: nsToInstant(rec.created),
      sync: syncOf(rec, t),
      reference: rec.reference,
      closed_at: rec.closedAt === null ? null : nsToInstant(rec.closedAt),
    };
  }

  function startOfDayNs(t: bigint): bigint {
    const d = new Date(Number(t / 1_000_000n));
    d.setHours(0, 0, 0, 0);
    return msToNs(d.getTime());
  }
  function startOfWeekNs(t: bigint): bigint {
    const d = new Date(Number(t / 1_000_000n));
    d.setHours(0, 0, 0, 0);
    d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
    return msToNs(d.getTime());
  }

  function payerView(d: Dataset, p: Payer): Payer {
    const t = now();
    const mine = d.charges.filter(
      (c) => c.payer === p.id && c.status === "succeeded" && c.kind !== "authorize",
    );
    const since = (from: bigint) =>
      mine
        .filter((c) => instantNs(c.created) >= from)
        .reduce((s, c) => s + BigInt(c.amount.minor), 0n);
    const next = d.flows
      .filter((f) => f.payer === p.id && f.status === "active")
      .map((f) => {
        const n = flowView(d, f).next_charge;
        return n ? { ...n, flow: f.id } : null;
      })
      .filter((n) => n !== null)
      .sort((a, b) => (a.at < b.at ? -1 : 1))[0];
    return {
      ...p,
      payment_methods: p.payment_methods.filter((m) => m.status === "active"),
      charges: {
        next: next ?? null,
        today: money(since(startOfDayNs(t))),
        this_week: money(since(startOfWeekNs(t))),
      },
    };
  }

  function balanceOf(d: Dataset, payee: Payee): PayeeBalance {
    const t = now();
    const flows = d.flows.filter((f) => f.payee === payee.id);
    const earned = flows.reduce((s, f) => s + accrued(f, t) / NANO, 0n);
    // `earned` is the sum of each flow's floor, which never exceeds the exact total.
    const charged = d.charges
      .filter((c) => c.payee === payee.id && c.status === "succeeded" && c.kind !== "authorize")
      .reduce((s, c) => s + BigInt(c.amount.minor), 0n);
    const fees = d.charges
      .filter((c) => c.payee === payee.id && c.status === "succeeded" && c.kind !== "authorize")
      .reduce((s, c) => s + BigInt(c.application_fee.minor) + BigInt(c.rail_cost?.minor ?? 0), 0n);
    const active = flows.filter((f) => f.status === "active");
    const rateMinorPerHour = active.reduce((s, f) => s + (f.num * 3600n) / f.den, 0n);
    const connected = payee.connect.status === "connected";
    return {
      object: "payee_balance",
      earned: money(earned),
      charged: money(charged),
      provider_balance: connected
        ? {
            available: money(((charged - fees) * 6n) / 10n),
            pending: money(charged - fees - ((charged - fees) * 6n) / 10n),
            as_of: nsToInstant(t - 4n * MIN),
          }
        : null,
      earning_rate: active.length
        ? { amount: minorToDecimal(rateMinorPerHour, "USD"), currency: "USD", per: "hour" }
        : null,
      live: flows.filter((f) => f.status !== "closed").map((f) => syncOf(f, t)),
    };
  }

  // ── routing ────────────────────────────────────────────────────────────────

  function find<T extends { id: string }>(items: T[], id: string, what: string): T {
    const item = items.find((i) => i.id === id);
    if (!item)
      throw new MockProblem(404, "resource_missing", `No such ${what}: ${id}`, { param: "id" });
    return item;
  }

  function page<T>(items: T[], query: URLSearchParams): List<T> {
    const limit = Math.min(Math.max(Number(query.get("limit") ?? 25) || 25, 1), 100);
    const start = Number((query.get("cursor") ?? "cur_0").replace("cur_", "")) || 0;
    const data = items.slice(start, start + limit);
    const more = start + limit < items.length;
    return {
      object: "list",
      data,
      has_more: more,
      next_cursor: more ? `cur_${start + limit}` : null,
    };
  }

  function requireSession() {
    if (!signedIn && !portalParty) {
      throw new MockProblem(401, "unauthenticated", "Sign in to continue.");
    }
  }

  function requireTest() {
    if (mode !== "test") {
      throw new MockProblem(400, "test_mode_only", "This works in test mode only. Switch to test.");
    }
  }

  function withSession<T>(fn: () => T): T {
    requireSession();
    return fn();
  }

  function withTest<T>(fn: () => T): T {
    requireTest();
    return fn();
  }

  function ticked<T>(fn: () => T): T {
    tick();
    return fn();
  }

  function notesFor(pipe: Pick<Pipe, keyof Pipe>): ComplianceNote[] {
    const chosen: [string, string][] = [
      ["funding_shape", pipe.funding_shape],
      ["holding_level", pipe.holding_level],
      ["payout_control", pipe.payout_control],
      ["rail_cost_payer", pipe.rail_cost_payer],
      ["fx_point", pipe.fx_point],
      ["release_policy", pipe.release_policy],
      ...pipe.funding_modes.map((m): [string, string] => ["funding_modes", m]),
    ];
    return chosen.flatMap(([setting, value]) =>
      MOCK_PIPE_NOTES.filter((n) => n.setting === setting && n.value === value),
    );
  }

  function finishPipe(pipe: Pipe) {
    pipe.compliance_notes = notesFor(pipe);
    pipe.flags_required = [...new Set(pipe.compliance_notes.flatMap((n) => n.flags_required))];
    pipe.usable = pipe.flags_required.every((f) => FLAGS[f]);
  }

  function partyKeys(rec: FlowRec) {
    return [`flow:${rec.id}`, `payee:${rec.payee}`, `payer:${rec.payer}`, "account"];
  }

  function eventMatches(d: Dataset, event: Event, topics: string[]): boolean {
    if (topics.includes("account")) return true;
    const id = event.related_object?.id ?? "";
    const flowId = typeof event.data.flow === "string" ? event.data.flow : id;
    const rec = d.flows.find((f) => f.id === flowId);
    const charge = d.charges.find((c) => c.id === id);
    const keys = new Set<string>([`${event.related_object?.type ?? ""}:${id}`]);
    if (rec) for (const k of partyKeys(rec)) keys.add(k);
    if (charge) {
      keys.add(`flow:${charge.flow}`);
      keys.add(`payee:${charge.payee}`);
      keys.add(`payer:${charge.payer}`);
    }
    return topics.some((t) => keys.has(t));
  }

  function live(url: URL, init: RequestInit | undefined): Response {
    requireSession();
    const topics = (url.searchParams.get("topics") ?? "account").split(",").filter(Boolean);
    const lastId = Number(new Headers(init?.headers).get("last-event-id") ?? "0") || 0;
    const encoder = new TextEncoder();
    const d = ds();
    const flowsFor = () =>
      d.flows.filter((f) => f.status !== "closed" && partyKeys(f).some((k) => topics.includes(k)));
    let cleanup = () => {};
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        let closed = false;
        const write = (text: string) => {
          if (!closed) controller.enqueue(encoder.encode(text));
        };
        const send = (event: string, data: unknown, id: number) =>
          write(`event: ${event}\nid: ${id}\ndata: ${JSON.stringify(data)}\n\n`);
        write("retry: 3000\n\n");
        write(`event: ready\ndata: ${JSON.stringify({ topics })}\n\n`);
        for (const { seq, message } of eventLog) {
          if (seq <= lastId || message.kind !== "event") continue;
          if (eventMatches(d, message.event, topics)) send("event", message.event, seq);
        }
        for (const rec of flowsFor()) send("sync", syncOf(rec, now()), eventSeq);
        const listener: Listener = (message) => {
          if (message.kind === "sync") {
            if (partyKeys(message.flow).some((k) => topics.includes(k))) {
              send("sync", syncOf(message.flow, now()), eventSeq);
            }
          } else if (eventMatches(d, message.event, topics)) {
            send("event", message.event, eventSeq);
          }
        };
        listeners.add(listener);
        // A sync at most once a minute otherwise (doc 04 §9), and a comment to keep proxies open.
        const minute = setInterval(() => {
          tick();
          for (const rec of flowsFor()) send("sync", syncOf(rec, now()), eventSeq);
        }, 60_000);
        const ping = setInterval(() => write(": ping\n\n"), 15_000);
        cleanup = () => {
          if (closed) return;
          closed = true;
          listeners.delete(listener);
          clearInterval(minute);
          clearInterval(ping);
          try {
            controller.close();
          } catch {
            // already closed
          }
        };
        init?.signal?.addEventListener("abort", () => cleanup());
      },
      cancel() {
        cleanup();
      },
    });
    return new Response(stream, {
      status: 200,
      headers: { "content-type": "text/event-stream", "cache-control": "no-cache" },
    });
  }

  type Ctx = {
    params: string[];
    query: URLSearchParams;
    body: Record<string, unknown>;
    url: URL;
  };
  type Route = [string, RegExp, (ctx: Ctx) => unknown];

  const flowById = (id: string) => find(ds().flows, id, "flow");

  const routes: Route[] = [
    // auth
    [
      "GET",
      /^\/auth\/me$/,
      () => {
        requireSession();
        const d = ds();
        return {
          account: {
            id: d.account.id,
            name: d.account.name,
            livemode: d.livemode,
            twin: mode === "test" ? datasets.live.account.id : datasets.test.account.id,
          },
          user: signedIn ? { email: "dev@northwind.example", name: "Dev Northwind" } : null,
          party: portalParty,
        };
      },
    ],
    [
      "POST",
      /^\/auth\/dev-login$/,
      ({ body }) => {
        if (typeof body.email !== "string" || !body.email.includes("@")) {
          throw new MockProblem(400, "parameter_invalid", "Enter an email.", { param: "email" });
        }
        signedIn = true;
        portalParty = null;
        remember();
        return routeCall("GET", "/auth/me");
      },
    ],
    [
      "POST",
      /^\/auth\/logout$/,
      () => {
        signedIn = false;
        portalParty = null;
        remember();
        return undefined;
      },
    ],
    [
      "POST",
      /^\/auth\/switch$/,
      ({ body }) => {
        requireSession();
        mode = body.mode === "live" ? "live" : "test";
        return routeCall("GET", "/auth/me");
      },
    ],
    [
      "GET",
      /^\/p\/portal$/,
      ({ query }) => {
        const credential = query.get("token") ?? ""; // vocab-ok: the API's query parameter name
        const m = /^pt_(pye|pyr)_(.+)$/.exec(credential);
        if (!m) throw new MockProblem(401, "portal_link_invalid", "This link has expired.");
        portalParty = { kind: m[1] === "pye" ? "payee" : "payer", id: `${m[1]}_${m[2]}` };
        signedIn = false;
        return { ok: true };
      },
    ],
    [
      "GET",
      /^\/v1\/portal\/state$/,
      () => {
        if (!portalParty) throw new MockProblem(401, "unauthenticated", "Open your link again.");
        const d = ds();
        tick();
        // The server answers the party's own state document (payee_state or payer_state).
        if (portalParty.kind === "payee") {
          const payee = find(d.payees, portalParty.id, "payee");
          return {
            object: "payee_state",
            payee,
            standing: payee.standing,
            balance: balanceOf(d, payee),
            flows: d.flows.filter((f) => f.payee === payee.id).map((f) => flowView(d, f)),
            charges: d.charges.filter((c) => c.payee === payee.id),
          };
        }
        const payer = payerView(d, find(d.payers, portalParty.id, "payer"));
        return {
          object: "payer_state",
          payer,
          standing: payer.payment_methods.length ? "ok" : "needs_payment_method",
          next_charge: payer.charges.next,
          flows: d.flows.filter((f) => f.payer === payer.id).map((f) => flowView(d, f)),
          charges: d.charges.filter((c) => c.payer === payer.id),
          mandates: [],
        };
      },
    ],
    // meta
    [
      "GET",
      /^\/v1\/meta$/,
      (): Meta => ({
        version: "0.1.0-mock",
        api_version: "2026-11-06",
        plugins: [
          { id: "rail-fake", version: "0.1.0", enabled: true },
          { id: "rail-stripe", version: "0.1.0", enabled: true },
          { id: "funding-reserve", version: "0.1.0", enabled: true },
          { id: "funding-charge", version: "0.1.0", enabled: true },
          { id: "webhooks", version: "0.1.0", enabled: true },
        ],
        rails: [
          {
            id: "fake",
            methods: [
              {
                method: "card",
                economics: { note: "Scripted outcomes for tests; moves no money." },
              },
              { method: "us_bank_account", economics: { note: "Scripted outcomes for tests." } },
            ],
          },
        ],
        shapes: SHAPES,
        test_rail: "fake",
        live_rail: "stripe",
        holding_level: "party",
        flags: { ...FLAGS },
        pipes: ds().pipes,
        dev_login: true,
        sign_in: options.signInProviders?.[0]?.id ?? "dev",
        sign_in_providers: options.signInProviders ?? [],
        terms_url: options.termsUrl ?? null,
        privacy_url: options.privacyUrl ?? null,
        pipe_notes: MOCK_PIPE_NOTES,
      }),
    ],
    // pipes
    ["GET", /^\/v1\/pipes$/, ({ query }) => withSession(() => page(ds().pipes, query))],
    [
      "POST",
      /^\/v1\/pipes$/,
      ({ body }) => {
        requireSession();
        const d = ds();
        const base = d.pipes[0];
        if (!base) throw new MockProblem(500, "mock_broken", "No base pipe.");
        const pipe: Pipe = {
          ...base,
          ...(body as Partial<Pipe>),
          id: mkId("pipe"),
          created: nsToInstant(now()),
          default: false,
          metadata: {},
        };
        finishPipe(pipe);
        d.pipes.push(pipe);
        emit(d, "pipe.created", { id: pipe.id, type: "pipe" }, {});
        return pipe;
      },
    ],
    ["GET", /^\/v1\/pipes\/([^/]+)$/, ({ params }) => find(ds().pipes, params[0] ?? "", "pipe")],
    [
      "PATCH",
      /^\/v1\/pipes\/([^/]+)$/,
      ({ params, body }) => {
        const d = ds();
        const pipe = find(d.pipes, params[0] ?? "", "pipe");
        Object.assign(pipe, body);
        finishPipe(pipe);
        emit(d, "pipe.updated", { id: pipe.id, type: "pipe" }, {});
        return pipe;
      },
    ],
    [
      "POST",
      /^\/v1\/pipes\/preview$/,
      ({ body }) => {
        const base = ds().pipes[0];
        if (!base) throw new MockProblem(500, "mock_broken", "No base pipe.");
        const draft = { ...base, ...(body as Partial<Pipe>) };
        finishPipe(draft);
        const off = draft.flags_required.filter((f) => !FLAGS[f]);
        return {
          object: "pipe_preview",
          compliance_notes: draft.compliance_notes,
          flags_required: draft.flags_required,
          refusal: off.length
            ? {
                slug: "pipe_requires_flag",
                detail: `This pipe needs ${off.join(", ")}, which this deployment has off.`,
              }
            : null,
        };
      },
    ],
    [
      "GET",
      /^\/v1\/pipes\/([^/]+)\/compliance_notes$/,
      ({ params, query }) =>
        page(find(ds().pipes, params[0] ?? "", "pipe").compliance_notes, query),
    ],
    // payees
    ["GET", /^\/v1\/payees$/, ({ query }) => withSession(() => page(ds().payees, query))],
    [
      "POST",
      /^\/v1\/payees$/,
      ({ body }) => {
        requireSession();
        if (typeof body.name !== "string" || !body.name.trim()) {
          throw new MockProblem(400, "parameter_missing", "A payee needs a name.", {
            param: "name",
          });
        }
        const d = ds();
        const payee: Payee = {
          id: mkId("pye"),
          object: "payee",
          created: nsToInstant(now()),
          livemode: d.livemode,
          metadata: {},
          name: body.name,
          email: typeof body.email === "string" ? body.email : null,
          external_id: typeof body.external_id === "string" ? body.external_id : null,
          country: typeof body.country === "string" ? body.country : "US",
          connect: {
            provider: "stripe",
            account_id: null,
            status: "needs_connect",
            dashboard_url: null,
          },
          standing: "needs_connect",
        };
        d.payees.unshift(payee);
        emit(d, "payee.created", { id: payee.id, type: "payee" }, {});
        return payee;
      },
    ],
    ["GET", /^\/v1\/payees\/([^/]+)$/, ({ params }) => find(ds().payees, params[0] ?? "", "payee")],
    [
      "PATCH",
      /^\/v1\/payees\/([^/]+)$/,
      ({ params, body }) => Object.assign(find(ds().payees, params[0] ?? "", "payee"), body),
    ],
    [
      "GET",
      /^\/v1\/payees\/([^/]+)\/standing$/,
      ({ params }) => {
        const p = find(ds().payees, params[0] ?? "", "payee");
        return { object: "payee_standing", payee: p.id, standing: p.standing, reasons: [] };
      },
    ],
    [
      "GET",
      /^\/v1\/payees\/([^/]+)\/balance$/,
      ({ params }) => ticked(() => balanceOf(ds(), find(ds().payees, params[0] ?? "", "payee"))),
    ],
    [
      "GET",
      /^\/v1\/payees\/([^/]+)\/charges$/,
      ({ params, query }) =>
        page(
          ds().charges.filter((c) => c.payee === params[0]),
          query,
        ),
    ],
    ["GET", /^\/v1\/payees\/([^/]+)\/payouts$/, ({ query }) => page([], query)],
    [
      "GET",
      /^\/v1\/payees\/([^/]+)\/state$/,
      ({ params }) => {
        const d = ds();
        const payee = find(d.payees, params[0] ?? "", "payee");
        return {
          object: "payee_state",
          payee,
          standing: payee.standing,
          balance: balanceOf(d, payee),
          flows: d.flows.filter((f) => f.payee === payee.id).map((f) => flowView(d, f)),
        };
      },
    ],
    [
      "POST",
      /^\/v1\/payees\/([^/]+)\/connect\/sessions$/,
      ({ params, body }) => {
        const d = ds();
        const payee = find(d.payees, params[0] ?? "", "payee");
        const id = mkId("cs");
        const expires = nsToInstant(now() + 30n * MIN);
        d.sessions.set(id, {
          id,
          kind: "connect",
          rail: "fake",
          status: "open",
          party: { name: payee.name },
          return_url: typeof body.return_url === "string" ? body.return_url : `/payees/${payee.id}`,
          stripe: null,
          mandate_text: null,
          target: payee.id,
        });
        return {
          object: "connect_session",
          id,
          url: `/p/connect/${id}`,
          rail: "fake",
          expires_at: expires,
        };
      },
    ],
    [
      "POST",
      /^\/v1\/payees\/([^/]+)\/connect\/disconnect$/,
      ({ params }) => {
        const d = ds();
        const payee = find(d.payees, params[0] ?? "", "payee");
        payee.connect = { ...payee.connect, status: "disconnected", dashboard_url: null };
        payee.standing = "needs_connect";
        emit(d, "payee.disconnected", { id: payee.id, type: "payee" }, {});
        return payee;
      },
    ],
    [
      "POST",
      /^\/v1\/(payees|payers)\/([^/]+)\/portal_sessions$/,
      ({ params }) => {
        const id = params[1] ?? "";
        find<{ id: string }>(params[0] === "payees" ? ds().payees : ds().payers, id, "party");
        return { url: `/p/portal?token=pt_${id}`, expires_at: nsToInstant(now() + HOUR) }; // vocab-ok: the API's query parameter name
      },
    ],
    [
      "POST",
      /^\/v1\/payees\/([^/]+)\/offboard$/,
      ({ params }) => {
        const payee = find(ds().payees, params[0] ?? "", "payee");
        payee.standing = "restricted";
        return payee;
      },
    ],
    [
      "POST",
      /^\/v1\/payers\/([^/]+)\/offboard$/,
      ({ params }) => {
        const d = ds();
        const payer = find(d.payers, params[0] ?? "", "payer");
        let closed = 0;
        for (const rec of d.flows) {
          if (rec.payer !== payer.id || rec.status === "closed") continue;
          const t = now();
          if (rec.status === "active") captureBlock(d, rec, t, false);
          const open = rec.segments.find((x) => x.through === null);
          if (open) open.through = t;
          rec.status = "closed";
          rec.closedAt = t;
          closed += 1;
          emit(d, "flow.closed", { id: rec.id, type: "flow" }, {});
        }
        return { object: "offboarding", party: payer.id, flows_closed: closed };
      },
    ],
    // payers
    [
      "GET",
      /^\/v1\/payers$/,
      ({ query }) =>
        withSession(() =>
          page(
            ds().payers.map((p) => payerView(ds(), p)),
            query,
          ),
        ),
    ],
    [
      "POST",
      /^\/v1\/payers$/,
      ({ body }) => {
        requireSession();
        if (typeof body.name !== "string" || !body.name.trim()) {
          throw new MockProblem(400, "parameter_missing", "A payer needs a name.", {
            param: "name",
          });
        }
        const d = ds();
        const payer: Payer = {
          id: mkId("pyr"),
          object: "payer",
          created: nsToInstant(now()),
          livemode: d.livemode,
          metadata: {},
          name: body.name,
          email: typeof body.email === "string" ? body.email : null,
          external_id: typeof body.external_id === "string" ? body.external_id : null,
          default_pipe: d.pipes[0]?.id ?? null,
          payment_methods: [],
          charges: { next: null, today: money(0n), this_week: money(0n) },
        };
        d.payers.unshift(payer);
        emit(d, "payer.created", { id: payer.id, type: "payer" }, {});
        return payerView(d, payer);
      },
    ],
    [
      "GET",
      /^\/v1\/payers\/([^/]+)$/,
      ({ params }) => ticked(() => payerView(ds(), find(ds().payers, params[0] ?? "", "payer"))),
    ],
    [
      "PATCH",
      /^\/v1\/payers\/([^/]+)$/,
      ({ params, body }) =>
        payerView(ds(), Object.assign(find(ds().payers, params[0] ?? "", "payer"), body)),
    ],
    [
      "POST",
      /^\/v1\/payers\/([^/]+)\/payment_methods\/setup_session$/,
      ({ params, body }) => {
        const d = ds();
        const payer = find(d.payers, params[0] ?? "", "payer");
        const id = mkId("cs");
        const bankKind = body.kind === "us_bank_account";
        d.sessions.set(id, {
          id,
          kind: "save_method",
          rail: "fake",
          status: "open",
          party: { name: payer.name },
          return_url: typeof body.return_url === "string" ? body.return_url : `/payers/${payer.id}`,
          stripe: null,
          mandate_text: bankKind ? ACH_MANDATE : CARD_TERMS,
          method_kind: bankKind ? "us_bank_account" : "card",
          target: payer.id,
        });
        return {
          object: "setup_session",
          id,
          url: `/p/save-method/${id}`,
          rail: "fake",
          expires_at: nsToInstant(now() + 30n * MIN),
        };
      },
    ],
    [
      "GET",
      /^\/v1\/payers\/([^/]+)\/payment_methods$/,
      ({ params, query }) =>
        page(
          find(ds().payers, params[0] ?? "", "payer").payment_methods.filter(
            (m) => m.status === "active",
          ),
          query,
        ),
    ],
    [
      "DELETE",
      /^\/v1\/payers\/([^/]+)\/payment_methods\/([^/]+)$/,
      ({ params }) => {
        const d = ds();
        const payer = find(d.payers, params[0] ?? "", "payer");
        const pm = find(payer.payment_methods, params[1] ?? "", "payment method");
        pm.status = "removed";
        emit(
          d,
          "payer.payment_method_removed",
          { id: payer.id, type: "payer" },
          { payment_method: pm.id },
        );
        return pm;
      },
    ],
    [
      "GET",
      /^\/v1\/payers\/([^/]+)\/charges$/,
      ({ params, query }) =>
        page(
          ds().charges.filter((c) => c.payer === params[0]),
          query,
        ),
    ],
    [
      "GET",
      /^\/v1\/payers\/([^/]+)\/state$/,
      ({ params }) => {
        const d = ds();
        const payer = find(d.payers, params[0] ?? "", "payer");
        return {
          object: "payer_state",
          payer: payerView(d, payer),
          flows: d.flows.filter((f) => f.payer === payer.id).map((f) => flowView(d, f)),
          mandates: [],
        };
      },
    ],
    [
      "GET",
      /^\/v1\/payers\/([^/]+)\/reservations$/,
      ({ params, query }) =>
        page(
          ds().reservations.filter((r) => r.payer === params[0]),
          query,
        ),
    ],
    [
      "POST",
      /^\/v1\/payers\/([^/]+)\/reservations\/adopt$/,
      () => {
        throw new MockProblem(
          409,
          "reservation_not_found",
          "No reservation with that reference on this payee account.",
        );
      },
    ],
    // flows
    [
      "POST",
      /^\/v1\/flows\/quote$/,
      ({ body }) => {
        const rate = body.rate as RateParams | undefined;
        if (!rate)
          throw new MockProblem(400, "parameter_missing", "A quote needs a rate.", {
            param: "rate",
          });
        const e = rateExactOf(rate);
        const fake = { ...e, rate, blockNs: HOUR, mode: "reserve" } as FlowRec;
        return {
          object: "flow_quote",
          rate: { ...rate, rate_exact: { num: e.num.toString(), den: e.den.toString() } },
          fees: feesOf(fake),
          next_charge: null,
          pipe: ds().pipes[0]?.id ?? "",
          compliance_notes: ds().pipes[0]?.compliance_notes ?? [],
        };
      },
    ],
    [
      "GET",
      /^\/v1\/flows$/,
      ({ query }) => {
        requireSession();
        tick();
        const d = ds();
        let flows = d.flows;
        const payer = query.get("payer");
        const payee = query.get("payee");
        const status = query.get("status");
        if (payer) flows = flows.filter((f) => f.payer === payer);
        if (payee) flows = flows.filter((f) => f.payee === payee);
        if (status) flows = flows.filter((f) => f.status === status);
        return page(
          flows.map((f) => flowView(d, f)),
          query,
        );
      },
    ],
    [
      "POST",
      /^\/v1\/flows$/,
      ({ body }) => {
        requireSession();
        const d = ds();
        const payer = find(d.payers, String(body.payer ?? ""), "payer");
        const payee = find(d.payees, String(body.payee ?? ""), "payee");
        if (payee.connect.status !== "connected") {
          throw new MockProblem(
            409,
            "payee_not_connected",
            `${payee.name} has not connected a Stripe account yet.`,
            {
              connect_url: `/payees/${payee.id}`,
            },
          );
        }
        const pm = payer.payment_methods.find((m) => m.status === "active");
        if (!pm) {
          throw new MockProblem(
            409,
            "payer_has_no_payment_method",
            `${payer.name} has no saved payment method.`,
            {
              setup_url: `/payers/${payer.id}`,
            },
          );
        }
        const rate = body.rate as RateParams | undefined;
        if (!rate?.amount)
          throw new MockProblem(400, "parameter_missing", "A flow needs a rate.", {
            param: "rate",
          });
        const e = rateExactOf(rate);
        const t = now();
        const rec: FlowRec = {
          id: mkId("flow"),
          created: t,
          payer: payer.id,
          payee: payee.id,
          pipe: String(body.pipe ?? payer.default_pipe ?? d.pipes[0]?.id ?? ""),
          status: "active",
          paused_reason: null,
          rate: { ...rate },
          ...e,
          mode: pm.kind === "card" ? "reserve" : "charge",
          blockNs: pm.kind === "card" ? HOUR : 24n * HOUR,
          blockStart: t,
          reservation: null,
          declineNext: false,
          segments: [
            {
              id: mkId("seg"),
              from: t,
              through: null,
              state: "accruing",
              reason: null,
              ...e,
              rate: { ...rate },
            },
          ],
          closedAt: null,
          reference: typeof body.reference === "string" ? body.reference : null,
          metadata: (body.metadata as Record<string, string>) ?? {},
          checkpoints: [],
          settledMinor: 0n,
        };
        if (rec.mode === "reserve") authorizeBlock(d, rec, t);
        d.flows.unshift(rec);
        emit(d, "flow.opened", { id: rec.id, type: "flow" }, {});
        pushSync(d, rec);
        return flowView(d, rec);
      },
    ],
    [
      "GET",
      /^\/v1\/flows\/([^/]+)$/,
      ({ params }) => ticked(() => flowView(ds(), flowById(params[0] ?? ""))),
    ],
    [
      "POST",
      /^\/v1\/flows\/([^/]+)\/pause$/,
      ({ params, body }) => {
        const d = ds();
        const rec = flowById(params[0] ?? "");
        if (rec.status === "active") {
          const t = now();
          captureBlock(d, rec, t, false);
          if (rec.status === "active") pauseAt(d, rec, t, "requested");
          const seg = rec.segments.at(-1);
          if (seg && typeof body.reason === "string") seg.reason = body.reason;
          emit(
            d,
            "flow.paused",
            { id: rec.id, type: "flow" },
            { reason: body.reason ?? "requested" },
          );
          pushSync(d, rec);
        } else if (rec.status === "closed") {
          throw new MockProblem(409, "flow_closed", "This flow is closed.");
        }
        return flowView(d, rec);
      },
    ],
    [
      "POST",
      /^\/v1\/flows\/([^/]+)\/resume$/,
      ({ params }) => {
        const d = ds();
        const rec = flowById(params[0] ?? "");
        if (rec.status === "closed")
          throw new MockProblem(409, "flow_closed", "This flow is closed.");
        if (rec.status === "paused") {
          const t = now();
          const open = rec.segments.find((s) => s.through === null);
          if (open) open.through = t;
          rec.segments.push({
            id: mkId("seg"),
            from: t,
            through: null,
            state: "accruing",
            reason: null,
            num: rec.num,
            den: rec.den,
            rate: { ...rec.rate },
          });
          rec.status = "active";
          rec.paused_reason = null;
          if (rec.mode === "reserve") authorizeBlock(d, rec, t);
          else rec.blockStart = t;
          emit(d, "flow.resumed", { id: rec.id, type: "flow" }, {});
          pushSync(d, rec);
        }
        return flowView(d, rec);
      },
    ],
    [
      "POST",
      /^\/v1\/flows\/([^/]+)\/rate$/,
      ({ params, body }) => {
        const d = ds();
        const rec = flowById(params[0] ?? "");
        const rate = body.rate as RateParams | undefined;
        if (!rate?.amount)
          throw new MockProblem(400, "parameter_missing", "Give the new rate.", { param: "rate" });
        if (rec.status === "closed")
          throw new MockProblem(409, "flow_closed", "This flow is closed.");
        const t = now();
        const e = rateExactOf(rate);
        if (rec.status === "active") {
          captureBlock(d, rec, t, false);
          const open = rec.segments.find((s) => s.through === null);
          if (open) open.through = t;
          rec.segments.push({
            id: mkId("seg"),
            from: t,
            through: null,
            state: "accruing",
            reason: typeof body.reason === "string" ? body.reason : "rate_changed",
            ...e,
            rate: { ...rate },
          });
        }
        rec.rate = { ...rate };
        rec.num = e.num;
        rec.den = e.den;
        if (rec.status === "active") {
          if (rec.mode === "reserve") authorizeBlock(d, rec, t);
          else rec.blockStart = t;
        }
        emit(d, "flow.rate_changed", { id: rec.id, type: "flow" }, { reason: body.reason ?? null });
        pushSync(d, rec);
        return flowView(d, rec);
      },
    ],
    [
      "POST",
      /^\/v1\/flows\/([^/]+)\/close$/,
      ({ params }) => {
        const d = ds();
        const rec = flowById(params[0] ?? "");
        if (rec.status !== "closed") {
          const t = now();
          if (rec.status === "active") captureBlock(d, rec, t, false);
          const open = rec.segments.find((s) => s.through === null);
          if (open) open.through = t;
          rec.status = "closed";
          rec.paused_reason = null;
          rec.closedAt = t;
          const rsv = d.reservations.find((r) => r.id === rec.reservation);
          if (rsv && rsv.status === "active") rsv.status = "released";
          rec.reservation = null;
          emit(d, "flow.closed", { id: rec.id, type: "flow" }, {});
          pushSync(d, rec);
        }
        return flowView(d, rec);
      },
    ],
    [
      "POST",
      /^\/v1\/flows\/([^/]+)\/heartbeat$/,
      ({ params }) => flowView(ds(), flowById(params[0] ?? "")),
    ],
    [
      "GET",
      /^\/v1\/flows\/([^/]+)\/segments$/,
      ({ params, query }) => {
        const rec = flowById(params[0] ?? "");
        const segs: Segment[] = rec.segments.map((s) => ({
          id: s.id,
          object: "segment",
          flow: rec.id,
          from: nsToInstant(s.from),
          through: s.through === null ? null : nsToInstant(s.through),
          rate: { ...s.rate, rate_exact: { num: s.num.toString(), den: s.den.toString() } },
          state: s.state,
          reason: s.reason,
        }));
        return page(segs.reverse(), query);
      },
    ],
    [
      "GET",
      /^\/v1\/flows\/([^/]+)\/checkpoints$/,
      ({ params, query }) => page(flowById(params[0] ?? "").checkpoints, query),
    ],
    [
      "GET",
      /^\/v1\/flows\/([^/]+)\/charges$/,
      ({ params, query }) =>
        page(
          ds().charges.filter((c) => c.flow === params[0]),
          query,
        ),
    ],
    // charges
    [
      "GET",
      /^\/v1\/charges$/,
      ({ query }) => {
        requireSession();
        let items = ds().charges;
        for (const key of ["flow", "payer", "payee", "status"] as const) {
          const v = query.get(key);
          if (v) items = items.filter((c) => c[key] === v);
        }
        return page(items, query);
      },
    ],
    [
      "GET",
      /^\/v1\/charges\/([^/]+)$/,
      ({ params }) => find(ds().charges, params[0] ?? "", "charge"),
    ],
    [
      "POST",
      /^\/v1\/charges\/([^/]+)\/refund$/,
      ({ params }) => {
        const d = ds();
        const c = find(d.charges, params[0] ?? "", "charge");
        if (c.status !== "succeeded" || c.kind === "authorize") {
          throw new MockProblem(
            409,
            "charge_not_refundable",
            "Only a succeeded capture or charge can be refunded.",
          );
        }
        const rec = d.flows.find((f) => f.id === c.flow);
        const refund = rec
          ? makeCharge(
              d,
              rec,
              "refund",
              BigInt(c.amount.minor),
              instantNs(c.block.from),
              instantNs(c.block.through),
            )
          : c;
        refund.created = nsToInstant(now());
        emit(d, "charge.refunded", { id: c.id, type: "charge" }, {});
        return refund;
      },
    ],
    // disputes, reservations
    ["GET", /^\/v1\/disputes$/, ({ query }) => page(ds().disputes, query)],
    [
      "GET",
      /^\/v1\/disputes\/([^/]+)$/,
      ({ params }) => find(ds().disputes, params[0] ?? "", "dispute"),
    ],
    [
      "GET",
      /^\/v1\/disputes\/([^/]+)\/evidence$/,
      ({ params }) => ({ object: "evidence_pack", dispute: params[0], segments: [], charges: [] }),
    ],
    [
      "GET",
      /^\/v1\/reservations\/([^/]+)$/,
      ({ params }) => find(ds().reservations, params[0] ?? "", "reservation"),
    ],
    [
      "POST",
      /^\/v1\/reservations\/([^/]+)\/release$/,
      ({ params }) => {
        const r = find(ds().reservations, params[0] ?? "", "reservation");
        if (r.status === "active") r.status = "released";
        return r;
      },
    ],
    // mandates and approvals (none seeded)
    ["GET", /^\/v1\/mandates$/, ({ query }) => page([], query)],
    // keys
    [
      "GET",
      /^\/v1\/api_keys$/,
      ({ query }) =>
        withSession(() =>
          page(
            ds().keys.filter((k) => k.status !== "revoked"),
            query,
          ),
        ),
    ],
    [
      "POST",
      /^\/v1\/api_keys$/,
      ({ body }) => {
        const d = ds();
        const kind = (body.kind as ApiKey["kind"]) ?? "restricted";
        const prefix = `${kind === "publishable" ? "pk" : kind === "restricted" ? "rk" : "sk"}_${d.livemode ? "live" : "test"}`;
        const secret = `${prefix}_${Array.from({ length: 32 }, () => ALPHABET[Math.floor(Math.random() * 32)]).join("")}`;
        const key: ApiKey = {
          id: mkId("key"),
          object: "api_key",
          created: nsToInstant(now()),
          livemode: d.livemode,
          metadata: {},
          name: typeof body.name === "string" ? body.name : null,
          kind,
          scopes: Array.isArray(body.scopes) ? (body.scopes as string[]) : [],
          prefix,
          last4: secret.slice(-4),
          last_used_at: null,
          status: "active",
        };
        d.keys.unshift(key);
        emit(d, "api_key.created", { id: key.id, type: "api_key" }, {});
        return { ...key, secret };
      },
    ],
    [
      "POST",
      /^\/v1\/api_keys\/([^/]+)\/roll$/,
      ({ params }) => {
        const d = ds();
        const key = find(d.keys, params[0] ?? "", "API key");
        const secret = `${key.prefix}_${Array.from({ length: 32 }, () => ALPHABET[Math.floor(Math.random() * 32)]).join("")}`;
        key.last4 = secret.slice(-4);
        emit(d, "api_key.rolled", { id: key.id, type: "api_key" }, {});
        return { ...key, secret };
      },
    ],
    [
      "DELETE",
      /^\/v1\/api_keys\/([^/]+)$/,
      ({ params }) => {
        const d = ds();
        const key = find(d.keys, params[0] ?? "", "API key");
        key.status = "revoked";
        emit(d, "api_key.revoked", { id: key.id, type: "api_key" }, {});
        return key;
      },
    ],
    // events and webhooks
    [
      "GET",
      /^\/v1\/events$/,
      ({ query }) => {
        requireSession();
        let items = ds().events;
        const type = query.get("type");
        const related = query.get("related_object");
        const clock = query.get("test_clock");
        if (type) items = items.filter((e) => e.type === type || e.type.startsWith(`${type}.`));
        if (related) items = items.filter((e) => e.related_object?.id === related);
        if (clock) items = items.filter((e) => e.data.test_clock === clock);
        return page(items, query);
      },
    ],
    ["GET", /^\/v1\/events\/([^/]+)$/, ({ params }) => find(ds().events, params[0] ?? "", "event")],
    [
      "POST",
      /^\/v1\/events\/([^/]+)\/redeliver$/,
      ({ params, body }) => {
        const d = ds();
        const event = find(d.events, params[0] ?? "", "event");
        const endpoint = typeof body.endpoint === "string" ? body.endpoint : d.endpoints[0]?.id;
        if (!endpoint)
          throw new MockProblem(409, "no_webhook_endpoint", "Add a webhook endpoint first.");
        const delivery: WebhookDelivery = {
          id: mkId("whd"),
          object: "webhook_delivery",
          endpoint,
          event: event.id,
          event_type: event.type,
          status: "succeeded",
          response_status: 200,
          attempts: 1,
          next_attempt_at: null,
          created: nsToInstant(now()),
        };
        d.deliveries.unshift(delivery);
        return delivery;
      },
    ],
    ["GET", /^\/v1\/webhook_endpoints$/, ({ query }) => page(ds().endpoints, query)],
    [
      "POST",
      /^\/v1\/webhook_endpoints$/,
      ({ body }) => {
        const d = ds();
        if (typeof body.url !== "string" || !/^https?:\/\//.test(body.url)) {
          throw new MockProblem(400, "parameter_invalid", "Enter a URL starting with https://.", {
            param: "url",
          });
        }
        const ep: WebhookEndpoint = {
          id: mkId("we"),
          object: "webhook_endpoint",
          created: nsToInstant(now()),
          livemode: d.livemode,
          metadata: {},
          url: body.url,
          description: typeof body.description === "string" ? body.description : null,
          enabled_events: Array.isArray(body.enabled_events)
            ? (body.enabled_events as string[])
            : ["*"],
          status: "enabled",
        };
        d.endpoints.unshift(ep);
        return {
          ...ep,
          secret: `whsec_${Math.random().toString(36).slice(2)}${Math.random().toString(36).slice(2)}`,
        };
      },
    ],
    [
      "GET",
      /^\/v1\/webhook_endpoints\/([^/]+)$/,
      ({ params }) => find(ds().endpoints, params[0] ?? "", "webhook endpoint"),
    ],
    [
      "PATCH",
      /^\/v1\/webhook_endpoints\/([^/]+)$/,
      ({ params, body }) =>
        Object.assign(find(ds().endpoints, params[0] ?? "", "webhook endpoint"), body),
    ],
    [
      "DELETE",
      /^\/v1\/webhook_endpoints\/([^/]+)$/,
      ({ params }) => {
        const d = ds();
        const ep = find(d.endpoints, params[0] ?? "", "webhook endpoint");
        d.endpoints = d.endpoints.filter((e) => e.id !== ep.id);
        return ep;
      },
    ],
    [
      "POST",
      /^\/v1\/webhook_endpoints\/([^/]+)\/rotate_secret$/,
      ({ params }) => ({
        ...find(ds().endpoints, params[0] ?? "", "webhook endpoint"),
        secret: `whsec_${Math.random().toString(36).slice(2)}${Math.random().toString(36).slice(2)}`,
      }),
    ],
    [
      "GET",
      /^\/v1\/webhook_endpoints\/([^/]+)\/deliveries$/,
      ({ params, query }) =>
        page(
          ds().deliveries.filter((x) => x.endpoint === params[0]),
          query,
        ),
    ],
    // test clocks and simulations
    [
      "GET",
      /^\/v1\/test_clocks$/,
      ({ query }) =>
        withTest(() =>
          page(
            ds().clocks.filter((c) => c.status !== "deleted"),
            query,
          ),
        ),
    ],
    [
      "POST",
      /^\/v1\/test_clocks$/,
      ({ body }) => {
        requireTest();
        const d = ds();
        const frozen = typeof body.frozen_time === "string" ? body.frozen_time : nsToInstant(now());
        const clockObj: TestClock = {
          id: mkId("tc"),
          object: "test_clock",
          created: nsToInstant(now()),
          livemode: false,
          metadata: {},
          name: typeof body.name === "string" ? body.name : null,
          frozen_time: nsToInstant(instantNs(frozen)),
          status: "ready",
          last_advance: null,
        };
        d.clocks.unshift(clockObj);
        return clockObj;
      },
    ],
    [
      "GET",
      /^\/v1\/test_clocks\/([^/]+)$/,
      ({ params }) => find(ds().clocks, params[0] ?? "", "test clock"),
    ],
    [
      "POST",
      /^\/v1\/test_clocks\/([^/]+)\/advance$/,
      ({ params, body }) => {
        requireTest();
        const d = ds();
        const c = find(d.clocks, params[0] ?? "", "test clock");
        const from = instantNs(c.frozen_time);
        const to = typeof body.to === "string" ? instantNs(body.to) : from + HOUR;
        if (to <= from)
          throw new MockProblem(400, "parameter_invalid", "A test clock only moves forward.", {
            param: "to",
          });
        if (to - from > 90n * 24n * HOUR) {
          throw new MockProblem(400, "parameter_invalid", "Advance at most 90 days at a time.", {
            param: "to",
          });
        }
        const hours = (to - from) / HOUR;
        const fired: Event[] = [];
        const e = emit(
          d,
          "test_clock.advanced",
          { id: c.id, type: "test_clock" },
          { test_clock: c.id, from: c.frozen_time, to: nsToInstant(to) },
        );
        fired.push(e);
        if (hours > 0n) {
          const n = hours > 24n ? 24n : hours;
          for (let i = 0n; i < n; i++) {
            fired.push(
              emit(
                d,
                "flow.checkpointed",
                { id: c.id, type: "test_clock" },
                { test_clock: c.id, through: nsToInstant(from + (i + 1n) * HOUR) },
              ),
            );
          }
        }
        c.frozen_time = nsToInstant(to);
        c.last_advance = { from: nsToInstant(from), to: nsToInstant(to), events: fired };
        return c;
      },
    ],
    [
      "DELETE",
      /^\/v1\/test_clocks\/([^/]+)$/,
      ({ params }) => {
        const c = find(ds().clocks, params[0] ?? "", "test clock");
        c.status = "deleted";
        return c;
      },
    ],
    [
      "POST",
      /^\/v1\/simulations\/charges\/([^/]+)\/(succeed|fail|dispute)$/,
      ({ params }) => {
        requireTest();
        const d = ds();
        const c = find(d.charges, params[0] ?? "", "charge");
        const outcome = params[1];
        const rec = d.flows.find((f) => f.id === c.flow);
        if (outcome === "succeed") {
          c.status = "succeeded";
          c.failure = null;
          emit(d, "charge.succeeded", { id: c.id, type: "charge" }, { flow: c.flow });
        } else if (outcome === "fail") {
          c.status = "failed";
          c.failure = { code: "card_declined", next_action_url: "/p/save-method/cs_01JMOCKFIX" };
          emit(d, "charge.failed", { id: c.id, type: "charge" }, { flow: c.flow });
          if (rec && rec.status === "active") {
            pauseAt(d, rec, now(), "charge_failed");
            emit(d, "flow.paused", { id: rec.id, type: "flow" }, { reason: "charge_failed" });
            pushSync(d, rec);
          }
        } else {
          d.disputes.unshift({
            id: mkId("dsp"),
            object: "dispute",
            charge: c.id,
            amount: c.amount,
            status: "needs_response",
            reason: "general",
            evidence_due_by: nsToInstant(now() + 7n * 24n * HOUR),
            evidence_export: null,
            created: nsToInstant(now()),
            livemode: d.livemode,
          });
          emit(d, "dispute.opened", { id: c.id, type: "charge" }, { flow: c.flow });
        }
        return c;
      },
    ],
    [
      "POST",
      /^\/v1\/simulations\/reservations\/([^/]+)\/decline_next_capture$/,
      ({ params }) => {
        requireTest();
        const d = ds();
        const r = find(d.reservations, params[0] ?? "", "reservation");
        const rec = d.flows.find((f) => f.id === r.flow);
        if (rec) rec.declineNext = true;
        return r;
      },
    ],
    // hosted sessions (public)
    [
      "GET",
      /^\/v1\/sessions\/([^/]+)$/,
      ({ params }) => {
        const s = ds().sessions.get(params[0] ?? "") ?? fixSession(params[0] ?? "");
        const { target: _target, ...rest } = s;
        return rest;
      },
    ],
    [
      "POST",
      /^\/v1\/sessions\/([^/]+)\/complete$/,
      ({ params, body }) => {
        const d = ds();
        const s = d.sessions.get(params[0] ?? "") ?? fixSession(params[0] ?? "");
        if (s.status !== "open")
          throw new MockProblem(409, "session_not_open", "This link was already used.");
        if (s.kind === "connect") {
          const payee = find(d.payees, s.target, "payee");
          payee.connect = {
            provider: "stripe",
            account_id: `acct_1Mock${payee.name.replace(/\W/g, "")}`,
            status: "connected",
            dashboard_url: "https://dashboard.stripe.com/test/dashboard",
          };
          payee.standing = "can_receive";
          emit(d, "payee.connected", { id: payee.id, type: "payee" }, {});
        } else {
          const bank = (body.bank_account ?? null) as { account_number?: string } | null;
          if (bank) {
            const acct = (bank.account_number ?? "").replace(/\s+/g, "");
            if (!/^\d{4,17}$/.test(acct)) {
              throw new MockProblem(400, "bank_account_invalid", "Enter the account number.", {
                param: "bank_account.account_number",
              });
            }
            const payer = find(d.payers, s.target, "payer");
            const pm: PaymentMethod = {
              id: mkId("pm"),
              object: "payment_method",
              created: nsToInstant(now()),
              livemode: d.livemode,
              metadata: {},
              kind: "us_bank_account",
              brand: "STRIPE TEST BANK",
              last4: acct.slice(-4),
              exp_month: null,
              exp_year: null,
              mandate: { accepted_at: nsToInstant(now()), text: s.mandate_text ?? ACH_MANDATE },
              status: "active",
              usable_on: d.payees.filter((p) => p.connect.status === "connected").map((p) => p.id),
            };
            for (const m of payer.payment_methods) if (m.status === "active") m.status = "removed";
            payer.payment_methods.unshift(pm);
            emit(
              d,
              "payer.payment_method_saved",
              { id: payer.id, type: "payer" },
              { payment_method: pm.id },
            );
            s.status = "complete";
            const { target: _t, ...done } = s;
            return done;
          }
          const card = (body.card ?? null) as {
            number?: string;
            exp_month?: number;
            exp_year?: number;
          } | null;
          const number = (card?.number ?? "").replace(/\s+/g, "");
          if (number === "4000000000000077") {
            throw new MockProblem(
              402,
              "card_prepaid_refused",
              "Prepaid cards are not accepted. Use another card.",
            );
          }
          if (number === "4000002760003184") {
            throw new MockProblem(
              402,
              "card_requires_action",
              "Your bank needs you to confirm this card. Try again and approve it.",
            );
          }
          if (!/^\d{12,19}$/.test(number)) {
            throw new MockProblem(400, "card_number_invalid", "Enter the card number.", {
              param: "card.number",
            });
          }
          if (number.endsWith("0002")) {
            throw new MockProblem(402, "card_declined", "The card was declined. Try another card.");
          }
          const payer = find(d.payers, s.target, "payer");
          const pm: PaymentMethod = {
            id: mkId("pm"),
            object: "payment_method",
            created: nsToInstant(now()),
            livemode: d.livemode,
            metadata: {},
            kind: "card",
            brand: number.startsWith("4")
              ? "visa"
              : number.startsWith("5")
                ? "mastercard"
                : number.startsWith("3")
                  ? "amex"
                  : "card",
            last4: number.slice(-4),
            exp_month: Number(card?.exp_month ?? 12),
            exp_year: Number(card?.exp_year ?? 2030),
            mandate: { accepted_at: nsToInstant(now()), text: s.mandate_text ?? CARD_TERMS },
            status: "active",
            usable_on: d.payees.filter((p) => p.connect.status === "connected").map((p) => p.id),
          };
          for (const m of payer.payment_methods) if (m.status === "active") m.status = "removed";
          payer.payment_methods.unshift(pm);
          emit(
            d,
            "payer.payment_method_saved",
            { id: payer.id, type: "payer" },
            { payment_method: pm.id },
          );
        }
        s.status = "complete";
        const { target: _target, ...rest } = s;
        return rest;
      },
    ],
    // admin (the staff listener answers raw rows: UUIDs, integer minor units)
    [
      "GET",
      /^\/admin\/v1\/overview$/,
      (): AdminOverview => {
        const d = datasets.test;
        const ok = d.charges.filter(
          (c) => c.status === "succeeded" && c.kind !== "authorize" && c.kind !== "refund",
        );
        return {
          object: "admin_overview",
          counts: {
            accounts: 2,
            payees: d.payees.length,
            payers: d.payers.length,
            flows_active: d.flows.filter((f) => f.status === "active").length,
            flows_paused: d.flows.filter((f) => f.status === "paused").length,
            charges_succeeded_minor: ok.reduce((n, c) => n + Number(c.amount.minor), 0),
            application_fees_minor: ok.reduce((n, c) => n + Number(c.application_fee.minor), 0),
            open_cases: 1,
            open_disputes: d.disputes.length,
            ledger_entries: 1842,
          },
        };
      },
    ],
    [
      "GET",
      /^\/admin\/v1\/accounts$/,
      ({ query }): List<AdminAccount> =>
        page(
          [datasets.test, datasets.live].map((d, i) => ({
            id: `0193f1c2-7a5e-7c3d-9a10-00000000000${i + 1}`,
            name: d.account.name,
            mode: d.livemode ? "live" : "test",
            ever_fee_ppm: 5000,
            created_at: nsToInstant(now() - 30n * 24n * HOUR),
          })),
          query,
        ),
    ],
    [
      "GET",
      /^\/admin\/v1\/reconciliation_cases$/,
      ({ query }): List<ReconciliationCase> =>
        page(
          [
            {
              id: "0193f1c2-7a5e-7c3d-9a10-0000000000c1",
              rail: "stripe",
              position: "payee:acct_1MockAlice:charges",
              as_of: nsToInstant(now() - 9n * HOUR),
              ledger_minor: 12000,
              rail_minor: 12030,
              currency: "USD",
              status: "open",
              opened_at: nsToInstant(now() - 9n * HOUR),
            },
          ],
          query,
        ),
    ],
    [
      "GET",
      /^\/admin\/v1\/disputes$/,
      ({ query }): List<AdminDispute> =>
        page(
          datasets.test.disputes.map((x, i) => ({
            id: `0193f1c2-7a5e-7c3d-9a10-0000000000d${i + 1}`,
            account_id: "0193f1c2-7a5e-7c3d-9a10-000000000001",
            charge_id: x.charge,
            payee_id: datasets.test.charges.find((c) => c.id === x.charge)?.payee ?? "",
            amount_minor: Number(x.amount.minor),
            status: "open",
            outcome: null,
            opened_at: x.created,
            evidence_due_at: x.evidence_due_by,
          })),
          query,
        ),
    ],
    [
      "GET",
      /^\/admin\/v1\/plugins$/,
      () => ({
        object: "list",
        has_more: false,
        next_cursor: null,
        data: [
          {
            id: "rail-fake",
            version: "0.1.0",
            description: "The test rail: scripted outcomes, moves no money.",
          },
          {
            id: "rail-stripe",
            version: "0.1.0",
            description: "Stripe Connect Standard, direct charges.",
          },
          {
            id: "funding-reserve",
            version: "0.1.0",
            description: "Authorize a block, capture what accrued.",
          },
          { id: "funding-charge", version: "0.1.0", description: "One debit per window." },
          {
            id: "webhooks",
            version: "0.1.0",
            description: "Standard Webhooks delivery from the outbox.",
          },
        ],
        flags: { ...FLAGS },
        holding_level: "party",
      }),
    ],
    [
      "GET",
      /^\/admin\/v1\/audit$/,
      ({ query }): List<AuditEntry> =>
        page(
          [
            {
              id: "0193f1c2-7a5e-7c3d-9a10-0000000000a2",
              account_id: null,
              actor: "staff:ops@ever.example",
              action: "ledger.verify",
              object_type: null,
              object_id: null,
              decision: "allowed",
              at: nsToInstant(now() - 2n * HOUR),
            },
            {
              id: "0193f1c2-7a5e-7c3d-9a10-0000000000a1",
              account_id: "0193f1c2-7a5e-7c3d-9a10-000000000001",
              actor: "user:dev@northwind.example",
              action: "flow.pause",
              object_type: "flow",
              object_id: datasets.test.flows[1]?.id ?? null,
              decision: "allowed",
              at: nsToInstant(now() - 3n * HOUR),
            },
          ],
          query,
        ),
    ],
    [
      "GET",
      /^\/admin\/v1\/pipes\/notes$/,
      () => ({
        object: "list",
        has_more: false,
        next_cursor: null,
        notes_version: "mock",
        data: SHAPES,
      }),
    ],
    [
      "POST",
      /^\/admin\/v1\/verify-ledger$/,
      (): LedgerVerification => ({
        shards: 2,
        entries: 1842,
        findings: [],
        heads: { "acct:test": "9f2c41d0a7e3", "acct:live": "4be0c7a1192f" },
      }),
    ],
    ["POST", /^\/admin\/v1\/mirror-check$/, () => ({ cases_opened: 0 })],
  ];

  function fixSession(id: string): HostedSession & { target: string } {
    if (id !== "cs_01JMOCKFIX")
      throw new MockProblem(404, "session_not_found", "This link has expired or does not exist.");
    const d = ds();
    const payer = d.payers.find((p) => p.name.startsWith("Globex")) ?? d.payers[0];
    const s = {
      id,
      kind: "save_method" as const,
      rail: "fake",
      status: "open" as const,
      party: { name: payer?.name ?? "" },
      return_url: payer ? `/payers/${payer.id}` : "/",
      stripe: null,
      mandate_text: CARD_TERMS,
      target: payer?.id ?? "",
    };
    d.sessions.set(id, s);
    return s;
  }

  function remember() {
    try {
      globalThis.sessionStorage?.setItem("ever-pay-mock-signed-in", signedIn ? "1" : "0");
    } catch {
      // storage blocked: the choice lasts for this page only
    }
  }
  try {
    const stored = globalThis.sessionStorage?.getItem("ever-pay-mock-signed-in");
    if (stored === "0" && options.signedIn === undefined) signedIn = false;
  } catch {
    // no storage
  }

  function routeCall(method: string, path: string, body: Record<string, unknown> = {}): unknown {
    const url = new URL(path, "http://mock.local");
    for (const [m, pattern, handler] of routes) {
      if (m !== method) continue;
      const match = pattern.exec(url.pathname);
      if (match) return handler({ params: match.slice(1), query: url.searchParams, body, url });
    }
    throw new MockProblem(404, "route_not_found", `The mock has no ${method} ${url.pathname}.`);
  }

  function problemResponse(p: MockProblem): Response {
    return new Response(
      JSON.stringify({
        type: `https://pay-app.ever.co/errors/${p.slug}`,
        title: p.status === 404 ? "Not found" : p.status === 401 ? "Sign in required" : "Refused",
        status: p.status,
        detail: p.detail,
        slug: p.slug,
        ...p.extra,
      }),
      { status: p.status, headers: { "content-type": "application/problem+json" } },
    );
  }

  const mockFetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const req = input instanceof Request ? input : null;
    const url = new URL(req ? req.url : String(input), "http://mock.local");
    const method = (init?.method ?? req?.method ?? "GET").toUpperCase();
    if (options.latencyMs) await new Promise((r) => setTimeout(r, options.latencyMs));
    try {
      if (method === "GET" && url.pathname === "/v1/live") return live(url, init);
      let body: Record<string, unknown> = {};
      const raw = typeof init?.body === "string" ? init.body : req ? await req.text() : "";
      if (raw) {
        try {
          body = JSON.parse(raw) as Record<string, unknown>;
        } catch {
          throw new MockProblem(400, "body_invalid", "The body is not JSON.");
        }
      }
      const key = new Headers(init?.headers).get("idempotency-key");
      const memo = key ? `${method} ${url.pathname} ${key}` : null;
      const replay = memo ? idempotency.get(memo) : undefined;
      if (replay) {
        return new Response(JSON.stringify(replay.body), {
          status: replay.status,
          headers: { "content-type": "application/json", "idempotent-replayed": "true" },
        });
      }
      // A portal session reads its own party only (the server's rule).
      if (
        portalParty &&
        !signedIn &&
        method !== "GET" &&
        !url.pathname.startsWith("/auth/") &&
        !url.pathname.startsWith("/v1/sessions/")
      ) {
        throw new MockProblem(403, "forbidden", "A portal session can only read its own party.");
      }
      const result = routeCall(method, url.pathname + url.search, body);
      if (memo) idempotency.set(memo, { status: 200, body: result });
      if (result === undefined) return new Response(null, { status: 204 });
      return new Response(JSON.stringify(result), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    } catch (error) {
      if (error instanceof MockProblem) return problemResponse(error);
      return problemResponse(new MockProblem(500, "mock_error", String(error)));
    }
  };

  return { fetch: mockFetch as typeof fetch, tick, now };
}

function instantNs(s: string): bigint {
  // Local import-free parse for the mock's own instants (always `…Z` with nine digits).
  const [date = "", frac = "0"] = s.replace("Z", "").split(".");
  return BigInt(Date.parse(`${date}Z`)) * 1_000_000n + BigInt(frac.padEnd(9, "0").slice(0, 9));
}

/** The path prefixes the mock answers; everything else goes to the real network. */
export const MOCK_PREFIXES = ["/v1/", "/auth/", "/p/portal", "/admin/", "/hooks/"];

/**
 * Replaces `globalThis.fetch` so same-origin Ever Pay routes are answered by the mock. Returns the
 * backend. Call once, before the app's first request.
 */
export function installMock(options: MockOptions = {}): MockBackend {
  const backend = createMockBackend({ latencyMs: 120, ...options });
  const original = globalThis.fetch.bind(globalThis);
  const origin = typeof location === "undefined" ? "http://mock.local" : location.origin;
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    const raw = input instanceof Request ? input.url : String(input);
    const url = new URL(raw, origin);
    if (url.origin === origin && MOCK_PREFIXES.some((p) => url.pathname.startsWith(p))) {
      return backend.fetch(url.pathname + url.search, init);
    }
    return original(input, init);
  }) as typeof fetch;
  return backend;
}
