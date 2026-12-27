---
title: Test clocks
description: Freeze time, attach payers to it, and advance — every block, capture, checkpoint and webhook that would have happened, happens. Plus simulations.
---

# Test clocks

Flows are about time, so test mode lets you control the clock: a month of a flow runs in seconds.

```bash
# 1. a clock frozen at a time
curl "$EVER_PAY_URL/v1/test_clocks" -H "Authorization: Bearer $EVER_PAY_KEY" \
  -H "Content-Type: application/json" -d '{"frozen_time":"2026-11-02T10:00:00Z","name":"slot"}'
# → {"id":"tc_…","frozen_time":"2026-11-02T10:00:00.000000000Z","status":"ready"}

# 2. payers live on it: everything their flows do uses the clock's time
curl "$EVER_PAY_URL/v1/payers" … -d '{"name":"Buyer","test_clock":"tc_…"}'

# 3. advance: runs every job that falls due and fires every webhook that would have fired
curl -X POST "$EVER_PAY_URL/v1/test_clocks/tc_…/advance" … -d '{"to":"2026-11-02T11:30:00Z"}'
# → {"frozen_time":"2026-11-02T11:30:00.000000000Z","jobs_run":1,"pending_jobs":2, …}
```

- Forward only. Flows of a payer on a clock accrue on the clock's time: open a flow that
  `starts_at` 11:00, advance to 11:30, and it reads `active` with half an hour accrued.
- `DELETE /v1/test_clocks/{id}` deletes the clock.
- The CLI: `pay clock create --frozen-time 2026-11-02T10:00:00Z`, then
  `pay clock advance tc_… --to 2026-11-02T11:30:00Z`; `pay trigger flow.cap`
  runs a capped flow to its cap on a fresh clock.

## A worked example

A one-hour slot at $120/h with a cap of $120, from 11:00 to 12:00, a $12/h application fee and a
$6/h surcharge, on a clock frozen at 10:00 (the Ever Now contract tests do exactly this):

| Step | Clock | Flow |
|---|---|---|
| open | 10:00 | `scheduled` |
| advance to 11:30 | 11:30 | `active`, accrued `60.00` |
| close | 11:30 | `closed`; one capture of `63.00` (60.00 of time + 3.00 surcharge); the checkpoint books application `6.00` and surcharge `3.00` |
| refund the capture | 11:30 | refund `63.00`, `succeeded` |

## Simulations

The outside world, on demand, in test mode:

| Route | Effect |
|---|---|
| `POST /v1/simulations/charges/{id}/succeed` · `/fail` · `/dispute` | the charge's outcome; `fail` pauses the flows it funds (`charge_failed`); `dispute` opens a dispute |
| `POST /v1/simulations/reservations/{id}/decline_next_capture` | the next capture on that authorization is declined |

The fake rail's scripted cards (save one with `POST /v1/sessions/{cs}/complete`) are listed in the
[Quickstart](./quickstart.md#next).
