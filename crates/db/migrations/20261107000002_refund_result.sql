-- SPDX-License-Identifier: Apache-2.0
-- What a planned refund asked for (null: the rest), so a request sent again under its
-- Idempotency-Key is checked against exactly what it first asked for, and the key the provider
-- was called under, so a plan is always resent under that same key. A plan saved before these
-- columns has neither: it is resent under `rf:<charge>:<from>`, the key it was sent under then.
alter table ever_pay_charge add column refunding_requested bigint;
alter table ever_pay_charge add column refunding_provider_key text;
-- The answer of each refund made under an Idempotency-Key, kept per charge for the key's 24 hours.
-- A refund the provider did not confirm leaves its plan for the next refund on the charge to
-- finish; when another request finishes it, the request that left it reads its refund here when
-- it is sent again, instead of finding no plan and making a second refund.
create table ever_pay_refund_result (
  charge_id uuid not null references ever_pay_charge,
  request_key text not null,
  requested_minor bigint,
  requested_known boolean not null default true,
  response jsonb not null,
  created_at timestamptz not null default now(),
  primary key (charge_id, request_key)
);
