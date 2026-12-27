// SPDX-License-Identifier: Apache-2.0
/**
 * The compliance-notes catalogue of doc 10 §3.1 and doc 08 §2: one note per pipe setting value,
 * with the deployment flags it needs. The server is the source of truth (`GET /v1/meta`
 * `pipe_notes`, `GET /v1/pipes/{id}/compliance_notes`, `GET /admin/v1/pipes/notes`); the pipe
 * editor falls back to this copy for a choice the server has not described yet, and the dev mock
 * serves it.
 */

import type { ComplianceNote } from "./types";

export const FALLBACK_PIPE_NOTES: ComplianceNote[] = [
  {
    setting: "funding_shape",
    value: "stripe_direct",
    text: "The payee is the merchant on their own Stripe account; Ever instructs charges and takes its fee as an application fee; Ever holds no money. Stripe's normal rules for the payee apply (payouts, disputes, 1099-K).",
    flags_required: [],
  },
  {
    setting: "funding_shape",
    value: "stripe_cash_balance",
    text: "The payer's prefund rests in a customer balance on Ever's Stripe account and transits Ever's platform balance once per settlement window. Requires a legal review for your jurisdictions.",
    flags_required: ["BALANCE_PIPES", "EVER_PAY_HOLDING=platform"],
  },
  {
    setting: "funding_shape",
    value: "polar_usage",
    text: "The payee is the merchant on their own Polar account; usage is reported to Polar, which charges the payer. Ever holds no money.",
    flags_required: [],
  },
  {
    setting: "holding_level",
    value: "party",
    text: "Money moves between the parties' own provider accounts; Ever holds nothing.",
    flags_required: [],
  },
  {
    setting: "holding_level",
    value: "platform",
    text: "Money rests in a balance on Ever's platform account between funding and payout. The deployment prints the holder at boot.",
    flags_required: ["EVER_PAY_HOLDING=platform"],
  },
  {
    setting: "payout_control",
    value: "rail_schedule",
    text: "The payee's own provider schedule pays them out; nothing is held back.",
    flags_required: [],
  },
  {
    setting: "payout_control",
    value: "ever_triggered",
    text: "Ever directs release from the payee's account.",
    flags_required: ["EVER_TRIGGERED_PAYOUTS"],
  },
  {
    setting: "rail_cost_payer",
    value: "payee",
    text: "The rail's processing cost is taken from the payee's charge, as on any Stripe account.",
    flags_required: [],
  },
  {
    setting: "rail_cost_payer",
    value: "payer",
    text: "The rail's processing cost is added to what the payer is charged, shown as its own line.",
    flags_required: [],
  },
  {
    setting: "rail_cost_payer",
    value: "platform",
    text: "The platform pays the rail's processing cost; neither party sees it deducted.",
    flags_required: [],
  },
  {
    setting: "funding_modes",
    value: "reserve",
    text: "Cards: one authorization per block on the payee's account, one capture of exactly what accrued, the remainder released; never stacked.",
    flags_required: [],
  },
  {
    setting: "funding_modes",
    value: "charge",
    text: "One direct charge per window (daily by bank debit). Bank debits can be returned for 60 days.",
    flags_required: [],
  },
  {
    setting: "funding_modes",
    value: "prefund",
    text: "The payer funds a balance ahead; flows draw it down.",
    flags_required: ["BALANCE_PIPES", "PREPAY_TO_EVER"],
  },
  {
    setting: "fx_point",
    value: "transfer",
    text: "Currency is converted once per settlement window per payee.",
    flags_required: [],
  },
  {
    setting: "fx_point",
    value: "payout",
    text: "Currency is converted at payout.",
    flags_required: [],
  },
  {
    setting: "release_policy",
    value: "tiered_at_risk",
    text: "On balance pipes a trust tier may release card money before finality at Ever's risk, marked released at risk and never taken back from the payee.",
    flags_required: [],
  },
  {
    setting: "release_policy",
    value: "finality_wait",
    text: "Money is released only after the rail's finality.",
    flags_required: [],
  },
];
