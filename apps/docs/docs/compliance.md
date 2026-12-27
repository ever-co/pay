---
title: Compliance for integrators
description: Who holds what on each pipe, why stripe_direct is the lightest shape, the deployment flags, and who the platform of record is. A design assessment, not legal advice.
---

# Compliance for integrators

> **Not legal advice.** This page summarises Ever Pay's own compliance assessment, from sources read on
> 2026-10-31. Treat every statement here as the project's reasoned position, with its confidence
> level, not as a conclusion, and take your own legal advice for your jurisdictions.

## The posture in five sentences

1. **The default pipe, `stripe_direct`, is the lightest shape there is.** The payee connects their
   **own** Stripe account (Stripe hosts onboarding, identity checks, payouts, disputes and tax
   forms; the payee is Stripe's direct customer). The payer saves a payment method once; every
   charge is a **direct charge on the payee's account** for the seconds worked, with Ever's
   per-second fee collected by Stripe as the application fee. Ever instructs charges and never
   possesses the funds.
2. **Every other pipe carries its own note.** Pipes that hold a payer's money between charges, or
   let Ever decide when money leaves a payee's account, change who holds what and for how long;
   each setting prints the obligation it creates, and each is behind a deployment flag that is off
   by default.
3. **Ever Pay never advances money.** On a direct pipe the payee's money is whatever the payer has
   been charged; nobody is paid before a payer has paid. That keeps the product outside
   earned-wage-access and credit regimes, whose defining feature is an advance recouped later.
4. **Contractors first; business payers direct.** Payers are businesses when they come to Ever
   directly; consumers reach Ever Pay only through a platform's own checkout (such as Ever Now),
   under that platform's terms. Employee wages are not available yet; they need a licensed payroll
   partner.
5. **The platform of record is whoever runs the software.** On Ever's hosted service Ever is the
   Stripe Connect platform; a self-hosted operator is their provider's customer and inherits every
   obligation.

## Why `stripe_direct` is light (and how sure we are)

From Stripe's documentation and the money-transmission texts, the assessment finds,
for `stripe_direct`:

| Question | Position | Confidence |
|---|---|---|
| Does Ever accept or transmit funds (US federal and state money transmission)? | No: the charge is the payee's own, on the payee's own account; Ever instructs it and receives only its application fee | high |
| Is it Stripe's restricted "payment facilitation"? | No: that is defined by receiving settlement funds on behalf of sellers, and Ever receives none; Stripe's own docs name direct charges with application fees as the software-platform pattern. The platform profile is still described to Stripe in writing | medium-high |
| EU and UK: is Ever a payment service? | It is a technical service provider, not a payment initiation service | medium-high |
| Who carries a payee's negative balance? | The payee: a Standard account is liable for its own balance | high |
| Who is merchant of record and handles disputes? | The payee, with the evidence pack Ever exports | high |

What would change the answer: Ever receiving any payer money before it reaches the payee, Ever
deciding when money leaves a payee's account, or a provider redefining its restricted categories.

## Who holds what

| Position | Direct pipe (`stripe_direct`, the default) | Balance pipes (not available yet, each behind `BALANCE_PIPES`) |
|---|---|---|
| The payer's money before it is charged | In the payer's own card or bank account; Ever holds a saved payment method, never money | Depends on the pipe; for example a customer balance in the payer's name on the operator's provider account |
| The path between payer and payee | A direct charge on the payee's own account | One draw per window into the operator's platform balance, then one transfer per payee |
| The payee's balance | The payee's own Stripe balance, mirrored read-only | The payee's own connected account |
| Who releases the payee's money | The payee's own payout schedule at Stripe | The provider's schedule, or the operator (flag `EVER_TRIGGERED_PAYOUTS`) |
| Ever's platform balance holds | Only Ever's own application fees | Ever's fees and the window's money in transit |

## The deployment flags

Every licence-shaped behaviour is a **deployment flag, off by default**; a flag that is on prints
the holder at boot, and a pipe that needs an off flag is refused with `409 pipe_requires_flag`. No
plan, entitlement or API call can turn one on. The full list with what each means is on the
[Pipes](./pipes.md#deployment-flags) page. There is no flag that advances money.

## What you, the integrator, own

- **Your terms with your payers and payees.** Disclose that payments are per second, how amounts are
  calculated, when the card is authorized and charged, and how to stop future charges. The hosted
  save-a-card page shows the mandate text verbatim; keep a record of each payer's agreement.
- **Bank debits (US):** the payer's authorization extends to the payee accounts on your platform;
  say so. A bank debit can be returned for up to 60 days, which pauses the pair's flows.
- **Surcharges:** a pipe with `rail_cost_payer: payer` adds the provider's fee to the payer's
  charge. Surcharging is cards only, restricted in some US states, and needs notice to the card
  acquirer.
- **Disputes:** on a direct pipe the payee is merchant of record; Ever exports the evidence pack
  (`GET /v1/disputes/{id}/evidence`).
- **Self-hosting:** you are the platform of record with your provider. Set
  `EVER_PAY_OPERATOR_ENTITY` to your legal name; the server refuses a real rail without it.
