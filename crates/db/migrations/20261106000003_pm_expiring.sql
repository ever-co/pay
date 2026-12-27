-- SPDX-License-Identifier: Apache-2.0
-- A card about to expire is announced once, 30 days ahead (spec 005 US2.3).
alter table ever_pay_payment_method add column expiring_notified_at timestamptz;
