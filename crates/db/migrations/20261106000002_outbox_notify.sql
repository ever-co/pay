-- SPDX-License-Identifier: Apache-2.0
-- Committed outbox rows reach every node's realtime hub: NOTIFY is delivered at commit, in commit
-- order, so nothing reaches a client before its fact is committed (constitution V).
create function ever_pay_outbox_notify() returns trigger language plpgsql as $$
begin
  perform pg_notify('ever_pay_outbox', new.id::text);
  return new;
end $$;
create trigger ever_pay_outbox_notify after insert on ever_pay_outbox for each row execute function ever_pay_outbox_notify();

-- Thin events by default; an endpoint may opt into the object snapshot (constitution VII).
alter table ever_pay_webhook_endpoint add column include_snapshot boolean not null default false;
