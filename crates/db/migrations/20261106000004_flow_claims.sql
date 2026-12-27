-- SPDX-License-Identifier: Apache-2.0
-- One settle and one authorization per flow at a time (block_end jobs, a rate rotation, a close and
-- concurrent resumes can race). A claim older than its limit is stale and may be taken over; the
-- rail calls behind it are idempotent on their keys, so a takeover replays rather than repeats.
alter table ever_pay_flow add column settling_at timestamptz;
alter table ever_pay_flow add column authorizing_at timestamptz;
