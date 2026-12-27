# 12 — Security and operations

*Marks as in doc 08: unmarked is the MVP on the `stripe_direct` pipe; controls marked "later" belong
to the balance pipes.*

---

## 1. Threat model, briefly

Assets: the ledger's integrity; payers' saved payment methods and their charge authority; payees'
connected accounts (and, on balance pipes, their payout destinations); API keys and mandates;
personal data of payers and payees; the webhook secrets of integrators. Adversaries: an attacker
with a stolen key; a malicious integrator or plugin; an insider; a compromised rail webhook source; a
payee or payer attempting fraud (fake time, friendly chargebacks); bots.

## 2. Keys and authority

- Key kinds: `pk_` (publishable; widgets; read-only public topics), `rk_` (restricted; scoped;
  the default for servers), `sk_` (secret; full; break-glass, shown with a warning), `agent_`-tagged
  restricted keys (bound to a mandate; approval rules apply). Test and live keys never cross.
- Scopes are per resource and verb (`flows:write`, `payouts:write`, `payers:read`, …). Rotation
  with a grace period; IP/CIDR access policies; keys unused for 180 days are limited.
- Every action runs through one authorization function in the action layer: actor → scopes →
  mandate → object ownership. Mandate decisions are audit rows.
- Dashboard sessions via Ever ID (OIDC, ZITADEL) or Rauthy (OIDC), each with its own
  callback and its own subject binding, HttpOnly cookies, CSRF protection on state-changing
  forms, step-up (re-authentication) before connecting or disconnecting a provider account, changing
  a saved payment method, changing a pipe, changing a funding policy or revealing a secret.
- Platforms acting for their users: OAuth 2.1 with PKCE; consent screens name the payer or payee and
  the mandate's limits in words.

## 3. Money-path controls

- `clippy::unwrap_used = deny`; `f64` banned in money crates; checked arithmetic everywhere.
- Only the engine and rail event handlers post ledger entries; plugins cannot obtain a ledger
  connection (capability types).
- Idempotency on every POST; rail idempotency keys namespaced by rail; replayed rail events produce
  one effect.
- Rate raises require payer authority; payees cannot raise their own rate; caps and mandates bound
  everything; `max_session` bounds forgotten timers; heartbeat leases bound crashed trackers.
- **Direct pipes (MVP).** A charge is instructed only for seconds the engine has booked; a card block
  is authorized before it runs and captured for exactly what accrued; a failed charge pauses the flow
  at once (the `attended` gate: a `clock` flow resumes only on an explicit resume, a `heartbeat` flow
  at its next heartbeat). The payee's connected account can be changed only by the payee, through
  the provider's own OAuth with step-up on Ever's side; a disconnect pauses every flow to that payee.
  Payouts, instant payouts and payout destinations are the payee's own at the provider, under the
  provider's controls — Ever has no payout authority on a Standard account and no negative-balance
  liability (doc 11 §1).
- **Balance pipes (later)**, payout destinations: step-up authentication
  (passkey/TOTP) before a destination, e-mail or phone change; a new device adds an identity check
  (document + selfie) before the new destination is usable; **tiered cooling before instant payouts
  to a new destination — 72 h for new payees, 48 h, then 24 h as trust grows (doc 07 §3.3)** while
  standard payouts keep flowing to the *old* destination; mail and SMS to the previous contacts with
  a one-click freeze that pauses payouts only; the first payout to any destination at standard speed;
  no instant to a destination added in the same session as a new-device login. Support staff can only
  **freeze**; changes need the customer's own step-up; unfreezing is a two-person action (support-desk
  impersonation has defeated DOB, last-4 and transaction checks).
- Cooling periods, reserves and any Ever-directed release of a payee's money exist **only on
  `ever_triggered` pipes** (balance pipes behind `EVER_TRIGGERED_PAYOUTS`), never on `stripe_direct`,
  where Stripe has no platform controls; a US manual-payout hold never exceeds Stripe's **2-year**
  cap and every hold names its reason to the payee (doc 11 §11, C31–C32).
- Two-person rule for ledger adjustments, for raising a payer's trust tier manually and for clearing
  a `frozen` flow after a sanctions hit (doc 11 §11, C37).
- Reconciliation daily with a known-dirty control (MVP: the ledger against each payee's Balance API
  figures and each charge against the provider's record); hash-chain heads pinned externally.

## 4. Webhooks and rails

- Inbound rail notifications are verified by the rail's signature, deduplicated by event id, and
  processed by jobs with retries; a rail event never moves money the ledger did not expect without
  opening a reconciliation case. Connect events for payees' accounts arrive on the platform's
  endpoint with the account id and are routed by it.
- Outbound webhooks: Standard Webhooks signatures (plus an `Ever-Pay-Signature: t=<ts>,v1=<hex>` header), 5-minute replay
  window, secrets stored **encrypted** (OpenBao transit or a cloud KMS — HMAC signing needs the
  secret itself, so it is never merely hashed; doc 14 §7), rotatable with overlap, delivery logs, IP
  allow-list published.

## 5. Data

- No PAN, no bank account numbers beyond last-4, no identity documents in Ever Pay (hosted fields,
  the provider's onboarding). PCI SAQ A posture kept under v4.0.1's January 2025 eligibility criterion
  by doing the 6.4.3/11.6.1 work anyway (script inventory with justification, CSP nonces, SRI, a
  weekly integrity check of each hosted page's headers and content) **and** holding the rail's AOC as
  the written confirmation FAQ 1588 asks for; Stripe's published CSP directives are the inventory, in
  the hosted-page template once. Stored: `pm_` ids, brand, last4, expiry, `funding`, `country`,
  `regulated_status`. Never a self-hosted card vault (doc 11 §7).
- Personal data minimised, encrypted at rest (Postgres with encrypted volumes; column-level
  encryption for e-mail and names via `pgcrypto` or application-level keys), retention defaults,
  erasure procedures that preserve the ledger (pseudonymise party records; entries keep opaque ids).
- Secrets only from the deployment secret store (OpenBao via External Secrets on Ever's hosted
  service; env on self-host); never in the repo, a fixture or a log line. A pre-commit and CI secret scan.

## 6. Application security

- Rust memory safety; `cargo deny` advisories gate; `cargo audit` in CI; `cargo auditable` builds and a
  CycloneDX SBOM per release; images signed with cosign (keyless); `cargo vet` where a sponsor demands
  audited dependencies; dependency updates by bot with the AI-review rule before merge. Money math is
  property-tested and the parsers fuzzed (`proptest`, `cargo-fuzz`) because memory safety removes one
  class of bug, not the arithmetic ones.
- CSP with nonces, SRI, no inline scripts beyond the SSR nonce'd ones; CORS scoped per origin;
  admin on a separate origin.
- Rate limiting per key and per IP; Cloudflare Turnstile on every save-card and pay request of the
  hosted pages (card testers prefer *setup* authorizations, which never show on a statement — Radar
  blocked 20M attempts a day at the 2024 peak); login before payment; at most 3 cards per payer per day
  and 5 new payers per IP per day; authorize-then-capture so fraud reversed before capture is never
  reported as fraud. Abuse signals feed the risk gates.
- Keys: restricted keys per service with IP/ASN access policies and expiry-window rotation (≤ 7 days);
  Ever's own signing keys live in OpenBao's transit engine or a cloud KMS, never in Postgres; secret
  scanning pre-commit and in CI; the compromise runbook is rotate → read the request logs → delete →
  pause or reject unrecognised connected accounts → reverse charges not backed by booked seconds →
  (balance pipes) reverse payouts already sent where the fraud exception of §7 applies.
- Dev-only doors (fake rail, dev keys) refuse to boot on a non-loopback bind unless explicitly
  flagged, the same rule Ever Now applies to its dev-mail door.

## 7. Operations

- Audit log for every privileged action; immutable (same append-only triggers as the ledger).
- **Service objectives** (measured from the MVP): API availability 99.9% monthly;
  live-stream sync lag p95 ≤ 2 s; a charge instructed within 60 s of its block or window boundary
  (p99); webhook delivery p95 ≤ 10 s from commit; **RPO ≤ 1 minute** (continuous WAL archiving) and
  **RTO ≤ 1 hour** for the primary database; a restore drill monthly, with `verify-ledger` run on the
  restored copy as the acceptance.
- **Alerting and on-call**: pages on the standing-test canaries (a ledger imbalance, a mirror
  mismatch above one minor unit, a charge instructed twice for one block, an outbox lag above 60 s,
  a job queue older than its `run_at` by 5 minutes, webhook disablement, a rail webhook signature
  failure burst); one on-call rotation per week with the money runbook below; every page links the
  runbook step.
- **Point-in-time restore versus the outside world.** A restore can roll the ledger back past
  charges, transfers or payouts the provider has already made. The recovery procedure is fixed in
  advance: after a restore the worker **replays the provider's events** (Stripe's event list for the
  gap, the Balance API mirror, the charge list per connected account) **into reconciliation** before
  any new charge is instructed; every provider record without a ledger entry opens a reconciliation
  case and is booked from the provider's record as the truth; every ledger entry without a provider
  record is marked `unconfirmed` and re-sent only through the idempotency key it was first sent with
  (so a replay produces one effect). No flow resumes until the replay closes with zero open cases
  or an operator accepts each case with an audit row.
- Incident runbooks from day one, the money one in five verbs: **freeze** (charges and payouts
  first, payments second) → **reverse** (refunds of charges not backed by booked seconds;
  balance pipes: a payout-reversal request inside the rail's 10-day window, negative-balance debits
  — only under the fraud exception below) → **reserve** (balance pipes: platform reserve; rolling
  reserve on the affected accounts, flag `PAYEE_RESERVES`) → **communicate** (the platform notifies
  accounts that have no dashboard of their own) → **reject** (permanent).
- **The fraud exception to "never claw back `available`".** The product promise is that money a
  payee has been shown as available (or, on a direct pipe, charged into their own account) is never
  taken back by Ever for a payer's dispute, a payer's failure or a rounding correction. The one
  exception is **the payee's own fraud**: a payee who is a party to the fraud (a card casher where
  payer and payee are the same actor, a stolen card funding a colluding payee, fabricated time), as
  found by the two-person review. On a balance pipe Ever may then reverse or offset the payee's
  balance and payouts under the **fraud clause of the payee terms** (the payee agrees that
  amounts obtained by their own fraud are repayable and may be offset or reversed) and the
  provider's connected-account agreement; on a direct pipe the provider's own dispute and
  negative-balance rules apply to the payee as merchant and Ever only supplies evidence. Every such
  action is an audit row naming the finding; it is never automatic.
- A `SECURITY.md` with private disclosure; severity-critical by default for anything touching money,
  auth, capability escalation or payment data; a private bounty table — $5,000 / $1,500 / $500 / $100 —
  with "any unauthorized money movement" fixed at critical.
- Attestations: partners and enterprise payers expect **SOC 2 Type II** plus the rail's own
  responsibilities, not ISO 27001. The SOC 2 programme for Ever's hosted service covers policies,
  evidence sources and the rails' SOC reports and AOCs on file; a gap assessment and a penetration
  test over hosted pages, API, webhooks and the connect and card-save flows; and a Type II report on
  Security, Availability, Confidentiality and Processing Integrity. ISO 27001 only if an EU bank
  sponsor or the own-accounts path requires it.
- Backups tested by restore; the ledger verifies after restore (see the objectives above).

## 8. Fraud patterns specific to streaming pay, and the answers

| Pattern | Answer |
|---|---|
| Fake time (a tracker that never pauses) | heartbeat leases; `max_session`; payer-visible per-flow hours; reported-interval limits; the charge evidence pack carries segments and heartbeats |
| Direct pipe: a disputed charge on the payee's account | the payee is merchant of record; Ever exports the evidence pack (segments, heartbeats, intervals, receipts, the payer's acceptance of the mandate text) within the provider's deadline; Ever carries no negative-balance liability; repeated disputes demote the payer (velocity caps tighten) |
| Payer funds with a stolen card, payee is an accomplice, payee withdraws instantly (balance pipes) | trust tiers hold card-funded money as `pending` or release it at Ever's risk and marked so; new destinations cool down; instant payouts only from `available`; velocity gates |
| Payee changes destination to an attacker's account (balance pipes) | step-up auth; cooling period; notification to the old e-mail; standing re-check |
| Platform key leaked | restricted scopes and mandates bound damage; rotation; approval rules on money moves |
| Dispute after payout (balance pipes) | recovery chain from pending/provisional first; loss reserve sized on at-risk volume; tier demotion; never claw back `available` except under the fraud exception of §7 |
| Card casher (payer and payee are the same actor, stolen card funds the flow, instant cash-out before the dispute) | a **3DS challenge on the first authorization of every new card** in every region (the only point at which liability shifts; MIT captures carry none); new payer + new payee pairs capped at **$2,000/day of card funding for 7 days**; `prepaid` never funds; balance pipes: card-funded value `pending` to finality or released at risk and excluded from the instant balance, **no rolling reserve at T0** — a 30%/60-day reserve only on demotion after a dispute (flag `PAYEE_RESERVES`); Radar for platforms on both charge and account (`fraud_card_casher`, `fraud_card_tester` reasons feed the rail) |
| Card testing on the card-save endpoint | Turnstile; login first; ≤ 3 cards/payer/day, ≤ 5 payers/IP/day; auth-then-capture |
| Support-desk impersonation ("I lost access, change my bank") | support can only freeze; changes need the customer's own step-up (on a direct pipe the bank lives in the payee's own Stripe account, which Ever cannot change at all); new device → identity check; two-person unfreeze; old-contact notification with a freeze link |
| Synthetic or sanctioned payee | provider KYC/KYB; identity check at tier 1 or on anomaly; bank-ownership name match ($1.50) and VoP/CoP where the rail offers it; rail screening plus Moov Watchman on add and weekly; hold and review on a hit; a case log of Ever's own because Watchman keeps no queries and Stripe lists events for 30 days |
| Network monitoring programmes | per-payer dispute tracking; alarms at 0.5% (Visa VAMP non-compliant: 5 events and 0.5%) and 0.75% (Stripe's line; Mastercard ECM 100 and 1.5%); a statement descriptor per flow and the payer's per-flow hour view as evidence; BIN `regulated_status` sizes reserves (balance pipes) |
| Prepaid or foreign funding | block `funding = prepaid`; flag issuer country ≠ payer ≠ IP; reserve by `regulated_status` (balance pipes) |

## 9. The controls catalogue

Every threat above and the platform baseline map to a control and its home (core · policy · rail ·
platform · ops); each control is implemented in its home or checked by a standing test in doc 15;
the self-hoster refusals are in doc 11 §10; the
card-connect tiers with their cooling periods, caps and reserves in doc 07 §3.3.
