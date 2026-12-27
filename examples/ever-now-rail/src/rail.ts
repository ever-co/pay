// SPDX-License-Identifier: Apache-2.0
// The calls Ever Now's `payments-ever-pay` plugin makes (spec 008 FR-080..083), in TypeScript so
// the contract tests read like the plugin. The plugin itself is Rust in ever-co/now and uses
// `ever-pay-client`; the routes, bodies and answers are the same.
//
// MoneyCommand mapping (FR-083):
//   Hold     → the flow's own reserve authorization (or adoptReservation for a checkout hold)
//   Capture  → flows.close (the final checkpoint; the last block captured for exactly what accrued)
//   Settle   → checkpoint fee legs: the seller fee as fees.application, the buyer fee as fees.surcharge
//   Transfer → nothing on a direct pipe (the capture lands in the seller's own account)
//   Payout   → the seller's own Stripe payout, mirrored read-only (payees.payouts)
//   Refund*  → charges.refund

import type EverPay from "@ever-pay/sdk";
import type { Flow, MoneyInput, RateInput } from "@ever-pay/sdk";

/** Ever Now's fees, stated as rates on the slot's rate — never as percentages. */
export interface SlotFees {
  /** The seller fee: an application fee rate taken from the seller's side. */
  sellerFee: RateInput;
  /** The buyer fee: a surcharge rate charged to the buyer on top of the slot rate. */
  buyerFee: RateInput;
  /** Who receives both (Ever Now's fee account). */
  to: string;
}

export interface Slot {
  id: string;
  buyer: string;
  seller: string;
  rate: RateInput;
  startsAt: string;
  endsAt: string;
  cap: MoneyInput;
  fees: SlotFees;
}

/** Connect a seller's own Stripe account: returns the url the seller visits. */
export async function connectSeller(pay: EverPay, seller: string, returnUrl?: string) {
  return pay.payees.connectSession(seller, returnUrl ? { return_url: returnUrl } : {}, {
    idempotencyKey: `now-connect-${seller}`,
  });
}

/** The buyer saves a card once: returns the url of the hosted page. */
export async function saveBuyerCard(pay: EverPay, buyer: string, returnUrl?: string) {
  return pay.payers.setupPaymentMethod(
    buyer,
    { kind: "card", ...(returnUrl ? { return_url: returnUrl } : {}) },
    { idempotencyKey: `now-save-${buyer}` },
  );
}

/** A sold slot becomes a scheduled flow (US1.1): rate, cap, ends_at = slot end, clock time. */
export async function openSlotFlow(pay: EverPay, slot: Slot): Promise<Flow> {
  return pay.flows.open(
    {
      payer: slot.buyer,
      payee: slot.seller,
      rate: slot.rate,
      cap: slot.cap,
      starts_at: slot.startsAt,
      ends_at: slot.endsAt,
      time_source: { kind: "clock" },
      fees: {
        application: { ...slot.fees.sellerFee, to: slot.fees.to },
        surcharge: { ...slot.fees.buyerFee, to: slot.fees.to },
      },
      reference: `slot:${slot.id}`,
      metadata: { ever_now_slot: slot.id },
    },
    { idempotencyKey: `now-slot-${slot.id}` },
  );
}

/** Slot ended (or ended early): close and return the capture made for it. */
export async function endSlot(pay: EverPay, flowId: string) {
  const flow = await pay.flows.close(flowId, { idempotencyKey: `now-end-${flowId}` });
  const charges = await pay.flows.charges(flowId);
  const capture = charges.data.find(
    (c) => (c.kind === "capture" || c.kind === "charge") && c.status === "succeeded",
  );
  return { flow, capture, charges: charges.data };
}

/** Refund a slot's capture (all of it, or `amount`). */
export async function refundSlot(pay: EverPay, chargeId: string, amount?: string) {
  return pay.charges.refund(chargeId, amount ? { amount } : {}, {
    idempotencyKey: `now-refund-${chargeId}-${amount ?? "all"}`,
  });
}
