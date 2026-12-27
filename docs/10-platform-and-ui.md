# 10 — The platform: dashboards, admin, real-time UX

*Marks as in doc 08: unmarked is the MVP on the `stripe_direct` pipe; surfaces marked "later"
belong to the balance pipes.*

> Ever house rules apply unchanged: UI/UX quality is goal one, measured performance goal two
> (Lighthouse ≥ 0.98, byte budgets in CI), SolidJS + Kobalte + Tailwind with the Ever design kit,
> every page live over SSE and fully working with the stream down, money actions never over the
> stream, an embedded assistant in the three-zone shell on every page. Ever Now follows the same
> rules.

---

## 1. Surfaces

| Surface | Host | Audience | Signed in with |
|---|---|---|---|
| **Dashboard** | `pay-app.ever.co` | payers, payees, developers (one account can be all three) | Ever ID (`auth.ever.co`, OIDC) and/or Rauthy (OIDC, the second OSS provider), per `EVER_PAY_SIGN_IN_PROVIDERS`; API keys for integrations. The sign-in page links the operator's Terms and Privacy Policy (`EVER_PAY_TERMS_URL`, `EVER_PAY_PRIVACY_URL`) |
| **Admin** | `pay-admin.ever.co` | Ever staff | Ever ID + staff role; separate origin so cookies, CSP and CORS scope independently |
| **Docs** | `pay-app.ever.co/docs` | everyone | — |
| **Hosted pages** | `pay-app.ever.co/p/…` | a payee connecting their Stripe account, a payer saving a payment method (later: a payer adding a funding source, a payee onboarding or withdrawing), reached from an integrator's app | short-lived session links |
| **Widgets** | inside integrators' apps | their users | publishable key + client secret (doc 09 §4) |

---

## 2. The payee experience — "every second is billed to the payer and lands in your own Stripe account"

The promise on `stripe_direct` is exactly that sentence — never an unqualified *"what you see, you
have"* (on this pipe the money is the payee's own merchant proceeds, subject to the
payee's own disputes, so the copy says *billed* and says that a client's bank can reverse a charge
under card and bank-debit rules, as for any business that accepts payments). Rounding down is
disclosed in the ticker's help text.

**MVP (direct pipes).** The home view is the **ticker, anchored**: the live **earned** number
ticking to the second — *earned*, not *available*: it is what the payer owes for the seconds worked
so far, and it **rounds down** to the cent — with the pipe's sentence beneath it in words (*"Charged
hourly to Acme's card; lands in your Stripe account"* · *"Charged daily by bank debit; bank debits
can be returned for 60 days"*), and **period totals** beside it (*today $87.40 · this week $412.10*)
so a stream of small inflows never reads as "I'm flush".
Then per flow: the payer's name, the rate, the state, the next charge. Below it the three honest
numbers as three separate mental accounts: **earned** (ticking), **charged so far** (what has
actually been charged to payers: captured blocks and settled windows, with the next charge instant),
and **in your Stripe balance** (Stripe's own `available` and `pending`, mirrored with an *"as of"*
time and labelled as Stripe's figures — never Ever's). Beneath them: *"Payouts, instant payouts,
disputes and tax forms are in your Stripe dashboard →"*, a deep link, because on this pipe the payee
is Stripe's own customer and Ever moves no money of theirs. A statement page per month in the payee's
time zone, hours by flow and rate, downloadable. Everything degrades to *"as of 14:32"* when offline.
A state line on every change: *"Paused — Acme's card was declined at 14:02. Resumes when Acme
updates the card and presses resume."*

**Later (balance pipes).** The payee's numbers become Ever's ledger: **available**, **unsettled**
(*"arriving"*), **pending** (with the date it clears), **owed** (if any, and why; never styled as
money), and the next payout with its destination and fee. The *Withdraw now* button shows **the free
row first, then the paid rows**, each with the fee as an absolute amount **and** the net, never a
percentage, never an APR: *"to your bank Friday, free"* · *"tomorrow, $0.49"* · *"in 30 min,
$1.50"*; *"instant is free on this platform"* when the platform pays. A monthly line *"$6.00 in
instant fees this month; the free rail would have landed Friday"*. An opt-in **set-aside**
(`hold_back`) and a weekly summary are the smoothing aids; nothing nudges a draw. The arrears
**review period** keeps accrual *"in review"* for N hours — labelled exactly that, never `pending`
(which means funded but provisional) — before it becomes `owed`.

**Notifications are event-driven, never engagement-driven**: charge made / failed, flow paused /
resumed, mode or rate changed, a connect problem to fix (later: payout sent / landed / failed). No
"you've earned $X" pings, no streaks, no payout confetti, no "cash out now". The FCA's 2024
randomised experiment found flashing prices had no effect on trading while push notifications and
prize mechanics did, and a US state regulator has sanctioned a trading app for confetti, streaks and
notification-driven engagement, not for showing live numbers. Onboarding copy, three lines: *Every
second you work is charged to Acme* → *It lands in your own Stripe account* → *If a charge fails,
your number stops until it is fixed — what you have earned stays earned.* (Earned money is never
taken back by Ever; a dispute or a correction can still change what was charged, and the display
says so when it happens rather than promising it never will.)

### 2.1 Anti-gamification guardrails (written policy, checked in review)
No celebratory animation on a charge or payout; no variable rewards, earnings leaderboards or
streaks; no notification that proposes a money movement; a **pause / slow control on every ticker**
(WCAG 2.2.2 Pause, Stop, Hide — one control per page suffices); `prefers-reduced-motion` steps the
ticker per minute; `font-variant-numeric: tabular-nums` so digits never jitter; the per-frame
counter is never in an `aria-live` region — periodic and final values are announced from a `polite`,
`aria-atomic` region that pause switches to `aria-live="off"`; the free rail always listed first
(later). The pilot hypotheses H1 (opens per day), H3 (instant-fee habit) and H10 (ticker versus
daily-total arms) are the kill switches for the per-second animation (doc 15 §7).

**Connecting a Stripe account** is the whole onboarding on the MVP pipe: one button, Stripe's own
hosted flow (an existing account or a new one), back to Ever with a green *connected* state and the
dashboard link. **Card-connect onboarding** (doc 06 §2.3; later, balance pipes) is the shortest
path to a first payout for a payee with no Stripe account: the hosted page asks for a debit card
(in the rail's iframe), name, postal address and date of birth, <!-- vocab-ok: postal address -->
runs the instant-eligibility check, and shows the payout choice in words — *"instant to your card,
1% (min 50¢)"* versus *"to your bank Friday, free"*. The tax form appears only when the threshold is
near.

## 3. The payer experience — the next charge, not a drain

The taxi-meter effect and flat-rate bias are well documented: buyers dislike watching a meter even
when it saves them money. So the payer's home view
on a direct pipe leads with **the next charge** — *"next charge: $120.00 at 15:00 · charged today
$360.00 · this week $1,440.00"* — then the rate and the flows; the per-second counter is a drill-down
the payer opts into, never the headline, and never a draining dollar figure. One card: the saved
payment method (brand, last 4; *change* opens the rail's hosted fields), the pipe's cadence in words
(*"your card is authorized for the next hour and charged for the seconds worked"* · *"your bank
account is debited once a day for the seconds worked; a debit can be returned for 60 days"*), the
next charge, and **what happens when a charge fails** in words (*the flow pauses at once; nothing is
charged until you fix the card and press resume*). Pages: flows (open, pause, change rate, close —
each with an optional reason the payee sees; mandates for platforms and agents), the saved payment
methods, the charges list with each charge's receipt, statements, and the pipe editor (§3.1).

**Later (balance pipes)**, the view leads with **runway in time** — *"31 h 20 m of runway · top-up
lands Fri"* — and one card: balance, runway, the alert threshold, the
auto-top-up rule, and **what happens at zero** in words (*pause (default) · keep a tab up to one
day · close*). Funding sources and the bank-transfer instructions (copyable, the beneficiary name
verbatim, with the amount that restores `runway_target`), fundings and reservations with their
finality, refunds of unspent balance, and the funding-policy editor rendered from the policy
plugin's JSON schema (a new policy needs no new TypeScript — the schema-driven form shared with Ever Now).

### 3.1 The pipe editor — every setting with its note

A payer, a platform or an operator configures a **pipe** (doc 08 §2) in a form rendered from the
pipe schema. **As each setting is chosen, its compliance note appears beside it** — the same text
`GET /v1/pipes/{id}/compliance_notes` returns and the docs' *Pipes* page prints: choosing
`funding_shape: stripe_direct` shows *"The payee is the merchant on their own Stripe account; Ever
instructs charges and takes its fee as an application fee; Ever holds no money. Stripe's normal
rules for the payee apply (payouts, disputes, 1099-K)."*; choosing `stripe_cash_balance` shows
*"The payer's prefund rests in a customer balance on Ever's Stripe account and transits Ever's
platform balance once per settlement window; requires a legal review for your jurisdictions"*; choosing `payout_control:
ever_triggered` shows *"Ever directs release from the payee's account"*; choosing a shape whose
flags are off shows the flag, the obligation it creates, and that the pipe cannot be used until the
deployment turns it on. The editor never hides a note behind a tooltip; the notes are part of the
form. Every fee the editor shows is **per second and per hour**, never a percentage; the rail's
cost is a separate line with *who pays it*.

**Approval affordances for timesheet migrants**: payers coming from
"approve the week, then pay" ask where approval went. The answer is pause and rate-change with
reasons, an activity feed per flow (segments, heartbeats, reported intervals), and — for `arrears`
flows, later — an optional **review period** that keeps accrual *"in review"* for N hours before it
becomes `owed`, so the payer can dispute hours before they are owed rather than claw them back after.

**Payout-destination fraud controls** (the Fed account-takeover toolkit; later,
balance pipes — on `stripe_direct` the payee's payout destinations live in their own Stripe account
under Stripe's controls): step-up authentication to change a payout destination; a **cooling period
before instant payouts to a new destination** (`usable_for_instant_after`: 72 h for new payees,
48 h, then 24 h as trust grows — doc 07 §3.3) while standard payouts continue to the
old one; a risk score at payout initiation with *destination change + urgent payout* as the review
trigger. On the balance pipes, where the platform carries the negative-balance liability (doc 11
§2), these controls cannot be disabled.

## 4. The developer experience

API keys (publishable, restricted with scopes, agent-tagged with approval rules; `sk_` behind a
warning), webhook endpoints with delivery logs and replay, the event inspector, request logs with
error hints, test clocks and simulations as UI, MCP tool-call logs, the OpenAPI/AsyncAPI downloads,
the pipes and their notes, and the SDK quickstarts inline. Test and live are separate environments
with a visible switch.

## 5. Admin

**MVP**: the pipes catalogue and their notes, the mirror check (Ever's ledger versus each payee's
Balance API figures, daily, with the cases it opens), disputes with their evidence packs, platform
accounts, plugin state and `/v1/meta`, ledger verification results, the pilot-metrics view
(H1–H10) with the A/B variant hooks' results, and the audit log. **Later**: reconciliation cases
(ledger versus holder, by rail and position, with the candidate entries), disputes and recovery
sequences, payer trust tiers and risk gates, pre-approval status, feature flags for rails per
corridor, and the two-person adjustment workflow. Every admin action is an audit-log row; the person
who can moderate is not automatically the person who can move money.

## 6. Real-time design rules

- A page is server-rendered complete and then patched by the small live client; the ticker runs
  locally from a `sync`, so a thousand open dashboards cost the server nothing between state
  changes.
- Values patch in place instantly; reordering animates and defers while a pointer is over a list
  (a mis-click on a money page costs money).
- Per-topic channels coalesce to a bounded rate carrying latest state; fan-out is measured, not
  assumed; the hub is bounded (the `unbounded_channel` ban).
- The live stream carries public fields only (allow-list per event type, deny by default); account
  identifiers never ride a credential-free topic.
- The ticker is attention, not information: it steps per minute under reduced motion, pauses on one
  control, and is never read aloud per frame (§2.1). The one live number a payer needs is the next
  charge instant (balance pipes: the engine's `t_exhaust`); showing it saves the payer computing
  "hours remaining" by hand.

## 7. Shell, kit, theme

The three-zone Ever shell (sidebar, embedded assistant, content canvas) from `packages/shell`; the
Ever design kit (`packages/kit`, Kobalte + Tailwind 4, vendored shadcn-solid components) with
tabular numerals and reserved geometry for every money figure; system fonts; inline-CSS budget on
marketing routes. **Dark by default**, following Ever Ops and Ever One, light by explicit toggle.

## 8. Accessibility and internationalisation

WCAG 2.2 AA on every page (Kobalte primitives carry most of it); the ticker's pause control and
`aria-live` rules of §2.1 (WCAG 2.2.2 Level A is a hard gate in CI: an auto-updating region without a
pause/stop/hide or update-frequency control fails the build); money and time formatted with `Intl`
in the viewer's locale; English first, with the string catalogue structured for the Ever family's
locale set; currency symbols never hard-coded.

## 9. Agents as users

Agent operators already live the payer pattern — prepaid or capped balance, uncontrolled
minute-to-minute spend, alerts, hard stop — and their words are *budget, alert threshold, hard limit,
429, per-key isolation*. For them the API is the dashboard: the next charge on a direct pipe;
`runway_seconds` and `exhausts_at` on the payer balance of a balance pipe, `payer.runway_low` with a
documented `lead_seconds`, a `409 flow_paused_underfunded` error that carries the funding
instructions, and per-key mandates so one agent's flows cannot drain another's budget (doc 08 §1,
§7, §8). The feared failures are a silent overrun and a hard stop mid-task; the exact next-charge
or exhaustion instant answers both.
