# 05 — The ledger and the money model

> Every movement of money in Ever Pay is a balanced, append-only, hash-chained **ledger entry**.
> Balances are sums over postings; every cache of them is verified by `verify-ledger`. The design
> follows Ever Now's `ever-now-ledger`, extended for a payer balance, finality and sharding.

---

## 1. Guarantees, and who enforces them

| Guarantee | Enforced by |
|---|---|
| Append-only — no `UPDATE`, no `DELETE` on entries or postings | Postgres triggers that raise |
| Postings of an entry sum to zero | Deferred constraint trigger, checked at commit |
| One currency per entry | Deferred constraint trigger |
| History cannot be silently altered | Per-shard SHA-256 hash chain; `ever-pay-server verify-ledger` recomputes it |
| A mistake is corrected by a compensating entry, never an edit | There is no API for anything else |
| A domain change, its ledger entry and its outbox event commit together | One transaction; the engine refuses a connection it did not open |

Why the database and not the code: the code that writes to a ledger gets written many times by many
hands (rails, policies, plugins), and a rule that lives only in code is a rule that eventually gets
missed. The hash chain is **detection** for alterations made around the triggers — a DBA with
`ALTER TABLE … DISABLE TRIGGER` — not prevention.

---

## 1.1 Pipes and holding levels in the ledger

The chart of accounts (§3) is one chart; which rows a flow uses depends on its **pipe** (doc 02
§7.4). Pipes fall into two classes, and the ledger treats them differently:

**Direct pipes** (`stripe_direct` — the MVP — and `polar_usage`). The payee is the merchant at the
holder; each settlement window is one charge from the payer's saved method straight into the payee's
own account. **Ever holds nothing**, so the ledger holds no customer liability: it records the
**accrual** (what has run and what has been charged, so the two parties and the statements agree to
the second), **mirrors the rail's events** (charges, the payee's own balance and payouts as the
holder reports them — memo accounts, posted only from rail events) and books **Ever's own fee
revenue**, which is the only real money in these rows (the application fee lands in Ever's platform
balance). There is no `payer:final`, no `pending`/`available` of Ever's own, no loss reserve: the
holder's merchant rules govern the payee's balance, and disputes are the payee's as merchant of
record, with evidence Ever supplies.

**Balance pipes** (every prefunding pipe — `stripe_cash_balance`, `stripe_connected_payer_debit`,
`moov_wallet`, `arrears_destination_charge` — and the Level 1/2 pipes; later). The payer has a
balance Ever books against, and the full liability model below applies: the payer's `final` and
`provisional` money, the payee's `unsettled` → `available` / `pending` states, the two release states
`final` and `released_at_risk`, the loss reserve. Which asset backs each liability is the holding
level:

| | **Level 0 — party-held** (default) | **Level 1 — platform-held** (flag) | **Level 2 — own accounts** |
|---|---|---|---|
| `payer:P:*` is backed by | the payer's **own** balance at the holder (`rail:R:cash_balance:P`, their customer cash balance on Ever's Stripe account, or their own connected account / Moov wallet — mirrored, never Ever's) or an open card reservation in the hold table | the same, or `rail:R:funds` when the payer prepaid **Ever** (`prepay_to_ever` flag) | Ever's safeguarded account |
| `payee:E:unsettled` is backed by | the payer's balance above, until the window's settlement transfer runs | — (checkpoint credits `available`/`pending` directly against `rail:R:funds`) | Ever's safeguarded account |
| `payee:E:available/pending` is backed by | `rail:R:connected:E` — the payee's **own** position, credited at the **settlement** clock; released by the holder's own schedule (`rail_schedule`) or by Ever's `payout-schedule` plugin (`ever_triggered`) per the pipe's `payout_control` | `rail:R:funds` — **Ever's** balance at the holder; the payee credit happens at the **payout** clock | Ever's safeguarded account |
| What Ever holds | its own fee, and the minutes of transit between a draw/capture and the transfers it funds inside one window; integrators' application fees only until the same window's transfer to their own connected account | everything checkpointed and not yet paid out, plus any prepayment made to Ever | everything, as a licensed institution |
| Reconciliation position | `Σ rail:R:funds` ≈ fee revenue not yet withdrawn + in-window transit; `rail:R:connected:E` == each connected balance; `rail:R:cash_balance:P` == each cash balance | `Σ rail:R:funds == holder's reported platform balance` | bank statements |

The never-advance property (§4 property 1) holds identically in every pipe and at every level:
`available` is credited only from money the payer has already paid or committed — from
`payer:P:final` as `final`, from `payer:P:provisional` under the pipe's release policy as
`released_at_risk`, or, in a direct pipe, as the mirror of a charge the holder reports succeeded.
"Advance" is therefore **not a flag**: an operator who is licensed to lend can only do it by
*becoming a payer* — funding the real payer's balance from its own account through a plugin — which
leaves the ledger's invariant untouched.

## 2. Money types

| Where | Type | Rule |
|---|---|---|
| Ledger, API amounts, rails | `Money { minor: i64, currency }` | Checked arithmetic; no float constructor; `checked_cmp` across currencies |
| Accrual, fees in flight | `Accrued(i128)` nanominor | Doc 04 §3 |
| Percentages (fee bps, FX) | `rust_decimal::Decimal` as an intermediate only | Returns to `i64` through one named rounding step |
| `f64` | — | **Never touches money.** `clippy::disallowed-types` bans it in the money crates |

`Currency` is an **ISO 4217 code** with an **exponent table** (`USD` 2, `EUR` 2, `GBP` 2, `JPY` 0,
`KWD` 3, …) and an **allow-list** (`USD` only; `EUR`, `GBP` not yet). The API refuses a
code outside the allow-list; the rounding and FX tests run against the full exponent table on the
fake rail (JPY, KWD) so the three-decimal case is covered before a rail that pays it out exists. An
unknown stored code is a row the build refuses to interpret, never a default.

---

## 3. Chart of accounts

Account keys are strings; the ledger never joins to a plugin's table. Kind says what the sign means
(postings are signed: **debit positive, credit negative**; `balance()` sums them). Asset and expense
accounts are debit-normal (a positive sum is money held or spent); liability and revenue accounts are
credit-normal (a negative sum is money owed or earned; the API shows the absolute value). **Memo**
accounts record facts the ledger does not hold money for (accrual not yet charged, a payee's own
balance at the holder); they balance among themselves and never against a real account.

| Key | Kind | Pipe class | Meaning |
|---|---|---|---|
| `due:{payer}:{payee}` | asset (memo) | direct | Seconds checkpointed for this pair and not yet charged — what the next charge will be |
| `earned:{payee}` | liability (memo) | direct | What the payee has earned through Ever, charged or not — the accrual record behind statements |
| `mirror:{rail}:{payee}` | asset (memo) | direct | The payee's **own** balance at the holder, as the holder reports it (Balance API, payout events); posted only from rail events |
| `fees:ever:receivable` | asset | both | Ever's fee earned at checkpoint and not yet collected (collected by the next charge in a direct pipe; by the window's draw in a balance pipe) |
| `rail:{rail}:funds` | asset | both | Money the holder holds **for Ever** on that rail (Stripe platform balance): Ever's fee revenue and, in balance pipes, minutes of in-window transit |
| `rail:{rail}:cash_balance:{payer}` | asset | balance, Level 0 | The payer's **own** prefunded balance at the holder (a customer cash balance on Ever's Stripe account, their own connected account or Moov wallet), mirrored; never Ever's |
| `rail:{rail}:connected:{payee}` | asset | balance, Level 0 | Money already moved to the payee's **own** position at the holder (a connected-account balance), not yet paid out |
| `payer:{payer}:final` | liability | balance | Funded, unspent, **irreversible** payer money |
| `payer:{payer}:provisional` | liability | balance | Funded, unspent payer money still inside a reversal window |
| `payer:{payer}:owes` | asset (memo) | balance | Arrears accrual the payer has not yet funded; the memo pair of `payee:owed` |
| `payee:{payee}:unsettled` | liability | balance, Level 0 | Checkpointed money the settlement window has not yet moved into the payee's own account — shown as **"arriving"**; payouts never draw it |
| `payee:{payee}:available:final` | liability | balance | Earned, booked, settled into the payee's own account, **final** — withdrawable |
| `payee:{payee}:available:at_risk` | liability | balance | Earned, booked, settled, released before finality under the pipe's release policy — withdrawable; **`released_at_risk`**; never clawed back from the payee. The API's `available` is the sum of the two |
| `payee:{payee}:pending` | liability | balance | Earned, booked, settled, waiting for the funding behind it to become final (or for a cliff) |
| `payee:{payee}:owed` | liability (memo) | balance | Arrears accrual the payer has not funded — **never withdrawable, never part of "balance"** |
| `payee:{payee}:in_transit` | liability | balance | A payout committed by Ever (`ever_triggered`) and not yet confirmed by the rail |
| `relay:{account}:balance` | liability | balance | A relay's inflow, which funds its outflow; the engine refuses an outflow that would exceed it |
| `fees:ever` | revenue | both | Ever Pay's earned fee (a per-second amount per flow; doc 02 §2) |
| `fees:app:{account}` | liability | both | Application fee owed to a platform account, transferred to its own connected account every window |
| `rail_costs:{rail}` | expense | both | Rail fees Ever Pay itself paid (never the payee's processing fee in a direct pipe, which is the payee's) |
| `refunds:pending:{payer}` | liability | balance | Refund committed, not yet confirmed |
| `disputes:receivable:{payer}` | asset | balance | Money a dispute pulled back from the rail, being recovered |
| `reserve:losses` | liability (appropriation) | balance | The **loss reserve**: set aside from fee revenue, sized on the volume released at risk; absorbs disputes on money already released to a payee |
| `losses:reserve_expense` | expense | balance | The set-aside into `reserve:losses` |
| `losses:disputes` | expense | balance | Dispute money not recovered and not covered by the reserve |
| `fx:{from}-{to}:out` (from-currency) · `fx:{from}-{to}:in` (to-currency) | clearing | balance | The two halves of a currency conversion — on the **settlement transfer** at Level 0, at **payout** at Level 1 — joined by a `conversion_id`; each entry stays single-currency |
| `fx:{from}-{to}:rounding` · `fx:{from}-{to}:variance` (to-currency) | per case · revenue/expense | balance | Half-even residue below one minor unit; rail-reported minus quote-implied within one minor unit |
| `fx:gain_loss:realized` (functional currency) | P&L | balance | Month-end revaluation of open clearing legs and of any foreign-currency balance Ever holds (payee-currency flows, treasury) |
| `fees:ever:fx` (to-currency) | revenue | balance | Ever Pay's own FX fee if it ever takes one — zero, the rail's rate passed through |
| `withholding:{jurisdiction}:{filer}` | liability | both | Tax withheld from a payee's share on the filer's behalf (US backup withholding 24%, state rates) by the rail's settlement split; swept to the tax authority on the filer's deposit calendar (Form 945); the filer may be Ever or the payer |
| `adjustments:{reason}` | per case | both | Operator corrections, always paired and explained |

Card authorizations are not postings: they live in the **hold table** (`ledger_hold`, doc 14) with
states `pending` → `posted` | `voided`, keyed by reservation, and only a capture posts.

---

## 4. Mappings — every command, debit and credit

**Sign convention for this table.** Every row is one balanced entry: the debits equal the credits in
one currency. Money *entering* a liability (a payee's `available` growing, a payer's `final` being
funded) is a **credit** to it; money *leaving* a liability is a **debit**. Money *arriving* in an
asset (the connected account, Ever's platform balance) is a **debit**; money *leaving* an asset is a
**credit**. Revenue is credited when earned; expenses are debited when incurred. Every row carries a
worked example; the running example is the **$120/h flow, 14 min 32 s = $29.06 gross**, Ever's
fee 0.5% of the rate ($0.60/h), **payee $28.91 · Ever $0.15** (the Ever fee leg is the rounding plug,
§9); with a 1% platform fee the split is **$28.62 · $0.29 · $0.15**. A full hourly block at $120/h is
$120.00 gross, $119.40 payee, $0.60 Ever. Row names in bold are the ones doc 15's standing test 3
cites.

### 4.1 Direct pipes (`stripe_direct`, `polar_usage`)

| Command | Debit | Credit | Trigger | Example |
|---|---|---|---|---|
| **Checkpoint** (gross `G`, Ever fee `c`, platform fee `a`) | `due:P:E` by `G` | `earned:E` by `G − c − a`; `fees:ever:receivable` by `c`; `fees:app:A` by `a` | engine | $29.06 → `due` +29.06; `earned` 28.91; `fees:ever:receivable` 0.15 |
| **Reserve authorized** (card block) | hold `pending` for the block amount — no postings | — | funding policy, rail returns the authorization and its expiry | hold $120.00, expires in 4 d 18 h (Visa) |
| **Charge captured / succeeded** (card capture of what accrued, or the window's bank debit) — the rail reports `G` taken, of which `c + a` is the application fee to Ever's platform balance and `G − c − a − s` reaches the payee's own balance after the holder's processing fee `s` | `mirror:R:E` by `G − c − a − s`; `rail:R:funds` by `c + a`; `rail_costs:R:payee` *(memo)* by `s` | `due:P:E` by `G`; hold `posted` by `G`, remainder `voided` | rail event (`payment_intent.succeeded` on the payee's account) | capture $29.06 of the $120 hold: `mirror` +27.77 (after Stripe's 2.9% + $0.30 = $1.14, borne by the payee as merchant); `rail:stripe:funds` +0.15; `due` −29.06; hold posted 29.06, voided 90.94 |
| … **fee collected** in the same entry | `fees:ever:receivable` → cleared: debit `rail:R:funds` is above; credit `fees:ever:receivable` by `c` | `fees:ever` by `c` | same event | `fees:ever:receivable` −0.15; `fees:ever` +0.15 revenue |
| **Partial capture** (accrued < authorized, the normal case) | as *Charge captured* for the captured amount | hold `posted` for the captured part, `voided` for the rest | rail event | authorize $120, capture $29.06, void $90.94 |
| **Capture failed** (issuer refuses the capture of an authorized block) | no money moves; `due:P:E` stays; the flow pauses at once; a `funding` row `failed`; a reconciliation case opens | — | rail event | hold $120 → `voided` with reason; `due` keeps 29.06 as *owed to the payee by the payer* and the statement says so |
| **Bank debit returned** (ACH return within 60 days) | `due:P:E` by `G` *(re-opened)*; `fees:ever` by `c` *(fee reversed)* | `mirror:R:E` by `G − c − a − s`; `rail:R:funds` by `c + a` | rail event | a $960 daily debit returned: `mirror` −931.46; Ever's fee $4.80 reversed; the flow pauses; the payee's account at the holder shows the return under the holder's rules |
| **Payee's payout mirrored** (the holder's own schedule or the payee's instant payout) | `mirror:R:E:paid_out` *(memo)* by the payout | `mirror:R:E` by the payout | rail event (`payout.paid` on the payee's account) | the payee's weekly $1,389 Stripe payout: `mirror` −1,389.00 |
| **Dispute on the payee's account** (the payee is merchant of record) | `mirror:R:E` by `D` *(the holder debits the payee's balance)* | `mirror:R:E:disputed` *(memo)* by `D` | rail event | $29.06 disputed: the payee's own balance falls by $29.06 + the holder's $15 dispute fee; Ever supplies the evidence; Ever's $0.15 application fee is refunded to the payee's balance by the rail (`application_fee.refunded`) and `fees:ever` reversed |
| **Integrator fee transfer** (each window, the platform's share of the application fee) | `fees:app:A` by `a` | `rail:R:funds` by `a` | settlement job, rail confirms the transfer to the integrator's own connected account | Ever Now's fee on a slot: `fees:app:evernow` −2.90; `rail:stripe:funds` −2.90 |

### 4.2 Balance pipes (later)

| Command | Debit | Credit | Trigger | Example |
|---|---|---|---|---|
| **Funding initiated** (charge or deposit instruction) | no posting — a `funding` row with status `pending`; a card authorization goes to the hold table | — | policy / API | `fnd_…` pending $1,000 |
| **Funding succeeded**, reversible rail (ACH credit within 5 banking days, bank debit) — Level 0 | `rail:R:cash_balance:P` by `F` | `payer:P:provisional` by `F` | rail event | a $1,000 ACH credit lands in the payer's cash balance: `cash_balance` +1,000; `provisional` 1,000 |
| **Funding succeeded**, irreversible rail (instant transfer, digital dollars) — Level 0 | `rail:R:cash_balance:P` by `F` | `payer:P:final` by `F` | rail event | a $1,000 RTP push: `final` 1,000 |
| **Funding succeeded** — Level 1 (`prepay_to_ever`) | `rail:R:funds` by `F` | `payer:P:provisional` or `final` by `F` | rail event | as above, backed by Ever's balance |
| **Funding finalized** (reversal window ends) | `payer:P:provisional` by `F` | `payer:P:final` by `F` | scheduled at `final_at` | day 5: `provisional` −1,000; `final` +1,000 |
| **Rail cost on a funding** (where the rail nets it from Ever) | `rail_costs:R` by the cost | `rail:R:funds` by the cost | rail event | $5 cap on a $1,000 draw |
| **Checkpoint** (gross `G`, fees `c`, `a`) — draws final money first; Level 0 credits `unsettled` until the window's transfer | `payer:P:final` by `G_f`; `payer:P:provisional` by `G_p` | `payee:E:unsettled` by `G − c − a` *(tagged by funding, final or provisional)*; `fees:ever:receivable` by `c`; `fees:app:A` by `a` | engine | $29.06 from `final`: `final` −29.06; `unsettled` 28.91; `fees:ever:receivable` 0.15 |
| **Checkpoint into a pool** (k members, shares `s_i`, remainder to the designated member) | `payer:P:final` by `G` | `payee:M_i:unsettled` by `(G − c − a)·s_i` floored, remainder on the designated member; fee legs | engine | $100 into a 3-way pool 50/30/20: 50.00 / 30.00 / 19.50 after a $0.50 fee, remainder 0 |
| **Checkpoint into a relay** (inflow) | `payer:P:final` by `G` | `relay:A:balance` by `G − c − a`; fee legs | engine | an agency receives $120.00 → `relay:agency` 119.40 |
| **Relay outflow checkpoint** (the agency pays its worker; never ahead of the inflow) | `relay:A:balance` by `G'` | `payee:W:unsettled` by `G' − c' − a'`; fee legs | engine, second transaction behind the inflow frontier | $100 of the $119.40 flows on: `relay` −100.00; worker `unsettled` 99.50 |
| **Window draw** (settlement step 1, Level 0: the payer's balance → Ever's platform balance for minutes) | `rail:R:funds` by the window's gross | `rail:R:cash_balance:P` by the same | settlement job; rail confirms | one window, three payees: $360.00 drawn |
| **Window below `min_draw`** | no rail call; `unsettled` stays "arriving" and rolls into the next window; at flow close, bundled across the payer's flows; a residue below the rail minimum is absorbed by Ever (bounded, logged): debit `rail_costs:R:absorbed` by the residue | `payee:E:unsettled` → `available` by the residue, funded by Ever | settlement job | a $0.37 last window: Ever absorbs it; `rail_costs:stripe:absorbed` +0.37 |
| **Settled** (settlement step 2: the transfer lands in the payee's own account) | `payee:E:unsettled` by `N`; `rail:R:connected:E` by `N` | `payee:E:available:final` by `N_f`; `payee:E:pending` by `N_p` *(provisional funding behind it)*; `rail:R:funds` by `N` | rail confirms the transfer (`transfer.created`) | `unsettled` −28.91; `connected:E` +28.91; `available:final` 28.91; `rail:stripe:funds` −28.91 |
| … **fee collected** in the same window | `fees:ever:receivable` by `c` | `fees:ever` by `c` | settlement job | 0.15 revenue |
| **Settlement draw failed after checkpoint** | nothing moves; `unsettled` stays "arriving"; the payer's balance is retried next window; after N retries (default 3) the payer's flows pause | — | rail event | the payee sees *"$28.91 arriving"*, then *"paused — payer's balance could not be drawn"* |
| **Finality reached** (the provisional funding behind pending money finalized) | `payee:E:pending` by `N_p` | `payee:E:available:final` by `N_p` | scheduled at `final_at` | day 5: `pending` −28.91; `available:final` +28.91 |
| **Released at risk** (the pipe's `tiered_at_risk` policy releases card money before finality — 7 d / 2 d / on capture by payer tier, at the later of payer- and payee-tier instants) | `payee:E:pending` by `N_p` | `payee:E:available:at_risk` by `N_p` | scheduled at the tier instant | an established payer's card money, day 2: `pending` −119.40; `available:at_risk` +119.40 |
| **At-risk money becomes final** | `payee:E:available:at_risk` by `N` | `payee:E:available:final` by `N` | scheduled at the funding's `final_at` | day 120: at_risk −119.40; final +119.40 |
| **Loss-reserve set-aside** (sized on the volume released at risk; an appropriation of fee revenue, the cash stays in `rail:R:funds`) | `losses:reserve_expense` by `r` | `reserve:losses` by `r` | monthly job | 1% of $50,000 released at risk this month: 500.00 |
| **Checkpoint in arrears**, uncovered part `U` | `payer:P:owes` by `U` *(memo)* | `payee:E:owed` by `U` *(memo)* | engine | $29.06 unfunded: `owes` 29.06 / `owed` 29.06, shown to both parties |
| **Owed settled** (a final funding lands) | `payer:P:final` by `U`; `payee:E:owed` by `U` *(memo reversed)* | `payee:E:unsettled` by `U − c − a`; fee legs; `payer:P:owes` by `U` *(memo reversed)* | engine | `final` −29.06; `unsettled` 28.91; memo pair cleared |
| **Owed settled by a provisional funding** (a bank debit still in its window) | `payer:P:provisional` by `U`; memo reversed | `payee:E:unsettled` by `U − c − a` *(tagged provisional → lands as `pending`)*; fee legs | engine | as above, but the payee sees *"$28.91 pending until Fri"* after settlement |
| **Settlement transfer with conversion** (Level 0, `fx_point: transfer`): E1 in the from-currency | `payee:E:unsettled` (from) by `N` | `fx:{from}-{to}:out` (from) by `N` | settlement job, with the rail's locked quote stored on the transfer | $100.00 USD → `fx:USD-EUR:out` 100.00 |
| … E2 in the to-currency, same `conversion_id` | `fx:{from}-{to}:in` (to) by `N × rate` | `payee:E:available:final` (to) by `N × rate` | same transaction | quote 0.9210: `available` €92.10 |
| … E3 on the rail report | `fx:{from}-{to}:variance` ± against `rail:R:connected:E` when within one minor unit; otherwise a reconciliation case | | rail event | the rail reports €92.09: variance 0.01 |
| **Payout with conversion** (Level 1 only, `fx_point: payout`) | `payee:E:available:*` (from) → `fx:out`; `fx:in` (to) → `payee:E:in_transit` (to) | as E1/E2 above with `in_transit` as the to-currency leg | API / policy | — |
| **Payout initiated** (`ever_triggered` pipes; draws settled money only: `available:final` first, then `available:at_risk`) | `payee:E:available:final` by `A_f`; `payee:E:available:at_risk` by `A_r` | `payee:E:in_transit` by `A_f + A_r` | policy / API | weekly payout $1,389.00: `available:final` −1,389.00; `in_transit` 1,389.00 |
| **Payout paid** | `payee:E:in_transit` by `A` | `rail:R:connected:E` by `A` | rail event (`payout.paid`) | `in_transit` −1,389.00; `connected:E` −1,389.00 |
| **Payout failed** (returns to available) | `payee:E:in_transit` by `A` | `payee:E:available:final` by `A` | rail event (`payout.failed`) | `in_transit` −1,389.00; `available:final` +1,389.00 |
| **Payout reversed** (the destination bank returns a paid payout) | `rail:R:connected:E` by `A` | `payee:E:available:final` by `A` | rail event (`payout.reconciliation_completed` / return) | money is back in the payee's own account; `available` +1,389.00 |
| **Payout rail cost** (a daily standard payout's $0.25 + 0.25%, an instant payout's 1% — paid by the payee by default) | `payee:E:available:final` by the cost | `rail:R:connected:E` by the cost *(the rail nets it from the payee's own balance)* | rail event | $1,389 instant: cost $13.89; `available` −13.89 |
| **Payout rail cost absorbed by the platform** | `rail_costs:R` by the cost | `rail:R:funds` by the cost | rail event | the platform pays the $0.25 + 0.25% on a daily payout it made free |
| **Refund committed** (unspent payer balance back to the payer) | `payer:P:final` (or `provisional`) by `F` | `refunds:pending:P` by `F` | API / policy | $400 unspent: `final` −400; `refunds:pending` 400 |
| **Aged cash balance swept into Ever's balance** (the `stripe_cash_balance` pipe only: Stripe moves unreconciled funds to the platform balance at ~90 days) | `rail:R:funds` by `F`; `payer:P:final` by `F` | `rail:R:cash_balance:P` by `F`; `refunds:pending:P` by `F` | rail event | $60 of stale prefund swept: Ever now holds the payer's money as a liability; the return job refunds it; the dormancy tracker starts the unclaimed-property clock |
| **Refund confirmed** | `refunds:pending:P` by `F` | `rail:R:cash_balance:P` (Level 0) or `rail:R:funds` (Level 1) by `F` | rail event | the cash balance returns $400 to the payer's bank |
| **Refund failed** | `refunds:pending:P` by `F` | `payer:P:final` by `F` | rail event | `final` +400 |
| **Dispute opened** (the rail pulls `D` from Ever's platform balance) | `disputes:receivable:P` by `D` | `rail:R:funds` by `D` | rail event | $120 card dispute: `receivable` 120; `rail:stripe:funds` −120 |
| **Dispute recovered** from unspent or not-yet-released money (by funding reference: `payer:provisional` first, then `payee:pending`) | `payer:P:provisional` and/or `payee:E:pending` by `D` | `disputes:receivable:P` by `D` | engine | $40 still provisional, $80 pending: `provisional` −40; `pending` −80; `receivable` −120 |
| **Fee reversal on clawback** (Ever keeps no fee on money the payee never received) | `fees:ever` by `c` | `payee:E:pending` by `c` *(restores the fee's share before the clawback above takes the gross)* | engine, same transaction as the recovery | $0.60 of fee on the $120 reversed |
| **Dispute after release** (the money was `released_at_risk` and is **never clawed back from the payee**) | `reserve:losses` by `min(D, reserve)`; `losses:disputes` by the rest | `disputes:receivable:P` by `D` | engine | $120 disputed after a day-2 release: `reserve:losses` −120; the payee keeps $119.40 |
| **Dispute won** (the rail returns `D`) | `rail:R:funds` by `D` | `disputes:receivable:P` by `D` *(or, if already recovered, `payer:P:final` / `payee:E:pending` / `reserve:losses` restored by reference)* | rail event | `rail:stripe:funds` +120 |
| **Dispute lost, unrecovered** | `losses:disputes` by `D` | `disputes:receivable:P` by `D` | operator | — |
| **Cliff** (`nothing_until`: accrual books into `pending` and releases at the instant) | as *Checkpoint*, with the payee leg into `payee:E:pending` tagged `cliff` | — | engine | $500 of a scheduled bonus accrues into `pending`; on the cliff date: *Finality reached* row |
| **Withholding** (`withhold` policy, 24% US backup withholding, the filer's account) | the payee leg of *Settled* reduced by `w` | `withholding:US:{filer}` by `w` | settlement job, rail split | $28.91 → payee 21.97, `withholding:US:ever` 6.94 |
| **Adjustment** | as needed, paired | as needed | operator, two-person rule | — |

Three properties the tables encode:

1. **A payee's `available` only ever comes from money the payer has already paid or committed.** In
   a balance pipe that is `payer:P:final` (as `final`) or `payer:P:provisional` under the pipe's
   release policy (as `released_at_risk`, underwritten from `reserve:losses`); provisional money
   not released reaches the payee as `pending` and converts when the funding behind it converts. In
   a direct pipe it is the mirror of a charge the holder reports succeeded. The guarantee of doc 04
   §6 plus this rule is the complete statement of "what you see, you have".
2. **Fees are earned at checkpoint, from the gross, and collected by the next charge or draw.** If
   a provisional funding is later disputed and the money is clawed back from `payee:pending`, Ever
   Pay's fee on it is reversed too (the *Fee reversal on clawback* row) — Ever Pay does not keep a fee
   on money the payee never received. Money released at risk is never clawed back, so the fee on it
   stands and the loss falls on the reserve.
3. **Nothing is ever posted to a rail or mirror account except on a rail's own report.**
   `rail:R:funds`, `rail:R:connected:E`, `rail:R:cash_balance:P` and `mirror:R:E` change only when
   the rail says money arrived or left; the engine never guesses.

---

## 5. Finality in the ledger

Each funding row carries two instants. `final_at` is when the rail itself can no longer reverse the
money (the card dispute window, the ACH return window, arrival on an instant rail — from
`economics(method).reversal`). `release_at` is when the pipe's release policy lets the payee have it:
equal to `final_at` under `finality_wait`, earlier under `tiered_at_risk` (doc 07 §3 sets it from the
payer's and the payee's trust tiers; the later of the two instants wins). The engine's checkpoint
draws from `payer:final` first and `payer:provisional` second, and tags each provisional leg with the
funding it draws from (`posting.funding_ref`). A scheduled job at each funding's `release_at` posts
the *Released at risk* entries for every pending posting it funded, and another at `final_at` posts
*Finality reached* or *At-risk money becomes final*. Disputes inside the window reverse the chain the
same way, by funding reference — exactly the money that was never released is what comes back, from
`payer:provisional` and `payee:pending`; money already released at risk is never taken from the payee
and falls on `reserve:losses` instead. In a direct pipe none of this applies: finality is the
holder's concern as the payee's processor, and the ledger only mirrors it.

**Every entry is bitemporal** (doc 18 primitive 13): `occurred_at_ns` is the *effective* instant —
when money stopped, started or moved — and `recorded_at` is when the database learned it. Amounts
depend on the effective instant only. A **reversal** (dispute, return) is a signed entry with the
original's effective instant and today's recording instant — a late firing in stream terms — and
statements re-render with it in the original period. Pool splits post one entry with `k + 1` legs
(members plus the remaining member); a relay's inflow and outflow checkpoints post in one transaction.

**Adjustments** (`set_rate` into the past, a mis-reported interval, an operator correction) are
ordinary entries of kind `adjustment.{reason}` with a human-readable `note`, a `two_person_ok`
flag and a link to the entry they correct. They appear on both parties' statements. They are the
*only* way history is corrected.

---

## 6. Hash-chain sharding

Ever Now chains every entry in one sequence, and its tail lock was measured as the throughput
ceiling. Ever Pay chains **per shard**, and there is **one sharding rule** (shared with doc 04 and doc
18): the shard is the **payer id** for every entry that names a payer (checkpoints, fundings, draws,
settlements, refunds, disputes — and payouts, which name the payee whose money came from payers but
chain on the payee's own id as a second shard kind); entries that name no payer (fee sweeps, the
loss-reserve set-aside, FX revaluation, operator adjustments without a party) go to a fixed
**`platform` shard**. Hot accounts that every payer touches — `fees:ever`, `fees:ever:receivable`,
`rail:R:funds`, `rail_costs:R` — are kept **per shard** (`fees:ever@{shard}`) and summed on read, so
two payers never contend on a row. Relay outflows book in a second transaction behind the inflow
frontier so no transaction ever holds two payers' locks; payers are locked in global id order when a
pool or relay touches more than one. `ever-pay-server verify-ledger` walks every shard; the global integrity
statement is the set of shard heads, which an operator can pin externally (a daily head digest in
object storage) for tamper evidence that survives the database.

Entry header: `(id ULID, shard, seq gapless per shard, kind, reference, idempotency_key UNIQUE,
occurred_at_ns, recorded_at, prev_hash, hash)` where
`hash = SHA-256(prev_hash ‖ canonical(entry ‖ postings))`.

---

## 7. Reconciliation

A daily job, per rail and per holder position, with a **known-dirty control** (a deliberately wrong
fixture that must fail):

| Position | Pipe class | Ledger side | Rail side |
|---|---|---|---|
| Platform funds | both | `Σ rail:R:funds` (all shards) | the rail's reported platform balance (available + pending) |
| Each payee's own balance | direct | `mirror:R:E` | the payee's Stripe balance read with the `Stripe-Account` header (Balance API), net of their payouts |
| Charges due vs created | direct | `Σ due:P:E` | the sum of `payment_intent`s Ever created on the payee's account and not yet succeeded, by idempotency key |
| Each payee position | balance, Level 0 | `rail:R:connected:E` | the connected account's balance |
| Each payer's own prefund | balance, Level 0 | `rail:R:cash_balance:P` | the payer's cash balance / connected balance / Moov wallet as the holder reports it |
| Customer funds liability | balance | `Σ payer:*` + `Σ payee:*` (excluding `owed`, `owes`) | must equal `Σ rail:*` − fee revenue not yet withdrawn − rail costs − `reserve:losses` |
| In transit | balance | `Σ payee:*:in_transit` + open holds | the rail's list of pending movements and open authorizations, by reference |

Breaks open a reconciliation case (`rec_…`) with the two numbers and the candidate entries; the
case is closed by a rail event, an adjustment entry, or an operator finding, never by editing.

---

## 8. Statements and periods

A **statement** is a read over the ledger for one party, one currency and one calendar window in the
party's time zone (the only place a time zone appears): fundings, checkpoints by flow, fees, payouts,
refunds, disputes, opening and closing balances, and — for payees — hours worked per flow with the
rates in force. Statements are generated on demand and cached by `(party, window, ledger head)`; a
new entry invalidates the cache for its window.

Payroll-style **pay periods** (weekly, bi-weekly, semi-monthly, monthly, and daily where a partner
runs daily payroll) are statement windows, not engine concepts; a `period_mapping` rolls checkpoints
into a payroll partner's periods without touching the accrual clock. Payroll withholding is the
partner's, never Ever's: Ever Pay pays contractors gross and emits what payroll software needs. The
one withholding Ever must handle itself is **US backup withholding**: by default the
`tax-withholding` policy *pauses* settlement to a payee without a verified TIN, and where a payment
must proceed the rail's split routes 24% to `withholding:{jurisdiction}:{filer}`.

A payee statement is also the payee's **self-billing invoice** to the payer: issued
under the self-billing clause in the payee's terms, numbered sequentially per payee, **immutable once
numbered** (a late edit becomes a correction line in the next period, never a re-issue — the
bitemporal rule of §5), carrying the "SELF-BILLING" legend, VAT mentions or legends, the FX rate and
date, and Ever's fee as a separate line where the payee bears it; rendered as PDF and, where both
parties sit in an e-invoicing mandate country, as a structured EN 16931 document (`format: pdf | ubl
| cii | ksef`).

---

## 9. Rounding policy, in one table

| Where | Rule |
|---|---|
| Accrual per segment | floor to the nanominor (doc 04 §3.1) |
| Checkpoint | floor nanominor → minor; residue carried |
| Fees | **the Ever fee leg is the rounding plug** (doc 04 §3.4, doc 18 law 4): the payee leg is floored with its residue carried, the platform fee is taken from the gross and floored with its own residue, and the Ever fee leg is whatever makes the entry balance — so the payee never loses a cent to rounding and Ever's fee absorbs the dust. Example: $29.06 gross → payee **$28.91**, Ever **$0.15**; with a 1% platform fee → payee **$28.62**, platform **$0.29**, Ever **$0.15** |
| Display | **round down** to the currency's minor unit — a screen never shows a cent the ledger has not booked; the ticking number is labelled *earned*, and `available` steps only at checkpoints; formatted from integers in the SDK |
| FX (later) | **one quoted rate per settlement transfer at Level 0** (`fx_point: transfer`, once per window per payee) **or per payout at Level 1** (`fx_point: payout`) — never per checkpoint; `to_minor = round_half_even(from_minor × rate × 10^(exp_to − exp_from))` with `rate` a `Decimal` from the rail's locked quote stored on the transfer or payout; the sub-minor remainder to `fx:{pair}:rounding`; the rail's reported amount is the truth — a difference of ≤ 1 minor unit books to `fx:{pair}:variance`, anything larger opens a reconciliation case |
| Rail reports an amount that differs from the request | **never adjusted silently**: a reconciliation case |

---

## 10. What a plugin may and may not do

Only the engine and the rail event handlers post entries. A plugin — a policy, a rail, a time source
— *proposes* a `MoneyCommand`; the host applies it inside the transaction with the ledger. A plugin
cannot obtain a ledger connection; the type system makes that true (Ever Now's capability model,
constitution III: *"a plugin may request a money command; it can never perform one"*). **Policies
decide when, and how much to request** — a replenish amount, a block size, a `min_amount`, a
`hold_back`; **only the engine and the rail event handlers book**, and what they book is what the
boundary computed or the rail reported, never what the policy asked for.

---

## 11. Retention and partitioning

Entries and postings live for ever. `ever_pay_posting` is range-partitioned by month of
`recorded_at`; balances are maintained as a **per-account, per-shard** running total table updated in
the same transaction (and rebuilt from postings by `verify-ledger`), so a party's balance read is one
row and a hot account's read is a sum over its shards, never a scan of postings, while the postings
remain the source of truth. No cache is trusted on its own: `verify-ledger` recomputes every running
total nightly and a mismatch is a reconciliation case.
