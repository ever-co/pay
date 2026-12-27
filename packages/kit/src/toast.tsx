// SPDX-License-Identifier: Apache-2.0
/**
 * Toasts confirm what the person just did ("Flow paused"). They never announce money arriving
 * and never propose a money movement (doc 10 §2.1).
 */

import { createSignal, For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import { cn } from "./cn";

export type ToastTone = "info" | "success" | "danger";

interface ToastItem {
  id: number;
  title: string;
  description?: string;
  tone: ToastTone;
}

const [toasts, setToasts] = createSignal<ToastItem[]>([]);
let next = 0;

export function toast(title: string, options: { description?: string; tone?: ToastTone } = {}) {
  const id = ++next;
  setToasts((all) => [
    ...all,
    { id, title, description: options.description, tone: options.tone ?? "info" },
  ]);
  setTimeout(() => setToasts((all) => all.filter((t) => t.id !== id)), 5000);
}

export function dismissToast(id: number) {
  setToasts((all) => all.filter((t) => t.id !== id));
}

/** Mount once in the shell. */
export function Toaster() {
  return (
    <Portal>
      <div
        class="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-80 max-w-[calc(100vw-2rem)] flex-col gap-2"
        aria-live="polite"
        aria-atomic="false"
      >
        <For each={toasts()}>
          {(item) => (
            <div
              class={cn(
                "pointer-events-auto flex items-start justify-between gap-3 rounded-lg border border-border bg-popover px-4 py-3 text-sm text-popover-foreground shadow-lg",
                item.tone === "danger" && "border-destructive/50",
              )}
            >
              <div>
                <p class={cn("font-medium", item.tone === "danger" && "text-destructive")}>
                  {item.title}
                </p>
                <Show when={item.description}>
                  <p class="mt-0.5 text-xs text-muted-foreground">{item.description}</p>
                </Show>
              </div>
              <button
                type="button"
                class="text-muted-foreground hover:text-foreground"
                aria-label="Dismiss"
                onClick={() => dismissToast(item.id)}
              >
                ×
              </button>
            </div>
          )}
        </For>
      </div>
    </Portal>
  );
}
