// SPDX-License-Identifier: Apache-2.0
/**
 * Money actions: plain HTTPS POSTs (never over the stream), each with its own idempotency key
 * held for the life of the click, so a retried click never acts twice.
 */

import { newIdempotencyKey, problemMessage } from "@ever-pay/api-client";
import { toast } from "@ever-pay/kit";
import { createSignal } from "solid-js";

/**
 * Wraps an action: `busy` while it runs; the same idempotency key on a retry after a network
 * failure; a toast with the outcome. Returns the result, or `undefined` when it failed.
 */
export function createAction<A extends unknown[], R>(
  run: (key: string, ...args: A) => Promise<R>,
  messages: { success?: string | ((result: R) => string); failure: string },
) {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<unknown>(null);
  let key = newIdempotencyKey();
  const act = async (...args: A): Promise<R | undefined> => {
    setBusy(true);
    setError(null);
    try {
      const result = await run(key, ...args);
      key = newIdempotencyKey();
      if (messages.success) {
        toast(
          typeof messages.success === "function" ? messages.success(result) : messages.success,
          {
            tone: "success",
          },
        );
      }
      return result;
    } catch (e) {
      // An unreachable server keeps the key, so pressing again replays rather than repeats.
      const unreachable = (e as { status?: number }).status === 0;
      if (!unreachable) key = newIdempotencyKey();
      setError(e);
      toast(messages.failure, { description: problemMessage(e), tone: "danger" });
      return undefined;
    } finally {
      setBusy(false);
    }
  };
  return { act, busy, error };
}

/** Copies text, with a toast. */
export async function copyText(text: string, what = "Copied"): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast(what, { tone: "success" });
  } catch {
    toast("Could not copy", {
      description: "Select the text and copy it yourself.",
      tone: "danger",
    });
  }
}
