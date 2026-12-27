// SPDX-License-Identifier: Apache-2.0
/**
 * Stripe.js, loaded from Stripe's own origin only when a hosted page needs it (card and bank
 * details are typed into Stripe's iframe, never into Ever Pay's DOM). The CSP must allow
 * `https://js.stripe.com` for scripts and frames on `/p/save-method/*` (runbook).
 */

/** The parts of Stripe.js the hosted pages use. */
export interface StripeLike {
  elements(options: { clientSecret: string; appearance?: unknown }): StripeElementsLike;
  confirmSetup(options: {
    elements: StripeElementsLike;
    redirect: "if_required";
    confirmParams?: { return_url?: string };
  }): Promise<{ setupIntent?: { id: string; status: string }; error?: { message?: string } }>;
}

export interface StripeElementsLike {
  create(type: "payment", options?: unknown): { mount(el: HTMLElement): void; destroy(): void };
  submit(): Promise<{ error?: { message?: string } }>;
}

declare global {
  interface Window {
    Stripe?: (key: string, options?: { stripeAccount?: string }) => StripeLike;
  }
}

const SRC = "https://js.stripe.com/v3/";
let loading: Promise<void> | null = null;

export function loadStripe(publishableKey: string, account?: string | null): Promise<StripeLike> {
  if (!loading) {
    loading = new Promise<void>((resolve, reject) => {
      if (window.Stripe) return resolve();
      const s = document.createElement("script");
      s.src = SRC;
      s.async = true;
      s.onload = () => resolve();
      s.onerror = () => {
        loading = null;
        reject(new Error("Stripe could not be reached. Check your connection and try again."));
      };
      document.head.appendChild(s);
    });
  }
  return loading.then(() => {
    if (!window.Stripe) throw new Error("Stripe did not load.");
    return window.Stripe(publishableKey, account ? { stripeAccount: account } : undefined);
  });
}
