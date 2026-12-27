-- SPDX-License-Identifier: Apache-2.0
-- One refund per charge at a time: the claim is taken before what is left is read and held across
-- the rail call, so two refunds never plan from the same total or share a provider key. A claim
-- older than five minutes is stale and may be taken over. The plan (the total it started from,
-- its amount, the request's Idempotency-Key) is written before money moves, so a refund that died
-- between the rail call and the booking is finished under its own provider key, never made twice.
alter table ever_pay_charge add column refunding_at timestamptz;
alter table ever_pay_charge add column refunding_from bigint;
alter table ever_pay_charge add column refunding_amount bigint;
alter table ever_pay_charge add column refunding_key text;
-- `unique_reference` on open looks for an unclosed flow with the same reference on the account.
create index on ever_pay_flow (account_id, reference) where status <> 'closed' and reference is not null;
