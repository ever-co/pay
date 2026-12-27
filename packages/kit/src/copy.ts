// SPDX-License-Identifier: Apache-2.0
/**
 * The product's sentences, in one place so the dashboard, the portal and the widgets say the same
 * thing. Plain English (docs/01 §5); no fee is ever a percentage; *earned* ticks, *available* and
 * *in your Stripe balance* step (doc 10 §2).
 */

import type {
  Charge,
  ConnectStatus,
  Flow,
  PausedReason,
  PaymentMethod,
  Standing,
} from "@ever-pay/api-client/types";
import { formatInstant, formatMoney } from "./format";

/** The promise on `stripe_direct`, worded exactly (doc 11 C35; never "what you see, you have"). */
export const PAYEE_PROMISE =
  "Every second is billed to the payer and lands in your own Stripe account.";

/** The ticker's help text: rounding down, and that a bank can reverse a charge. */
export const EARNED_HELP =
  "Earned is what the payer owes for the seconds worked so far. It rounds down to the cent, so the screen never shows a cent before it is earned. A client's bank can still reverse a charge under card and bank-debit rules, as for any business that accepts payments.";

/** Doc 10 §2's onboarding, three lines. */
export const PAYEE_ONBOARDING = [
  "Every second you work is charged to your client.",
  "It lands in your own Stripe account.",
  "If a charge fails, your number stops until it is fixed — what you have earned stays earned.",
] as const;

export const STRIPE_DASHBOARD_LINE =
  "Payouts, instant payouts, disputes and tax forms are in your Stripe dashboard.";

export const PROVIDER_FIGURES_NOTE = "Stripe's own figures for your account, mirrored here.";

export function possessive(name: string): string {
  return /s$/i.test(name) ? `${name}'` : `${name}'s`;
}

const REASONS: Record<PausedReason, string> = {
  requested: "paused on request",
  charge_failed: "the last charge failed",
  underfunded: "there is not enough money to continue",
  lease_expired: "the timer stopped checking in",
  max_session: "it reached the longest session allowed",
  scheduled: "it is paused on its schedule",
  payee_unavailable: "the payee cannot receive money right now",
  cap_reached: "it reached its cap",
  mandate: "it needs approval under its mandate",
};

export function pausedReasonText(reason: PausedReason | null | undefined): string {
  return reason ? (REASONS[reason] ?? reason.replace(/_/g, " ")) : "paused";
}

export function methodNoun(kind: PaymentMethod["kind"] | null | undefined): string {
  return kind === "us_bank_account" ? "bank account" : "card";
}

/** The pipe's mode in words, for a payee (doc 09 §4's mode label). */
export function payeeModeSentence(
  payerName: string,
  kind: PaymentMethod["kind"] | null | undefined,
): string {
  return kind === "us_bank_account"
    ? `Charged daily by bank debit from ${payerName}; lands in your Stripe account. Bank debits can be returned for 60 days.`
    : `Charged hourly to ${possessive(payerName)} card; lands in your Stripe account.`;
}

/** The cadence in words, for a payer (doc 10 §3). */
export function payerCadenceSentence(kind: PaymentMethod["kind"] | null | undefined): string {
  return kind === "us_bank_account"
    ? "Your bank account is debited once a day for the seconds worked; a debit can be returned for 60 days."
    : "Your card is authorized for the next hour and charged for the seconds worked.";
}

/** What happens when a charge fails, in words. */
export const FAILURE_BEHAVIOUR =
  "If a charge fails, the flow pauses at once; nothing more is charged until the payment method is fixed and the flow is resumed.";

/**
 * The state line shown on every change: *"Paused — Acme's card was declined at 14:02. Resumes
 * when Acme updates the card and presses resume."*
 */
export function flowStateLine(
  flow: Pick<Flow, "status" | "paused_reason" | "closed_at">,
  context: {
    payerName?: string;
    failedCharge?: Charge | null;
    methodKind?: PaymentMethod["kind"] | null;
    /** The payer is reading it: "your card", "when you update". */
    self?: boolean;
  } = {},
): string {
  const payer = context.payerName ?? "The payer";
  if (context.self && flow.status === "paused" && flow.paused_reason === "charge_failed") {
    const noun = methodNoun(context.methodKind);
    const when = context.failedCharge ? ` at ${formatInstant(context.failedCharge.created)}` : "";
    const what = noun === "card" ? "was declined" : "debit failed";
    return `Paused — your ${noun} ${what}${when}. It resumes when you update the ${noun} and press resume.`;
  }
  if (flow.status === "active") return "Running — earning by the second.";
  if (flow.status === "scheduled") return "Scheduled — it starts at its start time.";
  if (flow.status === "frozen") {
    return "Frozen for review — nothing is charged or paid while it is reviewed.";
  }
  if (flow.status === "closed") {
    return flow.closed_at ? `Closed at ${formatInstant(flow.closed_at)}.` : "Closed.";
  }
  if (flow.paused_reason === "charge_failed") {
    const noun = methodNoun(context.methodKind);
    const when = context.failedCharge ? ` at ${formatInstant(context.failedCharge.created)}` : "";
    const what = noun === "card" ? "was declined" : "debit failed";
    return `Paused — ${possessive(payer)} ${noun} ${what}${when}. Resumes when ${payer} updates the ${noun} and presses resume.`;
  }
  return `Paused — ${pausedReasonText(flow.paused_reason)}.`;
}

export function standingText(standing: Standing): string {
  switch (standing) {
    case "can_receive":
      return "Can receive";
    case "needs_connect":
      return "Needs to connect Stripe";
    case "needs_attention":
      return "Stripe needs attention";
    case "restricted":
      return "Restricted";
    default:
      return standing;
  }
}

export function connectStatusText(status: ConnectStatus): string {
  switch (status) {
    case "connected":
      return "Connected";
    case "needs_connect":
      return "Not connected";
    case "needs_attention":
      return "Needs attention";
    case "disconnected":
      return "Disconnected";
    default:
      return status;
  }
}

export function chargeKindText(kind: Charge["kind"]): string {
  switch (kind) {
    case "authorize":
      return "Authorization";
    case "capture":
      return "Capture";
    case "charge":
      return "Charge";
    case "refund":
      return "Refund";
    default:
      return kind;
  }
}

export function chargeStatusText(status: Charge["status"]): string {
  switch (status) {
    case "pending":
      return "Pending";
    case "succeeded":
      return "Succeeded";
    case "failed":
      return "Failed";
    case "canceled":
      return "Canceled";
    default:
      return status;
  }
}

const BRANDS: Record<string, string> = {
  visa: "Visa",
  mastercard: "Mastercard",
  amex: "American Express",
  discover: "Discover",
};

/** `Visa ending 4242`, `Bank account ending 6789`. */
export function methodLabel(pm: Pick<PaymentMethod, "kind" | "brand" | "last4">): string {
  if (pm.kind === "us_bank_account") {
    return `${pm.brand ? `${pm.brand} ` : "Bank account "}ending ${pm.last4}`;
  }
  const brand = pm.brand ? (BRANDS[pm.brand.toLowerCase()] ?? pm.brand) : "Card";
  return `${brand} ending ${pm.last4}`;
}

/** `next charge: $120.00 at 15:00` */
export function nextChargeText(
  next: { at: string; amount: { amount: string; currency: string } } | null,
): string {
  return next ? `${formatMoney(next.amount)} at ${formatInstant(next.at)}` : "None scheduled";
}
