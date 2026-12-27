// SPDX-License-Identifier: Apache-2.0
/**
 * The objects and request bodies of the Ever Pay MVP API, hand-written from
 * `specs/004-api-and-developer-surface/contracts/mvp-surface.md`.
 *
 * Shaped so they can later be regenerated from `contracts/openapi/ever-pay.v1.json`: one exported
 * interface per schema, named as the schema is (`Flow`, `Charge`, …), request bodies suffixed
 * `Params`, no behaviour in this file. When the generator lands, `generated.ts` replaces the
 * bodies and this file re-exports from it under the same names.
 *
 * Money is never a float here: amounts are decimal strings, `minor` is the integer in minor units,
 * exact rates are `{num, den}` integer strings (nanominor per nanosecond).
 */

/** RFC 3339 with nanoseconds, UTC (`2026-10-31T14:14:32.000000000Z`). */
export type Instant = string;
/** ISO 4217 code (`USD`). */
export type Currency = string;
/** A prefixed ULID (`flow_01J…`). */
export type Id = string;
/** Free-form key/value pairs the integrator attaches. */
export type Metadata = Record<string, string>;

/** `{"amount":"29.06","currency":"USD","minor":2906}`. */
export interface Money {
  amount: string;
  currency: Currency;
  /** Integer minor units. A number on the wire; a string is accepted for very large values. */
  minor: number | string;
}

/** An amount without the `minor` mirror, as some nested fields carry it. */
export interface Amount {
  amount: string;
  currency: Currency;
}

/** An exact rational: nanominor per nanosecond for rates. */
export interface RateExact {
  num: string;
  den: string;
}

export type RatePer = "second" | "minute" | "hour" | "day" | "week" | "month";

/** A rate as sent: `{"amount":"120.00","currency":"USD","per":"hour"}`. */
export interface RateParams {
  amount: string;
  currency: Currency;
  per: RatePer;
}

/** A rate as returned: the same plus the exact rational. */
export interface Rate extends RateParams {
  rate_exact?: RateExact;
}

/** Fields every API object carries. */
export interface ApiObject<O extends string> {
  id: Id;
  object: O;
  created: Instant;
  livemode: boolean;
  metadata: Metadata;
}

/** `{"object":"list","data":[…],"has_more":bool,"next_cursor":string|null}`. */
export interface List<T> {
  object: "list";
  data: T[];
  has_more: boolean;
  next_cursor: string | null;
}

/** `?limit=&cursor=` plus a list's own filters. */
export interface ListParams {
  limit?: number;
  cursor?: string | null;
}

// ── Pipes ─────────────────────────────────────────────────────────────────────

export type HoldingLevel = "party" | "platform" | "own";
export type FundingMode = "reserve" | "charge" | "prefund" | "arrears" | "manual";
export type CostPayer = "payee" | "payer" | "platform";
export type PayoutControl = "rail_schedule" | "ever_triggered";
export type FxPoint = "transfer" | "payout";
export type ReleasePolicy = "tiered_at_risk" | "finality_wait";

/** One setting's note, shown beside it as it is chosen (doc 10 §3.1). */
export interface ComplianceNote {
  setting: string;
  value: string;
  text: string;
  flags_required: string[];
}

export interface Pipe extends ApiObject<"pipe"> {
  name: string;
  holding_level: HoldingLevel;
  funding_shape: string;
  funding_rail: string;
  payout_rail: string;
  funding_modes: FundingMode[];
  rail_cost_payer: CostPayer;
  payout_control: PayoutControl;
  fx_point: FxPoint;
  release_policy: ReleasePolicy;
  currency: Currency;
  flags_required: string[];
  usable: boolean;
  default: boolean;
  compliance_notes: ComplianceNote[];
}

/** The configurable settings of a pipe, as `POST /v1/pipes` and `PATCH` take them. */
export interface PipeSettings {
  name?: string;
  holding_level?: HoldingLevel;
  funding_shape?: string;
  funding_rail?: string;
  payout_rail?: string;
  funding_modes?: FundingMode[];
  rail_cost_payer?: CostPayer;
  payout_control?: PayoutControl;
  fx_point?: FxPoint;
  release_policy?: ReleasePolicy;
  currency?: Currency;
  default?: boolean;
  metadata?: Metadata;
}

export type CreatePipeParams = PipeSettings & { name: string; funding_shape: string };

/** `POST /v1/pipes/preview`: the notes and flags for settings, without creating a pipe. */
export interface PipePreview {
  object: "pipe_preview";
  compliance_notes: ComplianceNote[];
  flags_required: string[];
  /** Why a flow on these settings would be refused (a flag off), or null. */
  refusal: { slug: string; detail: string } | null;
}
export type UpdatePipeParams = PipeSettings;

// ── Payees ────────────────────────────────────────────────────────────────────

export type ConnectStatus = "needs_connect" | "connected" | "needs_attention" | "disconnected";
export type Standing = "can_receive" | "needs_connect" | "needs_attention" | "restricted";

export interface PayeeConnect {
  provider: string;
  account_id: string | null;
  status: ConnectStatus;
  dashboard_url: string | null;
}

export interface Payee extends ApiObject<"payee"> {
  name: string;
  email: string | null;
  external_id: string | null;
  country: string | null;
  connect: PayeeConnect;
  standing: Standing;
}

export interface CreatePayeeParams {
  name: string;
  email?: string;
  external_id?: string;
  country?: string;
  metadata?: Metadata;
}
export type UpdatePayeeParams = Partial<CreatePayeeParams>;

export interface PayeeStandingDoc {
  object: "payee_standing";
  payee: Id;
  standing: Standing;
  reasons?: string[];
}

/** Stripe's own figures for the payee's account, mirrored with their time. */
export interface ProviderBalance {
  available: Money;
  pending: Money;
  as_of: Instant;
}

/** `GET /v1/payees/{id}/balance` on a direct pipe. */
export interface PayeeBalance {
  object: "payee_balance";
  earned: Money;
  charged: Money;
  provider_balance: ProviderBalance | null;
  earning_rate: Rate | null;
  /** One sync per running flow, for the ticker. */
  live: Sync[];
  /** The server's labels for the three numbers (`earned`, `charged`, `provider_balance`). */
  labels?: Record<string, string>;
}

/** A payout made by the provider on the payee's own account, mirrored read-only. */
export interface Payout extends ApiObject<"payout"> {
  payee: Id;
  amount: Money;
  status: string;
  arrival_date: Instant | null;
  provider_ref: string | null;
}

// ── Payers ────────────────────────────────────────────────────────────────────

export type ChargeKind = "authorize" | "capture" | "charge" | "refund";

export interface NextCharge {
  at: Instant;
  amount: Money;
  kind: "capture" | "charge";
  flow?: Id;
  reservation?: Id | null;
  /** True when `amount` is the most it can be (the block's full time); less if work stops. */
  up_to?: boolean;
}

export interface PayerCharges {
  next: NextCharge | null;
  today: Money;
  this_week: Money;
}

export interface PaymentMethod extends ApiObject<"payment_method"> {
  kind: "card" | "us_bank_account";
  brand: string | null;
  last4: string;
  exp_month: number | null;
  exp_year: number | null;
  mandate: { accepted_at: Instant; text: string } | null;
  status: "active" | "removed";
  usable_on: Id[];
}

export interface Payer extends ApiObject<"payer"> {
  name: string;
  email: string | null;
  external_id: string | null;
  default_pipe: Id | null;
  payment_methods: PaymentMethod[];
  charges: PayerCharges;
}

export interface CreatePayerParams {
  name: string;
  email?: string;
  external_id?: string;
  default_pipe?: string;
  metadata?: Metadata;
}
export type UpdatePayerParams = Partial<CreatePayerParams>;

export interface Reservation extends ApiObject<"reservation"> {
  payer: Id;
  payee?: Id;
  flow?: Id | null;
  amount: Money;
  captured: Money | null;
  expires_at: Instant;
  status: "active" | "captured" | "released" | "expired" | "declined";
  adopted_from?: string | null;
}

// ── Flows ─────────────────────────────────────────────────────────────────────

export type FlowStatus = "scheduled" | "active" | "paused" | "frozen" | "closed";
export type PausedReason =
  | "requested"
  | "charge_failed"
  | "underfunded"
  | "lease_expired"
  | "max_session"
  | "scheduled"
  | "payee_unavailable"
  | "cap_reached"
  | "mandate";

export type TimeSource = { kind: "clock" } | { kind: "heartbeat"; lease: string };

/** A fee shown as money per second and per hour — never a percentage. */
export interface FeeRate {
  per_second: string;
  per_hour: string;
  currency: Currency;
  rate_exact: RateExact;
  /** The account the fee goes to (application and surcharge legs). */
  to?: Id;
}

/** A cost the rail charges, with who pays it. */
export interface RailCost {
  event: string;
  amount: string;
  currency: Currency;
  paid_by: CostPayer;
  note: string;
}

export interface FlowFees {
  ever: FeeRate;
  application: FeeRate | null;
  surcharge: FeeRate | null;
  rail: RailCost[];
}

export interface Flow extends ApiObject<"flow"> {
  payer: Id;
  payee: Id;
  pipe: Id;
  status: FlowStatus;
  paused_reason: PausedReason | null;
  rate: Rate;
  rate_exact: RateExact;
  time_source: TimeSource;
  starts_at: Instant | null;
  ends_at: Instant | null;
  cap: Money | null;
  accrued: Amount & { as_of: Instant };
  charged: Amount & { through: Instant | null };
  next_charge: (NextCharge & { reservation?: Id | null }) | null;
  fees: FlowFees;
  sync: Sync;
  reference: string | null;
  closed_at: Instant | null;
  /** How this flow is funded: `reserve` (card blocks) or `charge` (a debit per window). */
  funding?: { mode: FundingMode | string; rail: string; cadence: string };
  /** What has been booked by checkpoints, through when. */
  settled?: Amount & { through: Instant };
  mandate?: Id | null;
  test_clock?: Id | null;
  opened_at?: Instant;
  segments?: Segment[];
}

export interface OpenFlowParams {
  payer: string;
  payee: string;
  pipe?: string;
  rate: RateParams;
  time_source?: TimeSource;
  starts_at?: Instant;
  ends_at?: Instant;
  cap?: Amount;
  fees?: { application?: RateParams & { to: string } };
  reference?: string;
  metadata?: Metadata;
}

export interface FlowQuote {
  object: "flow_quote";
  rate: Rate;
  fees: FlowFees;
  next_charge: NextCharge | null;
  pipe: Id;
  compliance_notes: ComplianceNote[];
}

export interface ReasonParams {
  /** An optional reason the other party sees. */
  reason?: string;
}
export interface SetRateParams extends ReasonParams {
  rate: RateParams;
}

export interface Segment {
  object: "segment";
  /** Order within the flow (the server's key; segments carry no id of their own). */
  seq?: number;
  id?: Id;
  flow?: Id;
  from: Instant;
  through: Instant | null;
  rate_exact?: RateExact;
  rate?: Rate;
  state: "accruing" | "paused" | "closed" | string;
  reason: string | null;
}

export interface Checkpoint {
  id: Id;
  object: "checkpoint";
  flow: Id;
  through: Instant;
  gross: Money;
  fees: { ever: Money; application: Money; surcharge: Money };
  net: Money;
  charge: Id | null;
  reason: string;
  created?: Instant;
}

// ── Sync (doc 04 §9) ──────────────────────────────────────────────────────────

/**
 * The ticker's only input; also the SSE `sync` event payload. `settled` and `residue_nano` are
 * the flow's exact accrual through `settled_through` and nothing later.
 */
export interface Sync {
  flow: Id;
  /** Decimal major units booked through `settled_through` (`"29.06"`). */
  settled: string;
  /** Sub-cent nanominor carried, `0 ≤ residue < 10⁹`. A string on the wire; a number is accepted. */
  residue_nano: string | number;
  /** Nanominor per nanosecond. */
  rate: RateExact;
  currency: Currency;
  state: "accruing" | "paused" | "closed";
  settled_through: Instant;
  stops_at: Instant | null;
  server_now: Instant;
  paused_reason?: PausedReason | null;
}

// ── Charges, disputes ─────────────────────────────────────────────────────────

export type ChargeStatus = "pending" | "succeeded" | "failed" | "canceled";

export interface Charge {
  id: Id;
  object: "charge";
  flow: Id;
  payer: Id;
  payee: Id;
  pipe: Id;
  rail?: string;
  reservation?: Id | null;
  kind: ChargeKind;
  amount: Money;
  application_fee: Money;
  rail_cost: Money | null;
  rail_cost_paid_by: CostPayer | null;
  status: ChargeStatus;
  provider_ref: string | null;
  block: { from: Instant; through: Instant };
  failure: { code: string; next_action_url: string | null } | null;
  created: Instant;
  livemode?: boolean;
  receipt_url?: string | null;
}

export interface ChargeListParams extends ListParams {
  flow?: string;
  payer?: string;
  payee?: string;
  status?: ChargeStatus;
}

export interface Dispute {
  id: Id;
  object: "dispute";
  charge: Id;
  amount: Money;
  status: string;
  reason: string | null;
  evidence_due_by: Instant | null;
  evidence_export: string | null;
  created: Instant;
  livemode?: boolean;
}

// ── Mandates and approvals ────────────────────────────────────────────────────

export interface Mandate extends ApiObject<"mandate"> {
  payer: Id;
  grantee: { account?: Id; key?: Id };
  allowed_payees: Id[];
  max_rate: Rate | null;
  max_per_interval: { amount: Amount; interval: string } | null;
  max_flow_total: Money | null;
  requires_confirmation_above: Money | null;
  expires_at: Instant | null;
  revoked_at: Instant | null;
}

export interface CreateMandateParams {
  payer: string;
  grantee: { account?: string; key?: string };
  allowed_payees?: string[];
  max_rate?: RateParams;
  max_per_interval?: { amount: Amount; interval: string };
  max_flow_total?: Amount;
  requires_confirmation_above?: Amount;
  expires_at?: Instant;
}

export interface Approval {
  id: Id;
  object: "approval";
  mandate: Id;
  action: string;
  amount: Money | null;
  requested_by: string;
  approved_by: string | null;
  expires_at: Instant;
  used_at: Instant | null;
}

// ── Keys, events, webhooks ────────────────────────────────────────────────────

export type ApiKeyKind = "publishable" | "restricted" | "secret";

export interface ApiKey extends ApiObject<"api_key"> {
  name: string | null;
  kind: ApiKeyKind;
  scopes: string[];
  prefix: string;
  last4: string;
  agent?: string | null;
  last_used_at: Instant | null;
  status: "active" | "rolled" | "revoked";
  expires_at?: Instant | null;
  /** The full key. Present only in the response that created or rolled it. */
  secret?: string;
}

export interface CreateApiKeyParams {
  kind: ApiKeyKind;
  name?: string;
  scopes?: string[];
  agent?: string;
}

export interface Event {
  id: Id;
  object: "event";
  type: string;
  created: Instant;
  livemode: boolean;
  related_object: { id: Id; type: string; url: string } | null;
  data: Record<string, unknown>;
}

export interface EventListParams extends ListParams {
  type?: string;
  related_object?: string;
  /** Events a test clock's advance fired (open question in docs/runbooks/frontend.md). */
  test_clock?: string;
}

export interface WebhookEndpoint extends ApiObject<"webhook_endpoint"> {
  url: string;
  description: string | null;
  enabled_events: string[];
  version?: string;
  status: "enabled" | "disabled";
  /** `whsec_…`, present only at creation and rotation. */
  secret?: string;
}

export interface CreateWebhookEndpointParams {
  url: string;
  enabled_events: string[];
  description?: string;
}

export interface UpdateWebhookEndpointParams {
  url?: string;
  enabled_events?: string[];
  description?: string;
  status?: "enabled" | "disabled";
}

export interface WebhookDelivery {
  id: Id;
  object: "webhook_delivery";
  endpoint: Id;
  event: Id;
  event_type: string;
  status: "pending" | "succeeded" | "failed";
  response_status: number | null;
  attempts: number;
  next_attempt_at: Instant | null;
  created: Instant;
}

// ── Test mode ─────────────────────────────────────────────────────────────────

export interface TestClock extends ApiObject<"test_clock"> {
  name: string | null;
  frozen_time: Instant;
  status: "ready" | "advancing" | "deleted";
  /** What the last advance fired, when the server reports it. */
  last_advance?: { from: Instant; to: Instant; events: Event[] } | null;
}

export interface CreateTestClockParams {
  frozen_time: Instant;
  name?: string;
}

// ── Hosted sessions ───────────────────────────────────────────────────────────

export interface ConnectSession {
  object: "connect_session";
  id: Id;
  url: string;
  rail: string;
  expires_at: Instant;
}

export interface SetupSession {
  object: "setup_session";
  id: Id;
  url: string;
  rail: string;
  expires_at: Instant;
}

export interface SetupSessionParams {
  kind?: "card" | "us_bank_account";
  return_url?: string;
}

/** `GET /v1/sessions/{cs_id}` — public; the session id is the credential. */
export interface HostedSession {
  id: Id;
  kind: "connect" | "save_method";
  /** For a save-method session: which kind of method it saves. */
  method_kind?: "card" | "us_bank_account" | null;
  rail: "fake" | "stripe" | string;
  status: "open" | "complete" | "expired";
  party: { name: string };
  return_url: string | null;
  stripe?: { publishable_key: string; client_secret: string; account?: string | null } | null;
  mandate_text: string | null;
}

/**
 * Fake rail: `{}` (connect), `{card: {number, exp_month, exp_year}}` or
 * `{bank_account: {account_number}}` (save). Stripe: `{setup_intent: "seti_…"}` after Stripe.js.
 */
export type CompleteSessionParams =
  | { card: { number: string; exp_month: number; exp_year: number; cvc?: string } }
  | { bank_account: { account_number: string; routing_number?: string } }
  | { setup_intent: string }
  | Record<string, never>;

/** `POST /v1/payees/{id}/portal_sessions` → a link to the party's own view. */
export interface PortalSession {
  url: string;
  expires_at: Instant;
}

// ── State documents ───────────────────────────────────────────────────────────

export interface PayeeState {
  object: "payee_state";
  payee: Payee;
  standing: Standing;
  balance: PayeeBalance;
  flows: Flow[];
  charges?: Charge[];
}

export interface PayerState {
  object: "payer_state";
  payer: Payer;
  standing?: "ok" | "needs_payment_method" | string;
  next_charge?: NextCharge | null;
  flows: Flow[];
  charges?: Charge[];
  mandates: Mandate[];
}

/** `GET /v1/portal/state` — the signed-in party's own state document. */
/**
 * `GET /v1/portal/state` — the signed-in party's own state document: the payee's or the payer's
 * (`object` tells which). Portal sessions are read-only on their own party.
 */
export type PortalState = PayeeState | PayerState;

// ── Auth and meta ─────────────────────────────────────────────────────────────

export interface AuthMe {
  account: { id: Id; name: string; livemode: boolean; twin: Id | null };
  user: { email: string; name: string | null } | null;
  party: { kind: "payee" | "payer"; id: Id } | null;
}

export interface RailEconomics {
  id: string;
  /** Per payment method (the server's shape). */
  methods?: { method: string; economics: unknown }[];
  economics?: Record<string, unknown>;
}

/** A funding shape the deployment registers (doc 08 §2), with its note. */
export interface FundingShape {
  id: string;
  class: "direct" | "balance" | string;
  rail: string;
  modes: FundingMode[];
  flags_required: string[];
  /** False for shapes not built yet: registered with their notes, refusing flows. */
  implemented: boolean;
  note: string;
}

/** A dashboard sign-in provider's id: Ever ID (ZITADEL, `auth.ever.co`) or Rauthy. */
export type SignInProviderId = "ever_id" | "rauthy";

/** One sign-in button the deployment offers (`GET /v1/meta` `sign_in_providers`). */
export interface SignInProvider {
  id: SignInProviderId;
  /** The name people read: "Ever ID", "Rauthy". */
  label: string;
  /** Where sign-in starts: a path on the API's origin; add `?return_to=`. */
  login_url: string;
}

export interface Meta {
  object?: "meta";
  version: string;
  api_version: string;
  plugins:
    | ({ id: string; version?: string; enabled?: boolean } & Record<string, unknown>)[]
    | string[];
  rails: RailEconomics[];
  /** The registered funding shapes and their notes. */
  shapes?: FundingShape[];
  test_rail?: string;
  live_rail?: string;
  /**
   * How people sign in, as one value (for clients that predate `sign_in_providers`): the first
   * offered provider, the dev email login, or neither.
   */
  sign_in?: SignInProviderId | "dev" | "none";
  /** The sign-in buttons to show, in order (Ever ID first unless the deployment's switch says otherwise). */
  sign_in_providers?: SignInProvider[];
  /** The operator's Terms (`EVER_PAY_TERMS_URL`); null when the deployment names none. */
  terms_url?: string | null;
  /** The operator's Privacy Policy (`EVER_PAY_PRIVACY_URL`); null when the deployment names none. */
  privacy_url?: string | null;
  holding_level: HoldingLevel;
  /** Deployment flags (`BALANCE_PIPES`, …); all off by default. */
  flags: Record<string, boolean>;
  pipes: Pipe[];
  /** Whether `POST /auth/dev-login` is on (`EVER_PAY_DEV_LOGIN=1`). See frontend runbook. */
  dev_login?: boolean;
  /** The full compliance-notes catalogue, so the pipe editor can show an unsaved choice's note. */
  pipe_notes?: ComplianceNote[];
}

// ── Admin (`/admin/v1/*`, separate origin) ────────────────────────────────────
//
// The staff listener (`--admin-bind`, default :8791) answers raw rows: database ids (UUIDs, not
// prefixed), integer minor units. Auth is a staff session (an email in the admin list) or
// `Authorization: Bearer <admin key>`.

export interface AdminOverview {
  object: "admin_overview";
  counts: {
    accounts: number;
    payees: number;
    payers: number;
    flows_active: number;
    flows_paused: number;
    charges_succeeded_minor: number;
    application_fees_minor: number;
    open_cases: number;
    open_disputes: number;
    ledger_entries: number;
  };
}

export interface AdminAccount {
  id: string;
  name: string;
  mode: "test" | "live" | string;
  /** Ever's fee as parts per million of the rate: a stored fraction, never shown as one. */
  ever_fee_ppm: number;
  created_at: Instant;
}

export interface ReconciliationCase {
  id: string;
  rail: string;
  position: string;
  as_of: Instant;
  ledger_minor: number;
  rail_minor: number;
  currency: string;
  status: "open" | "resolved" | string;
  opened_at: Instant;
}

export interface AdminDispute {
  id: string;
  account_id: string;
  charge_id: string;
  payee_id: string;
  amount_minor: number;
  status: string;
  outcome: string | null;
  opened_at: Instant;
  evidence_due_at: Instant | null;
}

export interface AuditEntry {
  id: string;
  account_id: string | null;
  actor: string;
  action: string;
  object_type: string | null;
  object_id: string | null;
  decision: string;
  at: Instant;
}

export interface PluginManifest {
  id: string;
  version: string;
  description: string;
}

export interface AdminPlugins extends List<PluginManifest> {
  flags: Record<string, boolean>;
  holding_level: HoldingLevel;
}

export interface AdminShapes extends List<FundingShape> {
  notes_version?: string;
}

/** `POST /admin/v1/verify-ledger`: every shard walked (sequences, links, zero-sum, totals). */
export interface LedgerVerification {
  shards: number;
  entries: number;
  findings: { shard: string; seq: number | null; problem: string }[];
  /** The head of every shard (pin these elsewhere to show the ledger was not rewritten). */
  heads: Record<string, string>;
}

export interface MirrorCheck {
  cases_opened: number;
}
