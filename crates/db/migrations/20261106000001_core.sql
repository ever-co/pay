-- SPDX-License-Identifier: Apache-2.0
-- Ever Pay core schema (doc 14). Ids are ULIDs stored as uuid; money is bigint minor units;
-- engine instants are bigint nanoseconds (*_ns). Rate numerators and nanominor residues are bigint:
-- doc 04 §2.4 bounds the reduced numerator at 10^18 and residues are < 10^9, so i64 suffices
-- (doc 14 sketched numeric(39,0); BQ-03).

create extension if not exists btree_gist;

-- ── 1. Tenancy and authority ───────────────────────────────────────────────────────────────
create table ever_pay_account (
  id uuid primary key,
  name text not null,
  mode text not null check (mode in ('test','live')),
  live_twin uuid,
  default_api_version date not null default '2026-10-31',
  platform boolean not null default false,
  holding_level text not null default 'party' check (holding_level in ('party','platform','own')),
  flags jsonb not null default '{}',
  default_pipe_id uuid,
  ever_fee_ppm integer not null default 5000 check (ever_fee_ppm between 0 and 5000),  -- 0.5% of the rate at most; 0 for Ever products
  created_at timestamptz not null default now()
);

create table ever_pay_user (
  id uuid primary key,
  email text not null unique,
  name text,
  oidc_subject text unique,
  created_at timestamptz not null default now()
);

create table ever_pay_membership (
  user_id uuid not null references ever_pay_user,
  account_id uuid not null references ever_pay_account,
  role text not null default 'owner' check (role in ('owner','admin','developer','viewer')),
  primary key (user_id, account_id)
);

create table ever_pay_session (
  id uuid primary key,
  token_hash bytea not null unique,
  user_id uuid references ever_pay_user,
  account_id uuid not null references ever_pay_account,
  party_kind text check (party_kind in ('payer','payee')),   -- a portal session is scoped to one party
  party_id uuid,
  expires_at timestamptz not null,
  created_at timestamptz not null default now()
);

create table ever_pay_api_key (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  kind text not null check (kind in ('publishable','restricted','secret')),
  name text,
  agent boolean not null default false,
  mandate_id uuid,
  scopes text[] not null default '{}',
  prefix text not null,
  last4 text not null,
  hash bytea not null unique,
  version_pin date,
  last_used_at timestamptz,
  revoked_at timestamptz,
  created_at timestamptz not null default now()
);

create table ever_pay_mandate (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  payer_id uuid not null,
  grantee_key_id uuid,
  allowed_payees uuid[],
  max_rate_num bigint, max_rate_den bigint, currency text not null default 'USD',
  max_per_interval_minor bigint, interval text, anchor_ns bigint,
  max_flow_total_minor bigint, confirm_above_minor bigint,
  expires_at timestamptz, revoked_at timestamptz,
  created_at timestamptz not null default now()
);

create table ever_pay_approval (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  mandate_id uuid not null references ever_pay_mandate,
  action text not null, request jsonb not null, amount_minor bigint, currency text,
  requested_by jsonb not null, approved_by jsonb, approved_at timestamptz,
  token_hash bytea,
  expires_at timestamptz not null, used_at timestamptz,
  created_at timestamptz not null default now()
);

create table ever_pay_audit (
  id uuid primary key,
  account_id uuid,
  actor jsonb not null,
  action text not null,
  object_type text, object_id uuid,
  decision text, detail jsonb,
  at timestamptz not null default now()
);

-- ── 2. Pipes ───────────────────────────────────────────────────────────────────────────────
create table ever_pay_pipe (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  name text not null,
  holding_level text not null default 'party' check (holding_level in ('party','platform','own')),
  funding_shape text not null,
  funding_rail text not null,
  payout_rail text not null,
  funding_modes text[] not null,
  rail_cost_payer text not null default 'payee' check (rail_cost_payer in ('payee','payer','platform')),
  payout_control text not null default 'rail_schedule' check (payout_control in ('rail_schedule','ever_triggered')),
  fx_point text not null default 'transfer' check (fx_point in ('transfer','payout')),
  release_policy text not null default 'tiered_at_risk' check (release_policy in ('tiered_at_risk','finality_wait')),
  cooling_hours jsonb,
  free_payout_schedule text,
  compliance_notes jsonb not null default '[]',
  notes_version text not null,
  flags_required text[] not null default '{}',
  currency text not null default 'USD',
  metadata jsonb not null default '{}',
  created_at timestamptz not null default now(),
  updated_at timestamptz,
  unique (account_id, name)
);

-- ── 3. Parties ─────────────────────────────────────────────────────────────────────────────
create table ever_pay_payer (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  name text not null,
  email text,
  external_id text,
  tier smallint not null default 0,
  country char(2),
  funding_policy jsonb not null default '{}',
  default_pipe_id uuid references ever_pay_pipe,
  platform_customer_ref text,              -- the payer as a customer on Ever's platform account: payment methods, never money
  standing text not null default 'ok',
  created_ip text,
  metadata jsonb not null default '{}',
  offboarded_at timestamptz,
  test_clock_id uuid,
  created_at timestamptz not null default now(),
  unique (account_id, external_id)
);

create table ever_pay_payment_method (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  payer_id uuid not null references ever_pay_payer,
  rail text not null,
  kind text not null check (kind in ('card','us_bank_account')),
  rail_ref text not null,
  brand text, last4 text, exp_month smallint, exp_year smallint,
  funding text, issuer_country char(2),
  mandate_accepted_at timestamptz, mandate_text text,
  first_use_done boolean not null default false,  -- the first authorization of every new card forces 3DS
  status text not null default 'active' check (status in ('active','removed')),
  created_at timestamptz not null default now()
);

create table ever_pay_payee (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  name text not null,
  email text,
  external_id text,
  country char(2),
  kind text not null default 'human' check (kind in ('human','software','agent_operator')),  -- polar_usage refuses human payees
  connect_provider text check (connect_provider in ('stripe','polar','fake')),
  provider_account_ref text,               -- the payee's OWN account id; the only thing Ever stores about it
  connect_status text not null default 'needs_connect' check (connect_status in ('needs_connect','connected','needs_attention','disconnected')),
  requirements_url text,
  dashboard_url text,
  connected_at timestamptz, disconnected_at timestamptz,
  provider_balance_available_minor bigint, provider_balance_pending_minor bigint, provider_balance_as_of timestamptz,
  payout_policy jsonb not null default '{}',
  link text unique,
  tier smallint not null default 0,
  metadata jsonb not null default '{}',
  offboarded_at timestamptz,
  created_at timestamptz not null default now(),
  unique (account_id, external_id)
);
create unique index ever_pay_payee_provider_account on ever_pay_payee (connect_provider, provider_account_ref)
  where provider_account_ref is not null and connect_status <> 'disconnected';

create table ever_pay_pipe_party (
  id uuid primary key,
  account_id uuid not null,
  pipe_id uuid not null references ever_pay_pipe,
  payer_id uuid not null references ever_pay_payer,
  payee_id uuid not null references ever_pay_payee,
  provider_customer_ref text not null,     -- the payer as a customer on the payee's own account
  status text not null default 'active',
  window_from_ns bigint,                   -- bank debits: the open window
  created_at timestamptz not null default now(),
  unique (pipe_id, payer_id, payee_id)
);

-- Hosted sessions: connect (payee) and save a payment method (payer). The id is the bearer token
-- of the hosted page; it is single-purpose and expires.
create table ever_pay_hosted_session (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  kind text not null check (kind in ('connect','save_method')),
  party_id uuid not null,
  rail text not null,
  method_kind text,
  status text not null default 'open' check (status in ('open','complete','expired')),
  state_nonce text not null unique,        -- OAuth state
  setup jsonb,                             -- rail setup reference (never the client secret at rest beyond the session's life)
  mandate_text text,
  return_url text,
  result_id uuid,
  expires_at timestamptz not null,
  completed_at timestamptz,
  created_at timestamptz not null default now()
);

-- ── 4. Flows and segments ──────────────────────────────────────────────────────────────────
create table ever_pay_flow (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  payer_id uuid not null references ever_pay_payer,
  payee_id uuid not null references ever_pay_payee,
  pipe_id uuid not null references ever_pay_pipe,
  pipe_settings jsonb not null,            -- copied at open: a pipe change applies to flows opened afterwards (spec 003 US1.4)
  mandate_id uuid references ever_pay_mandate,
  currency text not null,
  requested text not null check (requested in ('running','paused','closed')),
  status text not null check (status in ('scheduled','active','paused','frozen','closed')),
  paused_reason text,
  funded boolean not null default false,   -- the pipe's gate: a live authorization (cards) or no failed window (bank)
  attended boolean not null default true,
  time_source jsonb not null default '{"kind":"clock"}',
  lease_ns bigint, lease_until_ns bigint,
  session_started_ns bigint, max_session_ns bigint not null,
  starts_at_ns bigint, ends_at_ns bigint,
  cap_minor bigint,
  rate_amount text not null, rate_per text not null,
  rate_num bigint not null, rate_den bigint not null,
  settled_through_ns bigint not null,
  settled_minor bigint not null default 0,
  residue bigint not null default 0 check (residue >= 0 and residue < 1000000000),
  ever_fee_ppm integer not null default 0,
  app_fee_ppm integer not null default 0, app_fee_to text, app_fee_rate jsonb,
  surcharge_ppm integer not null default 0, surcharge_to text, surcharge_rate jsonb,
  fee_residue_payee bigint not null default 0, fee_residue_app bigint not null default 0, fee_residue_surcharge bigint not null default 0,
  rail_cost_payer text not null default 'payee',
  funding_rail text not null,
  funding_mode text not null check (funding_mode in ('reserve','charge','prefund','arrears','manual')),
  cadence_ns bigint not null,              -- block (reserve) or window (charge) length
  block_from_ns bigint, block_through_ns bigint,
  reservation_id uuid,
  payment_method_id uuid references ever_pay_payment_method,
  due_minor bigint not null default 0,     -- booked gross + surcharge not yet charged (the next charge)
  due_fee_minor bigint not null default 0, -- application fee owed on the next charge (Ever + platform + surcharge legs)
  charged_minor bigint not null default 0,
  charged_through_ns bigint,
  reference text,
  metadata jsonb not null default '{}',
  test_clock_id uuid,
  opened_at_ns bigint not null,
  closed_at_ns bigint,
  created_at timestamptz not null default now(),
  version bigint not null default 0
);
create index on ever_pay_flow (account_id, created_at desc);
create index on ever_pay_flow (payer_id) where status <> 'closed';
create index on ever_pay_flow (payee_id) where status <> 'closed';
create index on ever_pay_flow (pipe_id) where status <> 'closed';

create table ever_pay_segment (
  flow_id uuid not null references ever_pay_flow,
  seq integer not null,
  from_ns bigint not null,
  through_ns bigint,
  rate_num bigint not null, rate_den bigint not null,
  state text not null check (state in ('accruing','paused')),
  reason text,
  primary key (flow_id, seq),
  check (through_ns is null or from_ns < through_ns)
);
create unique index ever_pay_segment_one_open on ever_pay_segment (flow_id) where through_ns is null;

create table ever_pay_checkpoint (
  id uuid primary key,
  flow_id uuid not null references ever_pay_flow,
  seq integer not null,
  from_ns bigint not null, through_ns bigint not null,
  gross_minor bigint not null, ever_fee_minor bigint not null, app_fee_minor bigint not null,
  surcharge_minor bigint not null default 0, net_minor bigint not null,
  charge_id uuid,
  ledger_entry_id uuid,
  reason text not null,
  created_at timestamptz not null default now(),
  unique (flow_id, seq)
);

-- ── 5. Money movements (direct pipes) ──────────────────────────────────────────────────────
create table ever_pay_reservation (
  id uuid primary key,
  account_id uuid not null,
  flow_id uuid,
  payer_id uuid not null, payee_id uuid not null, pipe_id uuid,
  rail text not null, rail_ref text not null,
  amount_minor bigint not null, currency text not null,
  block_from_ns bigint, block_through_ns bigint,
  authorized_at timestamptz not null default now(), expires_at_ns bigint not null,
  captured_minor bigint not null default 0,
  status text not null check (status in ('authorized','captured','released','expired','failed')),
  adopted_from text,
  decline_next_capture boolean not null default false,   -- test-mode simulation
  idempotency_key text unique not null
);

create table ever_pay_charge (
  id uuid primary key,
  account_id uuid not null,
  flow_id uuid references ever_pay_flow,
  payer_id uuid not null, payee_id uuid not null, pipe_id uuid not null,
  pipe_party_id uuid references ever_pay_pipe_party,
  kind text not null check (kind in ('authorize','capture','charge','refund')),
  amount_minor bigint not null, currency text not null,
  application_fee_minor bigint not null default 0,
  rail_cost_minor bigint, rail_cost_paid_by text,
  block_from_ns bigint, block_through_ns bigint,
  reservation_id uuid, payment_method_id uuid,
  status text not null check (status in ('pending','succeeded','failed','canceled')),
  rail text not null,
  provider_ref text,
  failure_code text, next_action_url text,
  idempotency_key text unique not null,
  created_at timestamptz not null default now(),
  succeeded_at timestamptz, failed_at timestamptz
);
create index on ever_pay_charge (flow_id, created_at);
create index on ever_pay_charge (payee_id, created_at);
create index on ever_pay_charge (payer_id, created_at);
create index on ever_pay_charge (provider_ref);

create table ever_pay_refund (
  id uuid primary key, account_id uuid not null, payer_id uuid not null, charge_id uuid not null references ever_pay_charge,
  amount_minor bigint not null, currency text not null, status text not null, rail_ref text,
  idempotency_key text unique not null, created_at timestamptz not null default now()
);

create table ever_pay_dispute (
  id uuid primary key, account_id uuid not null, charge_id uuid references ever_pay_charge, payee_id uuid not null,
  provider_ref text unique,
  amount_minor bigint not null, currency text not null, status text not null,
  opened_at timestamptz not null default now(), evidence_due_at timestamptz, evidence_exported_at timestamptz,
  closed_at timestamptz, outcome text
);

create table ever_pay_payout (                 -- direct pipes: a read-only mirror of the payee's own payouts
  id uuid primary key, account_id uuid not null, payee_id uuid not null, rail text not null,
  amount_minor bigint not null, currency text not null, speed text not null default 'standard',
  status text not null, rail_ref text unique, mirrored boolean not null default true,
  arrives_by timestamptz, paid_at timestamptz, created_at timestamptz not null default now()
);

-- ── 6. The ledger (doc 05) ─────────────────────────────────────────────────────────────────
create table ever_pay_ledger_account (
  key text primary key,
  kind text not null check (kind in ('asset','liability','revenue','expense','clearing','pnl','memo')),
  currency text not null,
  shard text not null,
  posted_minor bigint not null default 0,
  version bigint not null default 0
);

create table ever_pay_ledger_entry (
  id uuid primary key,
  shard text not null,
  seq bigint not null,
  kind text not null,
  reference text,
  idempotency_key text unique not null,
  occurred_at_ns bigint not null,
  recorded_at timestamptz not null default now(),
  corrects_entry_id uuid references ever_pay_ledger_entry,
  released_at_risk boolean not null default false,
  prev_hash bytea,
  hash bytea not null,
  note text,
  unique (shard, seq)
);

create table ever_pay_ledger_posting (
  entry_id uuid not null references ever_pay_ledger_entry,
  idx smallint not null,
  account_key text not null references ever_pay_ledger_account,
  amount_minor bigint not null,           -- signed: debit +, credit −
  currency text not null,
  funding_ref uuid,
  primary key (entry_id, idx)
);
create index on ever_pay_ledger_posting (account_key);

create table ever_pay_ledger_hold (
  id uuid primary key,
  shard text not null,
  debit_key text not null, credit_key text not null,
  amount_minor bigint not null, currency text not null,
  state text not null check (state in ('pending','posted','voided','expired')),
  expires_at_ns bigint,
  posted_minor bigint not null default 0,
  idempotency_key text unique not null,
  created_at timestamptz not null default now()
);

-- The ledger cannot lie: entries and postings are append-only, and every entry sums to zero in one
-- currency at commit (deferred).
create function ever_pay_ledger_immutable() returns trigger language plpgsql as $$
begin
  raise exception 'the ledger is append-only: % on % refused', tg_op, tg_table_name;
end $$;
create trigger ever_pay_ledger_entry_immutable before update or delete on ever_pay_ledger_entry
  for each row execute function ever_pay_ledger_immutable();
create trigger ever_pay_ledger_posting_immutable before update or delete on ever_pay_ledger_posting
  for each row execute function ever_pay_ledger_immutable();
create trigger ever_pay_audit_immutable before update or delete on ever_pay_audit
  for each row execute function ever_pay_ledger_immutable();

create function ever_pay_ledger_balanced() returns trigger language plpgsql as $$
declare s bigint; c integer;
begin
  select coalesce(sum(amount_minor),0), count(distinct currency) into s, c
    from ever_pay_ledger_posting where entry_id = new.entry_id;
  if s <> 0 then raise exception 'ledger entry % does not balance (sum %)', new.entry_id, s; end if;
  if c > 1 then raise exception 'ledger entry % mixes currencies', new.entry_id; end if;
  return null;
end $$;
create constraint trigger ever_pay_ledger_posting_balanced after insert on ever_pay_ledger_posting
  deferrable initially deferred for each row execute function ever_pay_ledger_balanced();

-- ── 7. Outbox, jobs, events, webhooks ──────────────────────────────────────────────────────
create table ever_pay_outbox (
  id uuid primary key,
  account_id uuid,
  topic text not null,
  seq bigserial,
  type text not null,
  payload jsonb not null,
  created_at timestamptz not null default now(),
  dispatched_at timestamptz
);
create index on ever_pay_outbox (dispatched_at) where dispatched_at is null;

create table ever_pay_job (
  id uuid primary key,
  kind text not null,
  subject text not null,
  run_at_ns bigint not null,
  test_clock_id uuid,
  payload jsonb not null default '{}',
  claimed_at timestamptz,
  claimed_by text,
  attempts integer not null default 0,
  last_error text,
  created_at timestamptz not null default now(),
  unique (kind, subject)
);
create index on ever_pay_job (run_at_ns) where claimed_at is null and test_clock_id is null;
create index on ever_pay_job (test_clock_id, run_at_ns) where test_clock_id is not null;

create table ever_pay_event (
  id uuid primary key,
  account_id uuid not null,
  type text not null,
  livemode boolean not null,
  related_type text not null,
  related_id uuid not null,
  data jsonb not null,
  request jsonb,
  created_at timestamptz not null default now()
);
create index on ever_pay_event (account_id, created_at desc);
create index on ever_pay_event (related_id);

create table ever_pay_webhook_endpoint (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  url text not null,
  description text,
  enabled_events text[] not null,
  secret_enc bytea not null,
  previous_secret_enc bytea, previous_until timestamptz,
  status text not null default 'enabled' check (status in ('enabled','disabled')),
  consecutive_failures integer not null default 0,
  disabled_at timestamptz,
  created_at timestamptz not null default now()
);

create table ever_pay_webhook_delivery (
  id uuid primary key,
  endpoint_id uuid not null references ever_pay_webhook_endpoint,
  event_id uuid not null references ever_pay_event,
  attempt integer not null,
  status integer,
  at timestamptz not null default now(),
  next_at timestamptz,
  response_excerpt text
);
create index on ever_pay_webhook_delivery (endpoint_id, at desc);

create table ever_pay_idempotency (
  account_id uuid not null,
  key text not null,
  request_hash bytea not null,
  status integer,
  body jsonb,
  created_at timestamptz not null default now(),
  primary key (account_id, key)
);

-- Inbound provider notifications, deduplicated on the provider's event id (spec 005 US6).
create table ever_pay_rail_notification (
  rail text not null,
  event_id text not null,
  received_at timestamptz not null default now(),
  facts jsonb not null,
  processed_at timestamptz,
  primary key (rail, event_id)
);

-- ── 8. Test clocks, reconciliation, screening ──────────────────────────────────────────────
create table ever_pay_test_clock (
  id uuid primary key,
  account_id uuid not null references ever_pay_account,
  name text,
  frozen_ns bigint not null,
  status text not null default 'ready' check (status in ('ready','advancing','deleted')),
  created_at timestamptz not null default now()
);

create table ever_pay_reconciliation_case (
  id uuid primary key, account_id uuid, rail text not null, position text not null, as_of date not null,
  ledger_minor bigint not null, rail_minor bigint not null, currency text not null,
  status text not null default 'open', resolution jsonb, opened_at timestamptz not null default now()
);

create table ever_pay_sanctions_screening (
  id uuid primary key, account_id uuid not null, party_kind text not null, party_id uuid not null,
  screened_at timestamptz not null default now(), source text not null, lists text[] not null default '{}',
  result text not null check (result in ('clear','hit','review')), reviewed_by jsonb, reviewed_at timestamptz,
  outcome text, frozen boolean not null default false
);
