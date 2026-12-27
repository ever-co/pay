# Compliance notes for operators

*This file is not legal advice. It summarises the compliance assessment in
`docs/11-compliance-and-risk.md` so that anyone running Ever Pay knows what they are taking on. An
operator decides its own posture, with its own legal advice.*

- **The operator of a deployment is the platform of record.** If you self-host or bring your own
  payment-provider accounts, you sign your provider's agreements, obtain any approvals they require,
  carry whatever negative-balance liability your account types carry, perform the KYC hand-off and
  your own monitoring, and decide your own money-transmission posture in your jurisdictions.
- **The default pipe is the lightest shape, and it says so.** Ever Pay ships with the `stripe_direct`
  pipe: each payee connects their **own** Stripe account (Connect Standard), the payer saves a payment
  method once, and every charge is a direct charge on the payee's account for the seconds worked, with
  the operator's per-second fee as the application fee. The operator instructs charges and holds no
  money; to Stripe it is an ordinary Connect platform with Standard accounts and application fees.
  The design assessment (`docs/11-compliance-and-risk.md` §0, §2 and §5) finds this outside the US
  money-transmission definitions and inside the EU/UK technical-service-provider exclusion, with the
  confidence levels stated there — read them; it is an assessment, not a warranty.
- **Every other pipe prints its note.** A pipe is the configured path a flow runs through, and each
  setting generates a compliance note shown to whoever configures it (`GET /v1/pipes/{id}/compliance_notes`).
  A `stripe_cash_balance` pipe, for example, puts the payer's prefund in a customer balance **on your
  Stripe account** and moves it through **your** platform balance once per settlement window — a shape
  the assessment puts inside the transmission definition, defensible only with Stripe's written approval
  and an agent-of-payee contract set, off in the US jurisdictions without that exemption and off in the
  EU/UK. Do not treat the note as a formality.
- **The flags turn obligations on.** `EVER_PAY_BALANCE_PIPES`, `EVER_PAY_EVER_TRIGGERED_PAYOUTS`,
  `EVER_PAY_HOLDING=platform`, `EVER_PAY_PREPAY_TO_EVER`, `EVER_PAY_PAYEE_RESERVES`,
  `EVER_PAY_CLIFFS_PENDING`, `EVER_PAY_EVALUATOR_RELEASE`, `EVER_PAY_ESCROW`,
  `EVER_PAY_WITHHOLD_FILER`, `EVER_PAY_W2_PAYROLL`, `EVER_PAY_OWN_ACCOUNTS` and
  `EVER_PAY_DIGITAL_DOLLAR_CUSTODY` each make the operator hold, direct or transmit other people's
  money, pay wages, or custody digital assets. Every one is off by default, prints a boot-time notice
  when on, and refuses a pipe that needs it while it is off; do not turn one on without a legal
  review's view for your jurisdictions. No plan or entitlement can turn one on.
- **Ever Pay never advances money.** Nobody is paid before a payer has paid. On a balance pipe a
  payee's available balance is only payer money that has arrived and become final, or money the
  operator released early at its own risk and marked so. Do not modify this invariant without legal
  advice: it is what keeps the product outside earned-wage-access and consumer-credit regimes.
- **Fees are shown per second, never as a percentage**, with the provider's cost as a separate line
  and who pays it. Surcharging a card-paying payer is off by default and, where allowed, is the
  payee's surcharge under card-network and state rules.
- **Business payers directly; consumers only through a platform's own checkout** with the Regulation
  E, Regulation Z and ROSCA disclosures listed in `docs/11-compliance-and-risk.md` §7.
- **Contractors, not employees, by default.** Paying W-2 wages adds payment-method, wage-statement,
  garnishment, payroll-tax-deposit and consumer-protection rules; use a licensed payroll partner.
- **Never touch card numbers.** Use the hosted fields and onboarding flows the rails provide (PCI
  SAQ A posture).
- **Sanctions screening and an acceptable-use policy are yours to run** even when your provider also
  runs them; a hit freezes the party's flows.
- **Digital dollars**: let the licensed provider own the order and the account relationship; never
  pass yield to payees; pay employee wages in fiat.
- Apache-2.0 disclaims warranties. Ever Co. LTD does not market self-hosting as a way to avoid
  licences, and nothing here is one.
