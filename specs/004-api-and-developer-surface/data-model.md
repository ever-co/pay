# Data Model: 004 — API, events, live stream, test clocks, mandates

*Data model for [plan.md](plan.md). Source: `docs/14-data-model.md` §1 (tenancy and authority), §7
(outbox, jobs, events, webhooks), §8 (test clocks); the wire shapes are
[contracts/mvp-surface.md](contracts/mvp-surface.md) and are not repeated here. Integer widths follow
the build rule of `specs/001-foundations/data-model.md` (money `bigint` minor, rate numerators
`bigint`). Engine, pipe and money-movement tables are specs 002, 003 and 005.*

## 1. Tenancy and authority (`crates/auth`, `crates/action`; tables in `crates/db/migrations/<ts>_api.sql`)

### `ever_pay_account`
| Column | Type | Rule |
|---|---|---|
| `id` | `uuid` PK | `acct_` |
| `name` | `text` | |
| `mode` | `text` | `test` \| `live`; a key or session sees exactly one mode |
| `live_twin` | `uuid` | the live account a test account belongs to; `POST /auth/switch` moves a session across the pair |
| `default_api_version` | `date` | `2026-10-31` for accounts created in the MVP (doc 08 §1's example version) |
| `platform` | `boolean` | platform accounts (later); `false` in the MVP |
| `holding_level` | `text` | may only narrow the deployment's `EVER_PAY_HOLDING` (`party < platform < own`) |
| `flags` | `jsonb` | per-account view of deployment flags, never wider than the deployment's |
| `default_pipe_id` | `uuid` | every account has one (`stripe_direct` on hosted Stripe; the fake direct pipe in test without Stripe) |

### `ever_pay_api_key`
`id` (`key_`) · `account_id` · `kind` (`publishable·restricted·secret`) · `agent boolean` ·
`mandate_id` (agent keys are bound to a mandate) · `scopes text[]` · `prefix`, `last4`, `hash bytea`
(SHA-256 of the full key; the key is shown once) · `version_pin date` · `last_used_at` ·
`revoked_at` · `created_at`.
Rules: a test key resolves only test objects (`404` otherwise); `agent = true` requires
`kind = restricted` and a `mandate_id`; `roll` creates a new key and sets the old one's
`revoked_at = now + grace` (grace default 24 h, doc 12 §2 "rotation with a grace period").
State: *active* → *rolling* (grace) → *revoked*; `DELETE` → *revoked* at once.

### `ever_pay_mandate`
`id` (`mnd_`) · `account_id` · `payer_id` · `grantee_account_id` | `grantee_key_id` ·
`allowed_payees uuid[]` (null = any) · `max_rate_num bigint`, `max_rate_den bigint`, `currency` ·
`max_per_interval_minor bigint`, `interval text` (ISO-8601 fixed span; `P1M`/`P1Y` refused) ·
`max_flow_total_minor` · `confirm_above_minor` · `anchor_at` (the start of interval counting —
`created_at` unless given) · `expires_at` · `revoked_at` · `created_at`.
State: *active* → *expired* (`expires_at` passed) | *revoked* (immediate; actions in flight under it
are refused at their next authorization).

### `ever_pay_approval` (one object, one expiry)
`id` (`apr_`) · `account_id` · `mandate_id` · `action` · `object_type`, `object_id` ·
`amount_minor`, `currency` · `requested_by jsonb` · `approved_by jsonb`, `approved_at` ·
`token_hash bytea` (the `approval_token` the caller retries with, stored hashed) · `expires_at` ·
`used_at` · `created_at`.
State: *requested* → *approved* → *used* (exactly once) | *expired*.

### `ever_pay_entitlement`
As doc 14 §1 (`rail_limits·cadence_limits·support`); narrows only; never enables a holding level or a
flag. The MVP creates none (fee billing is later); the table exists so `GET …/state` has a
stable shape.

### `ever_pay_audit` (append-only, the ledger's triggers)
`id` · `account_id` · `actor jsonb` (key id / user id / agent key + mandate) · `action` ·
`object_type`, `object_id` · `decision` (`allowed·refused·confirmation_required·approved`) ·
`detail jsonb` (the view the decision was made on) · `at`.

## 2. Requests (`crates/action`, `crates/api`)

### `ever_pay_idempotency`
`account_id` · `key text` (≤ 255) · `request_hash bytea` (method + path + canonical body) ·
`status int` · `body jsonb` · `created_at`; `primary key (account_id, key)`; rows older than 24 h are
deleted by a job. Same key + same hash → the stored response (including a stored 5xx); same key +
different hash → `409 idempotency_key_reused` (standing test 5).

### `ever_pay_request_log`
`id` · `account_id` · `key_id` | `user_id` · `method` · `path` · `status` · `idempotency_key` ·
`duration_ms` · `error_slug` · `at`; 30-day retention; feeds spec 006 US3's request log. Bodies are
not stored.

## 3. Events, webhooks, live (`crates/plugins/webhooks`, `crates/realtime`)

### `ever_pay_event`
`id` (`evt_`) · `account_id` · `type` (an `EventType` wire name) · `livemode` · `related_type`,
`related_id` · `reason jsonb` (`{type, request{id, idempotency_key}}`) · `api_version date` ·
`snapshot jsonb` (the object as rendered after the change; served only to snapshot endpoints) ·
`created_at`. Written from the outbox row in the same transaction as the fact (001 US4). Listable and
replayable for 30 days.

### `p_webhooks.webhook_endpoint` (plugin schema — doc 14 header convention)
`id` (`we_`) · `account_id` · `url` · `enabled_events text[]` (empty = all) · `version date` ·
`snapshot boolean` (thin by default) · `secret_enc bytea`, `previous_secret_enc bytea`,
`previous_until` (24 h dual-key window) · `status` · `consecutive_failures` · `disabled_at`.
Secrets are AEAD-encrypted with the deployment key (`EVER_PAY_ENCRYPTION_KEY` on self-host; OpenBao
transit on Ever's hosted service); never hashed, never logged; `whsec_…` returned once at creation and at
rotation.
State: *enabled* → *failing* (a delivery exhausted its ladder) → *disabled* (72 h of failures, a
notice sent) → *enabled* (re-enabled by the account owner).

### `p_webhooks.webhook_delivery`
`id` · `endpoint_id` · `event_id` · `attempt int` · `status int` (HTTP; null on timeout) · `at` ·
`next_at` · `response_excerpt` (≤ 1 KB). A 2xx after 10 s is a failure (spec edge case).

### Live topics (no table; `crates/realtime`)
Topics `flow:{id}`, `payee:{id}`, `payer:{id}`, `account`; messages `sync` (the Sync object of
`mvp-surface.md`) and `event` (the thin event after `PublicProjection`). `id:` is the outbox topic
`seq`; `Last-Event-ID` replays from the outbox. The allow-list maps each `EventType` to the fields it
may carry; anything else is dropped (deny by default).

## 4. Test mode (`crates/worker`, `crates/action`)

### `ever_pay_test_clock`
`id` (`tc_`) · `account_id` (a test account only) · `frozen_ns bigint` · `status`
(`ready·advancing·deleted`) · `created_at`.
Rules: objects created with `test_clock: tc_…` read `now` from it; their jobs carry
`job.test_clock_id`; `advance {to}` requires `to > frozen_ns` and `to − frozen_ns ≤ 90 days`; at most
50 flows per clock; `DELETE` deletes the clock's objects (doc 08 §6).
State: *ready* → *advancing* (jobs run in `run_at` order up to `to`; webhooks fire) → *ready*.

## 5. Identity and hosted sessions (tables doc 14 does not have)

| Table | Columns | Rule |
|---|---|---|
| `ever_pay_user` | `id`, `ever_id_subject` (OIDC `sub`), `email`, `name`, `created_at` | created on first Rauthy sign-in |
| `ever_pay_membership` | `user_id`, `account_id`, `role` (`owner·admin·developer·viewer`), `created_at` | first sign-in creates the user's test + live twin accounts with `owner` |
| `ever_pay_web_session` | `id_hash bytea`, `user_id`, `account_id`, `csrf_hash`, `expires_at`, `step_up_at` | the `ever_pay_session` cookie carries the id; step-up before connect/disconnect, payment-method change, pipe change, secret reveal (doc 12 §2) |
| `ever_pay_hosted_session` | `id` (`cs_`), `account_id`, `kind` (`connect·save_method`), `party_id`, `rail`, `status` (`open·complete·expired`), `return_url`, `provider_state jsonb` (OAuth `state`, SetupIntent id), `mandate_text`, `expires_at` | the `cs_` id is the bearer token of the public `GET /v1/sessions/{cs}`; expiry 30 min |
| `ever_pay_portal_session` | `token_hash`, `account_id`, `party_kind` (`payee·payer`), `party_id`, `client_secret_hash`, `topics text[]`, `expires_at` | `POST …/portal_sessions` returns `{url, expires_at, client_secret}`; 1-hour expiry |

## 6. Actor and authorization (in memory)

```text
Actor = Key { key_id, kind, scopes, mandate? } | Session { user_id, account_id, role }
      | Portal { party_kind, party_id } | System { job }        // worker and rail handlers
authorize(actor, action) = mode check → scope check → mandate check (rate, interval, total,
                           allowed payees, confirmation threshold) → object ownership → audit row
```
