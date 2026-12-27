# 14 — Data model (PostgreSQL)

*DDL is a sketch; the migrations in `crates/db/migrations` and each plugin's `MigrationSet` are the
truth. The tables are generated from the object list in doc 08 §2; a column here that doc 08 does not name, or
the reverse, is a defect.*

Conventions: ids are ULIDs stored as `uuid` (128-bit, time-ordered; TigerBeetle-compatible), exposed
with type prefixes; money columns are `bigint` minor units; nanominor residues are `numeric(39,0)`
(sqlx has no `i128` mapping) or two `bigint`s; instants that the engine computes are `bigint`
nanoseconds since the epoch (`*_ns`); human timestamps are `timestamptz`; **every tenant-scoped
table carries `account_id`** for row-level security — the engine's child tables (`segment`,
`checkpoint`, `interval_report`, `settlement_credit`, `pool_member`, `schedule_step`), the ledger
tables, the outbox and the job table do **not**: they are reached only through their parent row or
by the worker, and their RLS policy joins to the parent (`segment → flow.account_id`) or is the
worker role's; plugin tables live in their own schema `p_<plugin>`; nothing in the core joins to a
plugin table. Marks as in doc 08: unmarked tables are in the MVP; tables marked *later* exist in the
schema from the start (the engine and ledger are built for both pipe classes) but stay empty until
their pipe or feature ships.

---

## 1. Tenancy and authority

```sql
create table ever_pay_account (
  id uuid primary key, name text not null, mode text not null check (mode in ('test','live')),
  live_twin uuid,                          -- the live account a test account belongs to
  default_api_version date not null, platform boolean not null default false,
  holding_level text not null default 'party' check (holding_level in ('party','platform','own')),
                                           -- may only narrow the deployment's EVER_PAY_HOLDING (party < platform < own)
  flags jsonb not null default '{}',       -- per-account view of the deployment flags; never wider than the deployment's
  default_pipe_id uuid,                    -- every account has a default pipe (doc 08 §2)
  created_at timestamptz not null default now());

create table ever_pay_api_key (
  id uuid primary key, account_id uuid not null references ever_pay_account,
  kind text not null check (kind in ('publishable','restricted','secret')),
  agent boolean not null default false, mandate_id uuid,            -- agent keys are bound to a mandate
  scopes text[] not null, prefix text not null, last4 text not null, hash bytea not null, -- never the key
  version_pin date, last_used_at timestamptz, revoked_at timestamptz, created_at timestamptz not null default now());

create table ever_pay_mandate (
  id uuid primary key, account_id uuid not null, payer_id uuid not null,
  grantee_account_id uuid, grantee_key_id uuid,
  allowed_payees uuid[],                   -- null = any
  max_rate_num numeric(39,0), max_rate_den bigint, currency text not null,
  max_per_interval_minor bigint, interval text,            -- ISO-8601 duration
  max_flow_total_minor bigint, confirm_above_minor bigint,
  expires_at timestamptz, revoked_at timestamptz, created_at timestamptz not null default now());

create table ever_pay_approval (                           -- one approval object, one explicit expiry (doc 08 §7)
  id uuid primary key, account_id uuid not null, mandate_id uuid not null references ever_pay_mandate,
  action text not null, object_type text, object_id uuid, amount_minor bigint, currency text,
  requested_by jsonb not null, approved_by jsonb, approved_at timestamptz,
  token_hash bytea,                                        -- the approval_token the caller retries with; stored hashed
  expires_at timestamptz not null, used_at timestamptz, created_at timestamptz not null default now());

create table ever_pay_entitlement (                        -- narrows behaviour only; never enables a holding level or a flag (doc 08 §12)
  id uuid primary key, account_id uuid not null references ever_pay_account,
  type text not null check (type in ('rail_limits','cadence_limits','support')),
  limits jsonb not null, granted_by text not null,         -- 'fees-stripe-billing' | 'fees-polar' | 'admin'
  granted_at timestamptz not null default now(), revoked_at timestamptz, external_ref text);

create table ever_pay_audit (                              -- append-only (triggers as the ledger's)
  id uuid primary key, account_id uuid, actor jsonb not null, action text not null,
  object_type text, object_id uuid, decision text, detail jsonb, at timestamptz not null default now());
```

## 2. Pipes

```sql
create table ever_pay_pipe (                               -- the configured path a flow runs through (doc 08 §2); rows registered by plugins; the default pipe is account.default_pipe_id
  id uuid primary key, account_id uuid not null references ever_pay_account, name text not null,
  holding_level text not null default 'party' check (holding_level in ('party','platform','own')),
  funding_shape text not null,                             -- 'stripe_direct' | 'polar_usage' (the direct pipes) | 'stripe_cash_balance' | 'stripe_card_reserve' | 'stripe_connected_payer_debit'
                                                           -- | 'moov_wallet' | 'arrears_destination_charge' | 'platform_prepay' | 'own_account' | 'digital_dollar' (the balance pipes) | a plugin-registered shape
  funding_rail text not null, payout_rail text not null,   -- rail id strings
  funding_modes text[] not null,                           -- subset of {'reserve','charge','prefund','arrears','manual'}; stripe_direct: {'reserve','charge'}
  rail_cost_payer text not null default 'payee' check (rail_cost_payer in ('payee','payer','platform')),
  payout_control text not null default 'rail_schedule' check (payout_control in ('rail_schedule','ever_triggered')),
  fx_point text not null default 'transfer' check (fx_point in ('transfer','payout')),
  release_policy text not null default 'tiered_at_risk' check (release_policy in ('tiered_at_risk','finality_wait')),
  cooling_hours jsonb,                                     -- {t0: 72, t1: 48, t2: 24} by payee tier; ever_triggered only
  free_payout_schedule text,                               -- ISO duration; 'P1W' on hosted rails; ever_triggered only
  compliance_notes jsonb not null default '[]',            -- generated strings, rendered at write time; regenerated by the notes job when the catalogue changes
  flags_required text[] not null default '{}',             -- deployment flag names
  currency text not null default 'USD',
  created_at timestamptz not null default now(), updated_at timestamptz,
  unique (account_id, name));

create table ever_pay_pipe_party (                         -- a payer–payee pair on a direct pipe: the payer's payment method cloned to the payee's provider account
  id uuid primary key, account_id uuid not null, pipe_id uuid not null references ever_pay_pipe,
  payer_id uuid not null, payee_id uuid not null,
  provider_customer_ref text not null,                     -- the payer as a customer on the payee's connected account
  cloned_payment_method_refs jsonb not null default '{}',  -- {pm_id: 'pm_… on the connected account'}
  status text not null, created_at timestamptz not null default now(),
  unique (pipe_id, payer_id, payee_id));
```

## 3. Parties

```sql
create table ever_pay_payer (
  id uuid primary key, account_id uuid not null, name text not null, email text, external_id text,
  tier smallint not null default 0, country char(2),
  funding_policy jsonb not null,            -- validated against the policy plugin's schema
  default_pipe_id uuid references ever_pay_pipe,
  platform_customer_id text,                -- the payer as a customer on Ever's platform account (holds payment methods, never money)
  standing text not null default 'ok', metadata jsonb not null default '{}', created_at timestamptz not null default now(),
  unique (account_id, external_id));

create table ever_pay_payment_method (                     -- saved once on the platform customer (direct pipes)
  id uuid primary key, account_id uuid not null, payer_id uuid not null references ever_pay_payer, rail text not null,
  kind text not null check (kind in ('card','us_bank_account')),
  rail_ref text not null, brand text, last4 text, expires_at date, funding text, regulated_status text, issuer_country char(2),
  mandate_accepted_at timestamptz, mandate_text text,      -- ACH Direct Debit mandate / card off-session terms
  status text not null, created_at timestamptz not null default now());

create table ever_pay_funding_source (                     -- later: balance pipes
  id uuid primary key, account_id uuid not null, payer_id uuid not null references ever_pay_payer, rail text not null,
  kind text not null check (kind in ('card','bank_debit','bank_transfer','vrp_mandate','digital_dollar')),
  scheme text check (scheme in ('ach','sdd_core','sdd_b2b','bacs','cvrp')),   -- decides the reversal window (doc 07 §3)
  beneficiary_name text,                    -- verbatim, as the provider's bank answers VoP/CoP (doc 06 §1.1a)
  rail_ref text not null, last4 text, brand text, expires_at date, status text not null,
  mit_terms_accepted_at timestamptz, created_at timestamptz not null default now());

create table ever_pay_payee (
  id uuid primary key, account_id uuid not null, name text not null, email text, external_id text, country char(2),
  rail text, rail_ref text,                 -- later: an Ever-created connected account (balance pipes), opaque
  connect_provider text check (connect_provider in ('stripe','polar')),
  stripe_account_id text,                   -- the payee's OWN Stripe account (Connect Standard, OAuth); the only thing Ever stores about it
  polar_organization_id text,               -- later: the payee's Polar seller organisation
  connect_status text not null default 'needs_connect' check (connect_status in ('needs_connect','connected','needs_attention','disconnected')),
  dashboard_url text, connected_at timestamptz, disconnected_at timestamptz,
  provider_balance_available_minor bigint, provider_balance_pending_minor bigint, provider_balance_as_of timestamptz,   -- the Balance API mirror, read-only
  standing text not null default 'needs_connect', payout_policy jsonb not null,
  link text unique,                         -- optional public identifier ("payee link")
  tier smallint not null default 0,         -- later: payee trust tier (card-connect, doc 07 §3.3)
  metadata jsonb not null default '{}', created_at timestamptz not null default now(),
  unique (account_id, external_id));

create table ever_pay_payout_destination (                 -- later: balance pipes (on stripe_direct the payee's destinations live in their own Stripe account)
  id uuid primary key, account_id uuid not null, payee_id uuid not null references ever_pay_payee, rail text not null,
  kind text not null check (kind in ('bank','card','paypal','digital_dollar')),
  rail_ref text not null, last4 text, instant_eligible boolean not null default false,
  account_holder_name text,                 -- as the payee's bank holds it (VoP/CoP)
  name_check text check (name_check in ('match','close_match','no_match','not_possible')),
  name_check_suggested text, name_check_at timestamptz,
  added_at timestamptz not null default now(), usable_for_instant_after timestamptz, status text not null);
```

### 3.1 Tax identity, reporting, withholding (later — on `stripe_direct` the payee is Stripe's direct customer and Stripe's own 1099-K treatment applies)

```sql
create table ever_pay_tax_identity (
  id uuid primary key, account_id uuid not null, party_id uuid not null,
  kind text not null check (kind in ('w9','w8ben','w8ben_e','eu_vat','uk_vat')),
  legal_name text, tin_type text, tin_enc bytea,                       -- encrypted; never logged, never returned
  tin_status text not null default 'unverified' check (tin_status in ('unverified','verified','mismatch','missing')),
  tin_checked_at timestamptz, tin_check_source text,                   -- 'stripe' | 'irs_tin_match' | 'vies' | 'vendor:x'
  tax_residence_country char(2), entity_type text,                     -- individual | sole_prop | smllc | company
  signed_at timestamptz, expires_at timestamptz,                       -- W-8: 31 Dec of signed_year + 3
  evidence_ref text, superseded_by uuid);

create table ever_pay_reporting_profile (
  party_id uuid primary key, account_id uuid not null,
  us_filer_role text, us_form_type text,                               -- self | payer | integrator | operator; 1099-NEC | 1099-K | 1099-MISC | none
  dac7_reportable boolean, dac7_operator_id uuid,                      -- who reports this seller, if anyone
  e_delivery_consent_at timestamptz, e_delivery_withdrawn_at timestamptz,
  self_billing_agreed_at timestamptz, self_billing_reviewed_at timestamptz,
  statement_tz text, work_location_country char(2));

create table ever_pay_withholding (
  id uuid primary key, account_id uuid not null, payee_id uuid not null, filer_id uuid not null, jurisdiction text not null, settlement_id uuid,
  amount_minor bigint not null, currency text not null, rate_bp int not null,
  reason text not null,                                                -- missing_tin | b_notice_1 | b_notice_2
  deposited_at timestamptz, deposit_ref text, form_945_year int);

create table ever_pay_threshold (                                      -- never hard-code a tax threshold
  form text, jurisdiction text, tax_year int, amount_minor bigint, min_transactions int,
  source_url text, effective_from date, primary key (form, jurisdiction, tax_year));

create table ever_pay_statement (                                      -- per party per window; a self-billing invoice per payout on balance pipes
  id uuid primary key, account_id uuid not null, party_id uuid not null, party_kind text not null check (party_kind in ('payer','payee')),
  window_start timestamptz not null, window_end timestamptz not null, period_tz text not null,
  seq_no bigint,                                                       -- sequential per payee; set when numbered
  self_billing boolean not null default false, legend text[] not null default '{}',
  totals jsonb not null,                                               -- hours by flow and rate; gross, fees, net, charged
  vat_rate_bp int, vat_amount_minor bigint, fx_rate numeric(20,10), fx_source text, fx_at timestamptz,
  format text[] not null default '{pdf}', immutable_at timestamptz, download_ref text,
  created_at timestamptz not null default now(), unique (party_id, window_start));

create table ever_pay_pay_period (                                     -- W2_PAYROLL flag (spec 012)
  id uuid primary key, account_id uuid not null, employer_id uuid not null, schedule text not null,
  period_start date not null, period_end date not null, close_at timestamptz not null, status text not null,
  accrual_by_employee jsonb not null default '[]',
  partner text, partner_payroll_ref text, partner_funding_status text, partner_credit_limit_minor bigint,
  gate_covered boolean, gate_shortfall_minor bigint, closed_at timestamptz, paid_at timestamptz,
  unique (employer_id, period_start));
```

### 3.2 Agents as sub-payees

```sql
create table ever_pay_agent (
  id uuid primary key, account_id uuid not null, payee_id uuid not null references ever_pay_payee,   -- the operator: the only party ever paid
  display_name text not null, public_key bytea not null,                   -- Ed25519; RFC 9421 Signature-Agent
  max_inbound_rate_num numeric(39,0), max_inbound_rate_den bigint,
  max_per_interval_minor bigint, interval text, allowed_payers jsonb,
  identity_evidence jsonb not null default '[]',                           -- card-network agent registry / know-your-agent provider refs: evidence, never KYC of record
  status text not null, created_at timestamptz not null default now());
```

## 4. Flows and segments (the engine)

```sql
create table ever_pay_flow (
  id uuid primary key, account_id uuid not null,
  payer_id uuid not null references ever_pay_payer, payee_id uuid not null references ever_pay_payee,
  pipe_id uuid not null references ever_pay_pipe,
  mandate_id uuid references ever_pay_mandate,            -- the mandate this flow runs under (doc 18's kill switch; null = none)
  agent_id uuid references ever_pay_agent,                -- sub-payee dimension (nullable)
  currency text not null,
  requested text not null check (requested in ('running','paused','closed')),
  status text not null check (status in ('scheduled','active','paused','frozen','closed')),   -- frozen: sanctions hit (doc 11 §11, C37); cleared by two-person review
  frozen_at timestamptz, frozen_case_id uuid,             -- the sanctions-screening case that froze the flow
  paused_reason text, underfunded boolean not null default false,
  attended boolean not null default true,                 -- the `attended` gate (spec 002 FR-012): false after a pause for funds or a failed charge until an
                                                          -- explicit resume (clock flows) or the next heartbeat (heartbeat flows); nothing auto-resumes at the funding instant
  time_source jsonb not null default '{"kind":"clock"}',  -- {kind, lease?, reporting_window?}
  lease_until_ns bigint, session_started_ns bigint, max_session_ns bigint not null,
  starts_at_ns bigint, ends_at_ns bigint, cap_nanominor numeric(39,0),
  owed_limit_minor bigint,                                -- on_underfunded: owe (balance pipes)
  rate_num numeric(39,0) not null, rate_den bigint not null,    -- the OPEN segment's rate, denormalised
  settled_through_ns bigint not null, settled_minor bigint not null default 0,
  residue numeric(39,0) not null default 0 check (residue >= 0 and residue < 1000000000),
  ever_fee_rate_num numeric(39,0) not null default 0, ever_fee_rate_den bigint not null default 1,   -- fee AS A RATE (nanominor/ns); never a percentage column
  ever_fee_residue numeric(39,0) not null default 0,
  app_fee_rate_num numeric(39,0) not null default 0, app_fee_rate_den bigint not null default 1, app_fee_to_account_id uuid,
  app_fee_residue numeric(39,0) not null default 0,
  rail_cost_payer text not null default 'payee',          -- copied from the pipe at open
  charged_minor bigint not null default 0, charged_through_ns bigint,     -- direct pipes: what has been charged to the payer so far
  rate_model text not null default 'flat', rate_model_params jsonb,
  relay boolean not null default false, schedule_id uuid,
  reference text, metadata jsonb not null default '{}',
  test_clock_id uuid, opened_at timestamptz not null default now(), closed_at timestamptz,
  version bigint not null default 0);        -- optimistic concurrency for the API
create index on ever_pay_flow (payer_id) where status = 'active';
create index on ever_pay_flow (payee_id) where status in ('active','paused');
create index on ever_pay_flow (pipe_id) where status in ('active','paused');
create index on ever_pay_flow (lease_until_ns) where lease_until_ns is not null and status = 'active';

create table ever_pay_segment (
  flow_id uuid not null references ever_pay_flow, seq int not null,
  from_ns bigint not null, through_ns bigint,                  -- null = open
  rate_num numeric(39,0) not null, rate_den bigint not null,
  state text not null check (state in ('accruing','paused')), reason text,
  primary key (flow_id, seq),
  check (through_ns is null or from_ns < through_ns));         -- zero-length segments are legal in the arithmetic but never stored (doc 04 §2.5); adjacency is a test
-- exactly one open segment per non-closed flow
create unique index on ever_pay_segment (flow_id) where through_ns is null;

create table ever_pay_interval_report (                      -- time_source: reported
  id uuid primary key, flow_id uuid not null, from_ns bigint not null, to_ns bigint not null,
  span int8range generated always as (int8range(from_ns, to_ns, '[)')) stored,   -- nanosecond precision; tstzrange would truncate to microseconds
  reported_at timestamptz not null default now(), checkpoint_id uuid, late boolean not null default false,   -- late = booked behind the frontier as a signed late entry
  exclude using gist (flow_id with =, span with &&));          -- btree_gist; no overlaps

create table ever_pay_checkpoint (
  id uuid primary key, flow_id uuid not null, seq int not null,
  from_ns bigint not null, through_ns bigint not null,
  gross_minor bigint not null, ever_fee_minor bigint not null, app_fee_minor bigint not null, net_minor bigint not null,
  from_final_minor bigint not null default 0, from_provisional_minor bigint not null default 0,  -- balance pipes: how the gross was funded
  charge_id uuid,                                                          -- direct pipes: the capture or charge that carried this checkpoint
  ledger_entry_id uuid not null, reason text not null, created_at timestamptz not null default now(),
  cost_minor bigint, cost_currency text,                                   -- rail cost attributable to this checkpoint (doc 08 §12)
  attestation jsonb,                                                       -- {type, uri, hash, signed_by: agt_…}
  receipt_id uuid,
  unique (flow_id, seq));

create table ever_pay_receipt (                                            -- Ever-signed; the MPP Payment-Receipt shape
  id uuid primary key, account_id uuid not null, checkpoint_id uuid not null references ever_pay_checkpoint, flow_id uuid not null, agent_id uuid,
  through_ns bigint not null, gross_minor bigint not null, net_minor bigint not null, attestation_hash bytea,
  jws text not null, key_id text not null, created_at timestamptz not null default now());

create table ever_pay_schedule (                                           -- doc 18: nothing_until, steps (later at the API; in the engine from the start)
  id uuid primary key, account_id uuid not null, flow_id uuid not null references ever_pay_flow,
  starts_at_ns bigint, nothing_until_ns bigint, ends_at_ns bigint, created_at timestamptz not null default now());
create table ever_pay_schedule_step (
  schedule_id uuid not null references ever_pay_schedule, seq int not null, at_ns bigint not null,
  rate_num numeric(39,0) not null, rate_den bigint not null, primary key (schedule_id, seq));

create table ever_pay_pool (                                               -- doc 18 (later at the API)
  id uuid primary key, account_id uuid not null, owner_payee_id uuid not null references ever_pay_payee,
  remaining_member_payee_id uuid, fee_rate_num numeric(39,0), fee_rate_den bigint,
  status text not null, created_at timestamptz not null default now());
create table ever_pay_pool_member (
  pool_id uuid not null references ever_pay_pool, payee_id uuid not null references ever_pay_payee,
  shares bigint not null check (shares > 0), from_ns bigint not null, through_ns bigint,   -- a share change closes a row and opens the next
  primary key (pool_id, payee_id, from_ns));

create table ever_pay_payment (                                            -- one-off payments; the unit of an MPP subscription (later at the API)
  id uuid primary key, account_id uuid not null, payer_id uuid not null, payee_id uuid, pool_id uuid,
  amount_minor bigint not null, currency text not null, effective_at_ns bigint not null, reason text,
  status text not null, ledger_entry_id uuid, charge_id uuid, schedule_ref text,
  idempotency_key text unique not null, created_at timestamptz not null default now(),
  check ((payee_id is null) <> (pool_id is null)));
```

The exhaustion, cap, lease, session, block-capture and periodic-checkpoint jobs are rows in
`ever_pay_job` (§7) keyed `(kind, subject)` so there is at most one per payer/flow.

## 5. Money movements

```sql
create table ever_pay_charge (                             -- direct pipes: every authorize / capture / charge / refund Ever instructed on the payee's provider account
  id uuid primary key, account_id uuid not null, flow_id uuid not null references ever_pay_flow,
  payer_id uuid not null, payee_id uuid not null, pipe_id uuid not null, pipe_party_id uuid references ever_pay_pipe_party,
  kind text not null check (kind in ('authorize','capture','charge','refund')),
  amount_minor bigint not null, currency text not null,
  application_fee_minor bigint not null default 0,         -- Ever's fee (+ the platform's) collected on this charge
  rail_cost_minor bigint, rail_cost_paid_by text,          -- the provider's processing fee as reported, and who bore it
  block_from_ns bigint, block_through_ns bigint,           -- the hour block (reserve) or the window (charge)
  reservation_id uuid, payment_method_id uuid references ever_pay_payment_method,
  status text not null, provider_ref text,                 -- the PaymentIntent / Charge id on the connected account, opaque
  failure_code text, next_action_url text,
  idempotency_key text unique not null, created_at timestamptz not null default now(), succeeded_at timestamptz, failed_at timestamptz);
create index on ever_pay_charge (flow_id, created_at);
create index on ever_pay_charge (payee_id, created_at);

create table ever_pay_reservation (
  id uuid primary key, account_id uuid not null, payer_id uuid not null, payee_id uuid, pipe_id uuid, rail text not null, rail_ref text not null,
  amount_minor bigint not null, currency text not null, authorized_at timestamptz not null, expires_at timestamptz not null,
  captured_minor bigint not null default 0, status text not null, adopted_from text,   -- an authorization adopted by reference (Ever Now checkout hold)
  idempotency_key text unique not null);

create table ever_pay_funding (                            -- later: balance pipes
  id uuid primary key, account_id uuid not null, payer_id uuid not null, rail text not null,
  kind text not null check (kind in ('charge','deposit','draw','capture')),
  amount_minor bigint not null, currency text not null,
  status text not null, rail_ref text, idempotency_key text unique not null,
  finality text not null, final_at timestamptz,            -- when provisional becomes final (the rail's finality)
  release_at timestamptz,                                  -- when the tier releases it to the payee; before final_at it is released_at_risk
  reservation_id uuid, source_id uuid, rail_fee_minor bigint,
  created_at timestamptz not null default now(), succeeded_at timestamptz, failed_reason text);

create table ever_pay_settlement (                         -- later: balance pipes — one rail crossing per payer per window
  id uuid primary key, account_id uuid not null, payer_id uuid not null, pipe_id uuid not null, rail text not null,
  window_start timestamptz not null, window_end timestamptz not null,
  gross_minor bigint not null, currency text not null, funding_id uuid, status text not null,
  deferred_until timestamptz,                              -- below the rail minimum: rolled forward (doc 08 §4 settlement.deferred)
  tax_year int, fee_minor bigint, withheld_minor bigint,
  idempotency_key text unique not null, unique (payer_id, pipe_id, window_start));
create table ever_pay_settlement_credit (                  -- the per-payee transfers of a settlement
  settlement_id uuid not null, payee_id uuid not null, net_minor bigint not null, currency text not null, rail_ref text, status text not null,
  fx_conversion_id uuid,                                   -- fx_point = transfer: the conversion made on this credit
  primary key (settlement_id, payee_id));

create table ever_pay_payout (                             -- balance pipes: Ever-triggered or scheduled payouts; direct pipes: a read-only mirror of the payee's own payouts
  id uuid primary key, account_id uuid not null, payee_id uuid not null, destination_id uuid, rail text not null,
  amount_minor bigint not null, fee_minor bigint not null default 0, currency text not null,
  speed text not null check (speed in ('standard','instant')), status text not null, rail_ref text,
  mirrored boolean not null default false,                 -- true on direct pipes
  fx_conversion_id uuid,                                   -- fx_point = payout
  idempotency_key text unique, requested_at timestamptz not null default now(), arrives_by timestamptz, paid_at timestamptz, failed_reason text);

create table ever_pay_refund (id uuid primary key, account_id uuid not null, payer_id uuid not null, charge_id uuid, funding_id uuid,
  amount_minor bigint not null, currency text not null,
  status text not null, rail_ref text, idempotency_key text unique not null, created_at timestamptz not null default now());

create table ever_pay_dispute (id uuid primary key, account_id uuid not null, charge_id uuid, funding_id uuid, payee_id uuid not null,
  amount_minor bigint not null, currency text not null, status text not null,
  opened_at timestamptz not null, evidence_due_at timestamptz, evidence_exported_at timestamptz, closed_at timestamptz, outcome text,
  recovery jsonb not null default '[]');                   -- balance pipes: the recovery chain; direct pipes: the payee is merchant of record

create table ever_pay_fx_quote (                           -- later
  id uuid primary key, account_id uuid not null, pair text not null, rate numeric(20,10) not null,
  rate_type text not null check (rate_type in ('locked','indicative')), lock_expires_at timestamptz,
  provider text not null, provider_ref text, reference_source text, reference_rate numeric(20,10), reference_as_of timestamptz,
  markup_bp int, components jsonb, disclosure jsonb, created_at timestamptz not null default now());
create table ever_pay_fx_conversion (                      -- later: two single-currency ledger entries joined by one conversion
  id uuid primary key, account_id uuid not null, quote_id uuid references ever_pay_fx_quote,
  from_currency text not null, to_currency text not null, from_minor bigint not null, to_minor bigint not null,
  rounding_minor bigint not null default 0, variance_minor bigint, rail_reported_rate numeric(20,10),
  entry_from_id uuid not null, entry_to_id uuid not null, point text not null check (point in ('transfer','payout')),
  created_at timestamptz not null default now());
```

## 6. The ledger (doc 05)

The chart of accounts is doc 05 §3; the keys the engine and the rail handlers post to (the `key`
column below) include, beside the payer/payee/fee/rail accounts:
`due:{payer}:{payee}` and `earned:{payee}` (direct pipes: what the payer owes for booked seconds and
what the payee has earned, before the charge), `mirror:{rail}:{payee}` (the payee's own provider
balance, mirrored), `fees:ever:receivable` (Ever's application fee from the charge to the provider's
payout of it), `rail:{rail}:cash_balance:{payer}` (balance pipes: the payer's cash balance on the
provider), `payer:{payer}:owes` (the memo pair of `owed`), `payee:{payee}:unsettled` (checkpointed,
not yet carried by the window — *arriving*), `payee:{payee}:available:final` and
`payee:{payee}:available:at_risk` (the two states of the guarantee), `payee:{payee}:in_transit` (a
**liability**), `relay:{account}:balance`, `reserve:losses` and `losses:reserve_expense`. There is no
`payer:in_transit` account — the hold table carries a card authorization between
`authorize` and `capture`.

```sql
create table ever_pay_ledger_account (
  key text primary key,
  kind text not null check (kind in ('asset','liability','revenue','expense','clearing','pnl','memo')),   -- clearing and P&L for FX (doc 05 §3)
  currency text not null, shard text not null,              -- payer or payee id, or 'platform'
  posted_minor bigint not null default 0, pending_debit_minor bigint not null default 0, pending_credit_minor bigint not null default 0,
  version bigint not null default 0);

create table ever_pay_ledger_entry (
  id uuid primary key, shard text not null, seq bigint not null,
  kind text not null, reference text, idempotency_key text unique not null,
  occurred_at_ns bigint not null, recorded_at timestamptz not null default now(),
  corrects_entry_id uuid references ever_pay_ledger_entry,  -- a compensating entry names the entry it corrects (doc 05 §5); never an edit
  released_at_risk boolean not null default false,         -- balance pipes: a tier released this before finality
  prev_hash bytea, hash bytea not null, note text, two_person_ok boolean,
  unique (shard, seq));

create table ever_pay_ledger_posting (
  entry_id uuid not null references ever_pay_ledger_entry, account_key text not null references ever_pay_ledger_account,
  amount_minor bigint not null,                              -- signed; debit +, credit −
  currency text not null, funding_ref uuid,                  -- which funding or charge a provisional/pending leg draws on
  recorded_at timestamptz not null default now()
) partition by range (recorded_at);

create table ever_pay_ledger_hold (                          -- two-phase: pending → post(partial) | void | expire
  id uuid primary key, shard text not null, debit_key text not null, credit_key text not null,
  amount_minor bigint not null, currency text not null, state text not null, expires_at timestamptz, posted_minor bigint not null default 0,
  idempotency_key text unique not null, created_at timestamptz not null default now());

create table ever_pay_dormancy (                             -- later: balance pipes — the escheat clock on anything Ever actually holds (doc 11 §11, C36, C41)
  id uuid primary key, account_id uuid not null, ledger_account_key text not null,   -- 'refunds:pending' or a sweep balance
  party_id uuid, amount_minor bigint not null, currency text not null,
  first_demandable_at timestamptz not null,                -- when the owner first had a right to demand it; Delaware: 5 years from here
  last_contact_at timestamptz, state_of_last_address char(2), reported_at timestamptz, remitted_at timestamptz,
  status text not null check (status in ('active','dormant','reported','remitted','returned')));

create table ever_pay_loss_reserve (                         -- later: balance pipes — sized on the volume released at risk, not on fee revenue
  id uuid primary key, as_of date not null, currency text not null,
  released_at_risk_minor bigint not null, reserve_minor bigint not null, reserve_bp int not null,
  losses_minor bigint not null default 0, review_note text, unique (as_of, currency));
```
Triggers: `BEFORE UPDATE OR DELETE` on entry and posting raise; a deferred constraint trigger asserts
`sum(amount_minor) = 0` and one currency per entry at commit; `ever_pay_ledger_account` running
totals are updated in the same transaction and rebuilt by `verify-ledger`; the hash is computed by
the single committer holding `pg_advisory_xact_lock(hashtext('ledger:' || shard))`. On a direct
pipe the ledger books the same checkpoints and fee legs; the asset side is the payee's own provider
balance (`rail:R:connected:E`, mirrored), and `verify-ledger` checks the mirror against the Balance
API daily.

## 7. Outbox, jobs, events, webhooks

```sql
create table ever_pay_outbox (id uuid primary key, topic text not null, seq bigint not null, type text not null,
  payload jsonb not null, public_payload jsonb, created_at timestamptz not null default now(), dispatched_at timestamptz,
  unique (topic, seq));
create table ever_pay_job (id uuid primary key, kind text not null, subject text not null, run_at timestamptz not null,
  test_clock_id uuid,                                      -- null = real time; a clock-bound job runs when its clock advances past run_at
  payload jsonb not null, claimed_at timestamptz, attempts int not null default 0, last_error text,
  unique (kind, subject));
create index on ever_pay_job (run_at) where claimed_at is null and test_clock_id is null;
create index on ever_pay_job (test_clock_id, run_at) where claimed_at is null and test_clock_id is not null;
create table ever_pay_event (id uuid primary key, account_id uuid not null, type text not null, livemode boolean not null,
  related_type text not null, related_id uuid not null, reason jsonb, api_version date, snapshot jsonb, created_at timestamptz not null default now());
create table ever_pay_webhook_endpoint (id uuid primary key, account_id uuid not null, url text not null, enabled_events text[] not null,
  secret_enc bytea not null, previous_secret_enc bytea, previous_until timestamptz,   -- ENCRYPTED (OpenBao transit / KMS), never hashed: HMAC signing needs the secret itself (doc 12 §4)
  version date, status text not null, consecutive_failures int not null default 0, disabled_at timestamptz);
create table ever_pay_webhook_delivery (id uuid primary key, endpoint_id uuid not null, event_id uuid not null, attempt int not null,
  status int, at timestamptz not null default now(), next_at timestamptz, response_excerpt text);
create table ever_pay_idempotency (account_id uuid not null, key text not null, request_hash bytea not null,
  status int, body jsonb, created_at timestamptz not null default now(), primary key (account_id, key));
```

## 8. Trust, screening, test clocks, reconciliation

```sql
create table ever_pay_trust_tier (                           -- later: configuration rows, per account overrides (spec 003 FR-022, FR-027)
  account_id uuid,                                         -- null = the deployment default
  side text not null check (side in ('payer','payee')), tier smallint not null,
  release_delay text,                                      -- payer tiers: 'P7D' | 'P2D' | 'PT0S' (released_at_risk when before finality)
  instant_cap_minor bigint, cooling text, rolling_reserve_bp int, rolling_reserve_days int,   -- payee tiers (card-connect); no reserve at T0
  promote_after_settled_minor bigint, demote_on text,
  primary key (account_id, side, tier));

create table ever_pay_sanctions_screening (                  -- Ever's own case log (Watchman keeps no queries; Stripe lists events for 30 days)
  id uuid primary key, account_id uuid not null, party_kind text not null, party_id uuid not null,
  screened_at timestamptz not null default now(), source text not null,   -- 'watchman' | 'stripe' | 'manual'
  lists text[] not null, result text not null check (result in ('clear','hit','review')), score numeric(5,2),
  reviewed_by jsonb, reviewed_at timestamptz, outcome text, frozen boolean not null default false);

create table ever_pay_test_clock (id uuid primary key, account_id uuid not null, frozen_ns bigint not null, status text not null);
create table ever_pay_reconciliation_case (id uuid primary key, account_id uuid, rail text not null, position text not null, as_of date not null,
  ledger_minor bigint not null, rail_minor bigint not null, currency text not null, status text not null, resolution jsonb, opened_at timestamptz not null default now());
```

A flow bound to a test clock reads `now` from the clock; the worker runs clock-bound jobs
(`job.test_clock_id`) against the clock's time when the clock advances, and real-time jobs against
real time — the two never share a queue, which is what makes the byte-identical replay of doc 15
test 10 possible together with an injected id and `recorded_at` provider.

## 9. Indexes and scale notes

- Hot path reads: flow by id; active flows by payer (next charge, runway); open segment by flow
  (unique partial index); due jobs by `run_at`; charges by flow.
- Postings partitioned monthly; account running totals make a balance read one row; the hot
  platform-wide accounts (`fees:ever`, `rail:R:funds`) are sharded by suffix and summed on read so a
  checkpoint never contends with every other payer's.
- Row-level security by `account_id` on every tenant table; child tables inherit through their
  parent (see the conventions); the admin role bypasses with an audit row.
- All `*_ns` columns are `bigint`; the segment `CHECK` keeps `from_ns < through_ns` — zero-length
  segments are legal in the engine's arithmetic but are never stored (doc 04 §2.5: two boundaries
  at the same instant collapse before the write); segment adjacency is asserted by a test, not a
  constraint (cross-row constraints are deferred triggers if ever needed).
