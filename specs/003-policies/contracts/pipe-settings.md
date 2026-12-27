# Contract: pipe settings, compliance notes, flags and refusals (003)

*The Pipe object's wire shape is pinned in
[`specs/004-api-and-developer-surface/contracts/mvp-surface.md`](../../004-api-and-developer-surface/contracts/mvp-surface.md)
("Pipe"); this file fixes what each setting may hold, its default, the note it generates and the flag
it needs. Source: doc 08 §2, doc 11 §1–§1.1, doc 07. Types live in
`crates/contracts/pipe/src/`; note texts in `crates/contracts/pipe/notes/catalogue.v1.toml`.*

## 1. Settings

| Setting | Values | Default | Allowed on direct shapes | Note keyed by | Flag it adds |
|---|---|---|---|---|---|
| `holding_level` | `party` · `platform` · `own` | `party` | `party` only | value | `platform` → `HOLDING=platform`; `own` → `HOLDING=own` (`OWN_ACCOUNTS`) |
| `funding_shape` | `stripe_direct` · `polar_usage` · `fake_direct` (direct) · `stripe_cash_balance` · `stripe_card_reserve` · `stripe_connected_payer_debit` · `moov_wallet` · `arrears_destination_charge` · `platform_prepay` · `own_account` · `digital_dollar` · `fake_balance` (balance) · plugin-registered | the account's default pipe (`stripe_direct`, or `fake_direct` without `rail-stripe`) | — | value | every balance shape → `BALANCE_PIPES`; `platform_prepay` → also `PREPAY_TO_EVER`; `digital_dollar` custody → `DIGITAL_DOLLAR_CUSTODY` |
| `funding_rail`, `payout_rail` | rail ids registered by plugins (`stripe`, `polar`, `fake`, …) | the shape's | the shape's rail | — | — |
| `funding_modes[]` | ⊆ `reserve · charge · prefund · arrears · manual` | the shape's (`stripe_direct`: `[reserve, charge]`) | `reserve`, `charge` | each value | — |
| `rail_cost_payer` | `payee` · `payer` · `platform` | `payee` | all three | value (`payer` → the surcharge-rules note: credit only, state-gated, 30-day acquirer notice) | — |
| `payout_control` | `rail_schedule` · `ever_triggered` | `rail_schedule` | `rail_schedule` only (a platform cannot create payouts on a Standard account) | value (`ever_triggered` → *"Ever directs release from your account"*) | `ever_triggered` → `EVER_TRIGGERED_PAYOUTS` |
| `fx_point` | `transfer` · `payout` | `transfer` | ignored (FX is the payee's own provider matter) | value | `payout` → `HOLDING=platform` |
| `release_policy` | `tiered_at_risk` · `finality_wait` | `tiered_at_risk` | ignored (nothing is released by Ever) | value | — |
| `cooling_hours` | `{t0, t1, t2}` hours | `{72, 48, 24}` | refused | — | requires `ever_triggered` |
| `free_payout_schedule` | ISO duration | `P1W` | refused | — | requires `ever_triggered` |
| `currency` | ISO 4217 on the allow-list | `USD` | `USD` | — | — |

The **hosted default pipe**: `{holding_level: party, funding_shape: stripe_direct,
funding_rail: stripe, payout_rail: stripe, funding_modes: [reserve, charge], rail_cost_payer: payee,
payout_control: rail_schedule, fx_point: transfer, flags_required: []}`, USD. The default **balance**
pipe when `BALANCE_PIPES` is on: `stripe_cash_balance` + `rail_schedule` + `tiered_at_risk` + weekly
free payouts (spec 003 FR-029).

## 2. The notes catalogue

```toml
# crates/contracts/pipe/notes/catalogue.v1.toml  — version bumps re-render every pipe (notes job)
version = 1

[[note]]
id = "shape.stripe_direct.payee"
setting = "funding_shape"
value = "stripe_direct"
audience = "payee"
source = "design compliance assessment, 2026-10-31"
text = "You are the merchant. Payments for your time are charged to your client's saved card or bank account through your own Stripe account; Stripe pays you on your own payout schedule and files any 1099-K. Your client's bank can reverse a charge under card and bank-debit rules, and reversals come out of your Stripe balance, as for any business that accepts payments. Ever Pay never holds your money; it bills on your behalf and takes a per-second fee from each charge."

[[note]]
id = "shape.stripe_direct.payer"
setting = "funding_shape"
value = "stripe_direct"
audience = "payer"
source = "design compliance assessment, 2026-10-31"
text = "You are authorising [payee] to charge your saved card or bank account for the time worked at the agreed rate, in blocks of up to [N] hours; the first block is authorised in advance and only the time worked is captured. Your bank statement will show the payee's name. Pause or close the flow at any time to stop further charges. This authorisation extends to the payees you connect on Ever Pay."
```
Keys every catalogue version must cover (a test fails on a missing key): every value of every setting
in §1 that is allowed on some shape; the `polar_usage` note (as spec 013 quotes it);
each balance shape's row of doc 11 §1 ("who holds what"); `funding_modes.charge` (the 60-day ACH return
note); `funding_modes.reserve` (block authorization, one per block); `fake_*` (*"Test rail: no money
moves"*). `[payee]` and `[N]` are filled at render time from the pipe and the payer's policy.

`compliance_notes[]` on the Pipe object: `{setting, value, note_id, text, flags_required}` — one per
setting (spec 003 US1 AS-1).

## 3. Deployment flags (`EVER_PAY_…`, all off by default; doc 11 §1.1)

`HOLDING` (`party` · `platform` · `own`) · `BALANCE_PIPES` · `EVER_TRIGGERED_PAYOUTS` · `PREPAY_TO_EVER`
· `PAYEE_RESERVES` · `CLIFFS_PENDING` · `EVALUATOR_RELEASE` · `ESCROW` · `WITHHOLD_FILER` · `W2_PAYROLL`
· `OWN_ACCOUNTS` (= `HOLDING=own`) · `DIGITAL_DOLLAR_CUSTODY`. There is **no** advance flag. Each flag
that is on prints its holder at boot; every pipe prints its notes and checks its `flags_required` at
boot; an account's `flags` may only narrow the deployment's; no entitlement can turn a flag on.

## 4. Refusals this feature introduces (RFC 9457 slugs; spec 004 adds them to the error catalogue)

| Status | Slug | When | Carries |
|---|---|---|---|
| 409 | `pipe_requires_flag` | a flow names a pipe whose `flags_required` has a flag that is off | `flag`, the note |
| 422 | `pipe_setting_invalid` | a value not allowed on the shape (e.g. `ever_triggered` on `stripe_direct`; `cooling_hours` on `rail_schedule`) | `param`, the allowed values |
| 422 | `payout_policy_needs_ever_triggered` | `every: PT12H`, `at`, `min_amount`, holds or cliffs on a `rail_schedule` pipe | the reason "needs `ever_triggered`" |
| 422 | `funding_policy_invalid` | arithmetic that cannot work: a block below 1 h or the fee floor, above the authorization horizon (P7D vs 4 d 18 h), a card cadence below one block, `runway_min` under twice the replenishment rail's settlement time | the arithmetic, in words and numbers |
| 422 | `funding_mode_not_allowed` | a payer policy whose mode is not in the pipe's `funding_modes[]` | the pipe's modes |
| 409 | `payouts_are_the_payees_own` | a payout request on a `rail_schedule` direct pipe | the payee's provider dashboard link |
| 409 | `payout_exceeds_available` | a `ever_triggered` payout above `available` | `available`, `unsettled`, `pending`, `owed` |
| 409 | `risk_refused` | a `risk-basic` gate refuses (a party's state explains it — doc 08 §1's status rule) | the gate and its reason |
| 403 | `confirmation_required` | a `risk-basic` gate asks for a human's confirmation (the approval flow of spec 004) | `confirmation_url`, `approval` |
