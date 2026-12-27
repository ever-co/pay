// SPDX-License-Identifier: Apache-2.0
// The wire shapes of the MVP surface (`specs/004-api-and-developer-surface/contracts/mvp-surface.md`;
// the committed OpenAPI document wins where they disagree). Amounts are decimal strings in major
// units; the SDK never exposes a float. Fees are rates (`per_second`, `per_hour`) and there is no
// percentage field anywhere.

/** An id string with its prefix (`flow_01J…`). */
export type Id = string;
/** An RFC 3339 instant, nanosecond precision where the engine has it. */
export type Instant = string;
/** Free-form metadata. */
export type Metadata = Record<string, unknown>;

/** `{"amount":"29.06","currency":"USD","minor":2906}` */
export interface Money {
  amount: string;
  currency: string;
  minor?: number;
}

/** A money amount in a request: `{amount, currency}`. */
export interface MoneyInput {
  amount: string;
  currency: string;
}

/** The unit a rate is quoted in. There is no `month`: a month has no fixed length. */
export type RatePer = "second" | "minute" | "hour" | "day" | "week";

/** A rate in a request: `{"amount":"120.00","currency":"USD","per":"hour"}`. */
export interface RateInput {
  amount: string;
  currency: string;
  per: RatePer;
}

/** The exact rational in nanominor per nanosecond. */
export interface RateExact {
  num: string;
  den: string;
}

/** A rate in a response: the request echo plus `rate_exact`. */
export interface Rate extends RateInput {
  rate_exact: RateExact;
}

/** A fee that is a rate. Never a percentage. */
export interface FeeRate {
  per_second: string;
  per_hour: string;
  currency: string;
  rate_exact: RateExact;
  /** Who receives it (application fees and surcharges). */
  to?: string | null;
}

/** A fee rate in a request: a rate, plus who receives it. */
export interface FeeRateInput extends RateInput {
  to?: string;
}

/** The provider's processing cost, quoted per event and paid by one party. */
export interface RailFee {
  event: string;
  amount: string;
  currency: string;
  paid_by: string;
  note: string;
}

/** Every fee of a flow. */
export interface Fees {
  ever: FeeRate;
  application: FeeRate | null;
  surcharge: FeeRate | null;
  rail: RailFee[];
}

/** The base every object carries. */
export interface ApiObject {
  id: Id;
  object: string;
  created?: Instant;
  livemode?: boolean;
  metadata?: Metadata;
  /** Echoed when the object was created with an `Idempotency-Key`. */
  idempotency_key?: string;
}

/** A cursor list. */
export interface List<T> {
  object: "list";
  data: T[];
  has_more: boolean;
  next_cursor: string | null;
}

/** One plain-English note about one pipe setting. */
export interface ComplianceNote {
  setting: string;
  value: string;
  text: string;
  flags_required: string[];
}

export interface Pipe extends ApiObject {
  object: "pipe";
  name: string;
  holding_level: "party" | "platform" | "own";
  funding_shape: string;
  funding_rail: string;
  payout_rail: string;
  funding_modes: string[];
  rail_cost_payer: "payee" | "payer" | "platform";
  payout_control: "rail_schedule" | "ever_triggered";
  fx_point: "transfer" | "payout";
  release_policy: string;
  currency: string;
  flags_required: string[];
  usable: boolean;
  default: boolean;
  compliance_notes: ComplianceNote[];
}

export interface PayeeConnect {
  provider: string | null;
  account_id: string | null;
  status: "needs_connect" | "connected" | "needs_attention" | "disconnected";
  dashboard_url: string | null;
  connected_at?: Instant | null;
  requirements_url?: string | null;
}

export type PayeeStanding = "can_receive" | "needs_connect" | "needs_attention" | "restricted";

export interface Payee extends ApiObject {
  object: "payee";
  name: string;
  email: string | null;
  external_id: string | null;
  country: string | null;
  kind?: "human" | "software" | "agent_operator";
  connect: PayeeConnect;
  standing: PayeeStanding;
}

export interface PaymentMethod extends ApiObject {
  object: "payment_method";
  kind: "card" | "us_bank_account";
  brand: string | null;
  last4: string | null;
  exp_month: number | null;
  exp_year: number | null;
  mandate: { accepted_at: Instant; text: string } | null;
  status: "active" | "removed";
  usable_on: Id[];
}

export interface NextCharge {
  at: Instant;
  amount: Money;
  kind: "capture" | "charge";
  flow?: Id;
  reservation?: Id | null;
  up_to?: boolean;
}

export interface Payer extends ApiObject {
  object: "payer";
  name: string;
  email: string | null;
  external_id: string | null;
  country?: string | null;
  default_pipe: Id | null;
  payment_methods: PaymentMethod[];
  charges: { next: NextCharge | null; today: Money; this_week: Money };
  test_clock?: Id | null;
}

/** The sync (doc 04 §9): the ticker's only input, and the SSE `sync` payload. */
export interface Sync {
  flow: Id;
  /** Major units, booked through `settled_through`. */
  settled: string;
  /** Nanominor residue through `settled_through` (a decimal string). */
  residue_nano: string | number;
  rate: RateExact;
  currency: string;
  state: "accruing" | "paused" | "closed";
  settled_through: Instant;
  stops_at: Instant | null;
  server_now: Instant;
  paused_reason?: string | null;
}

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

export type TimeSource =
  | { kind: "clock" }
  | { kind: "heartbeat"; lease?: string; max_session?: string };

export interface Flow extends ApiObject {
  object: "flow";
  payer: Id;
  payee: Id;
  pipe: Id;
  mandate?: Id | null;
  status: FlowStatus;
  paused_reason: PausedReason | null;
  rate: Rate;
  rate_exact: RateExact;
  time_source: TimeSource;
  funding?: { mode: string; rail: string; cadence: string };
  starts_at: Instant | null;
  ends_at: Instant | null;
  cap: Money | null;
  accrued: { amount: string; currency: string; as_of: Instant };
  settled?: { amount: string; currency: string; through: Instant };
  charged: { amount: string; currency: string; through: Instant | null };
  next_charge: NextCharge | null;
  fees: Fees;
  sync: Sync;
  reference: string | null;
  test_clock?: Id | null;
  opened_at?: Instant;
  closed_at: Instant | null;
  segments?: Segment[];
}

export interface Segment {
  object: "segment";
  seq: number;
  from: Instant;
  through: Instant | null;
  rate_exact: RateExact;
  state: string;
  reason: string | null;
}

export interface Checkpoint extends ApiObject {
  object: "checkpoint";
  flow: Id;
  seq?: number;
  from?: Instant;
  through: Instant;
  gross: Money;
  fees: { ever: Money; application: Money; surcharge: Money };
  net: Money;
  charge: Id | null;
  ledger_entry?: Id | null;
  reason: string;
}

export interface Charge extends ApiObject {
  object: "charge";
  flow: Id | null;
  payer: Id;
  payee: Id;
  pipe: Id;
  kind: "authorize" | "capture" | "charge" | "refund";
  amount: Money;
  application_fee: Money;
  rail_cost: Money | null;
  rail_cost_paid_by: string | null;
  status: "pending" | "succeeded" | "failed" | "canceled";
  rail?: string;
  provider_ref: string | null;
  block: { from: Instant | null; through: Instant | null };
  reservation?: Id | null;
  failure: { code: string; next_action_url: string | null } | null;
}

export interface Refund {
  id: Id;
  object: "refund";
  charge: Id;
  amount: Money;
  status: string;
  provider_ref: string | null;
  idempotency_key?: string;
}

export interface Dispute extends ApiObject {
  object: "dispute";
  [key: string]: unknown;
}

export interface Reservation extends ApiObject {
  object: "reservation";
  [key: string]: unknown;
}

export interface FlowQuote {
  object: "flow_quote";
  rate: Rate;
  pipe: Id;
  fees: Fees;
  first_charge: { kind: string; up_to: Money; every: string };
  funding: { mode: string; cadence: string };
  compliance_notes: ComplianceNote[];
}

export interface ConnectSession {
  id: Id;
  object: "connect_session";
  kind?: "connect";
  url: string;
  rail: string;
  status?: "open" | "complete" | "expired";
  return_url?: string | null;
  expires_at: Instant;
  livemode?: boolean;
}

export interface SetupSession {
  id: Id;
  object: "setup_session";
  kind?: "save_method";
  url: string;
  rail: string;
  status?: "open" | "complete" | "expired";
  return_url?: string | null;
  expires_at: Instant;
  livemode?: boolean;
}

/** A hosted session as its public page reads it (`GET /v1/sessions/{id}`). */
export interface HostedSession {
  id: Id;
  object: "hosted_session";
  kind: "connect" | "save_method";
  rail: string;
  status: "open" | "complete" | "expired";
  party: { name: string };
  return_url: string | null;
  stripe: { publishable_key: string; client_secret: string; account?: string } | null;
  mandate_text: string | null;
  method_kind?: string | null;
  expires_at?: Instant;
}

export interface PayeeBalance {
  object: "payee_balance";
  payee?: Id;
  earned: Money;
  charged: Money;
  provider_balance: { available: Money; pending: Money; as_of: Instant; source?: string } | null;
  earning_rate: FeeRate | null;
  live: Sync[];
  labels?: Record<string, string>;
}

export interface PortalSession {
  url: string;
  expires_at: Instant;
  [key: string]: unknown;
}

export interface Mandate extends ApiObject {
  object: "mandate";
  payer: Id;
  grantee: { key: Id | null };
  allowed_payees: Id[] | null;
  max_rate: { per_hour: string; currency: string; rate_exact: RateExact } | null;
  [key: string]: unknown;
}

export interface Approval {
  id: Id;
  object: "approval";
  mandate: Id;
  action: string;
  /** Returned once, by `approve`. Send it back as `approvalToken` on the retried call. */
  approval_token?: string;
  [key: string]: unknown;
}

export interface ApiKey extends ApiObject {
  object: "api_key";
  kind: "secret" | "restricted" | "publishable";
  name: string | null;
  agent: boolean;
  mandate: Id | null;
  scopes: string[];
  redacted: string;
  /** Shown once, on create and roll. */
  secret?: string;
  status: string;
  last_used_at: Instant | null;
}

export interface Event extends ApiObject {
  object: "event";
  type: string;
  related_object: { id: Id; type: string; url: string } | null;
  data?: Record<string, unknown>;
  [key: string]: unknown;
}

export interface WebhookEndpoint extends ApiObject {
  object: "webhook_endpoint";
  url: string;
  enabled_events: string[];
  status: string;
  description: string | null;
  include_snapshot: boolean;
  /** Shown once, on create and rotate. */
  secret?: string;
  consecutive_failures?: number;
}

export interface TestClock extends ApiObject {
  object: "test_clock";
  name: string | null;
  frozen_time: Instant;
  status: string;
  pending_jobs?: number;
  jobs_run?: number;
}

export interface Meta {
  object: "meta";
  version: string;
  api_version: string;
  plugins: unknown[];
  rails: unknown[];
  holding_level: string;
  flags: Record<string, unknown>;
  shapes: unknown[];
  [key: string]: unknown;
}

// ── request parameters ─────────────────────────────────────────────────────────────────────────

export interface ListParams {
  limit?: number;
  cursor?: string;
}

export interface PipeCreateParams {
  name?: string;
  funding_shape?: string;
  funding_rail?: string;
  payout_rail?: string;
  funding_modes?: string[];
  rail_cost_payer?: "payee" | "payer" | "platform";
  payout_control?: "rail_schedule" | "ever_triggered";
  holding_level?: "party" | "platform" | "own";
  currency?: string;
  default?: boolean;
  metadata?: Metadata;
  [key: string]: unknown;
}

export interface PayeeCreateParams {
  name: string;
  email?: string;
  external_id?: string;
  country?: string;
  kind?: "human" | "software" | "agent_operator";
  metadata?: Metadata;
}

export interface PayerCreateParams {
  name: string;
  email?: string;
  external_id?: string;
  country?: string;
  default_pipe?: Id;
  test_clock?: Id;
  metadata?: Metadata;
}

export interface FlowOpenParams {
  payer: Id;
  payee: Id;
  rate: RateInput;
  pipe?: Id;
  cap?: MoneyInput;
  starts_at?: Instant;
  ends_at?: Instant;
  time_source?: TimeSource;
  fees?: { application?: FeeRateInput; surcharge?: FeeRateInput };
  funding?: { payment_method?: Id; reservation?: Id; block?: string; window?: string };
  mandate?: Id;
  reference?: string;
  /** Refuse the open while another unclosed flow has the same `reference` (`409 flow_reference_in_use`, naming that flow). */
  unique_reference?: boolean;
  metadata?: Metadata;
}

export type FlowQuoteParams = Omit<
  FlowOpenParams,
  "mandate" | "reference" | "unique_reference" | "metadata"
>;

export interface FlowListParams extends ListParams {
  payer?: Id;
  payee?: Id;
  pipe?: Id;
  status?: FlowStatus;
  reference?: string;
}

export interface MandateCreateParams {
  payer: Id;
  allowed_payees?: Id[];
  max_rate?: RateInput;
  max_per_interval?: { amount: string; currency: string; interval: string };
  max_flow_total?: MoneyInput;
  requires_confirmation_above?: MoneyInput;
  grantee_key?: Id;
  expires_at?: Instant;
}

export interface ApiKeyCreateParams {
  kind?: "secret" | "restricted" | "publishable";
  name?: string;
  scopes?: string[];
  agent?: boolean;
  mandate?: Id;
}

export interface WebhookEndpointCreateParams {
  url: string;
  enabled_events?: string[];
  description?: string;
  include_snapshot?: boolean;
}

export interface WebhookEndpointUpdateParams {
  url?: string;
  enabled_events?: string[];
  description?: string;
  status?: "enabled" | "disabled";
}

export interface EventListParams extends ListParams {
  type?: string;
  related?: Id;
}
