// SPDX-License-Identifier: Apache-2.0
import { Dialog as KDialog } from "@kobalte/core/dialog";
import { Tabs as KTabs } from "@kobalte/core/tabs";
import { For, type JSX, Show } from "solid-js";
import { cn } from "./cn";

export function Dialog(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  children?: JSX.Element;
  footer?: JSX.Element;
  class?: string;
}) {
  return (
    <KDialog open={props.open} onOpenChange={props.onOpenChange}>
      <KDialog.Portal>
        <KDialog.Overlay class="fixed inset-0 z-50 bg-black/60" />
        <div class="fixed inset-0 z-50 flex items-center justify-center p-4">
          <KDialog.Content
            class={cn(
              "max-h-[90vh] w-full max-w-lg overflow-auto rounded-lg border border-border bg-popover p-6 text-popover-foreground shadow-xl",
              props.class,
            )}
          >
            <div class="flex items-start justify-between gap-4">
              <div>
                <KDialog.Title class="text-lg font-semibold">{props.title}</KDialog.Title>
                <Show when={props.description}>
                  <KDialog.Description class="mt-1 text-sm text-muted-foreground">
                    {props.description}
                  </KDialog.Description>
                </Show>
              </div>
              <KDialog.CloseButton
                class="rounded-md px-2 py-1 text-muted-foreground hover:bg-surface-secondary"
                aria-label="Close"
              >
                ×
              </KDialog.CloseButton>
            </div>
            <div class="mt-4">{props.children}</div>
            <Show when={props.footer}>
              <div class="mt-6 flex flex-wrap justify-end gap-3">{props.footer}</div>
            </Show>
          </KDialog.Content>
        </div>
      </KDialog.Portal>
    </KDialog>
  );
}

export interface TabItem {
  value: string;
  label: string;
}

export function Tabs(props: {
  value: string;
  onChange: (value: string) => void;
  tabs: TabItem[];
  children?: JSX.Element;
  label?: string;
  class?: string;
}) {
  return (
    <KTabs value={props.value} onChange={props.onChange} class={props.class}>
      <KTabs.List aria-label={props.label} class="mb-4 flex flex-wrap gap-1 border-b border-border">
        <For each={props.tabs}>
          {(tab) => (
            <KTabs.Trigger
              value={tab.value}
              class="-mb-px border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring data-[selected]:border-primary data-[selected]:text-foreground"
            >
              {tab.label}
            </KTabs.Trigger>
          )}
        </For>
      </KTabs.List>
      {props.children}
    </KTabs>
  );
}

export const TabPanel = KTabs.Content;

/** A two-or-three-way choice shown as one control (test / live). */
export function Segmented(props: {
  label: string;
  value: string;
  options: TabItem[];
  onChange: (value: string) => void;
  disabled?: boolean;
}) {
  // Native radios (arrow keys move between them), drawn as a segmented control.
  const name = `seg-${props.label.replace(/\W+/g, "-").toLowerCase()}`;
  return (
    <fieldset class="inline-flex rounded-lg border-0 bg-surface-secondary p-0.5">
      <legend class="sr-only">{props.label}</legend>
      <For each={props.options}>
        {(option) => (
          <label
            class={cn(
              "cursor-pointer rounded-md px-3 py-1 text-xs font-medium text-muted-foreground has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-ring",
              props.value === option.value && "bg-background text-foreground shadow-sm",
              props.disabled && "cursor-not-allowed opacity-50",
            )}
          >
            <input
              type="radio"
              class="sr-only"
              name={name}
              value={option.value}
              checked={props.value === option.value}
              disabled={props.disabled}
              onChange={() => props.value !== option.value && props.onChange(option.value)}
            />
            {option.label}
          </label>
        )}
      </For>
    </fieldset>
  );
}
