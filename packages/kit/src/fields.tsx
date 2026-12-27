// SPDX-License-Identifier: Apache-2.0
/** Form controls on Kobalte (labels, descriptions and errors wired for assistive tech). */

import { Select as KSelect } from "@kobalte/core/select";
import { TextField as KTextField } from "@kobalte/core/text-field";
import { For, type JSX, Show, splitProps } from "solid-js";
import { cn } from "./cn";

const field =
  "w-full rounded-lg border border-input bg-card px-3 text-sm text-foreground placeholder:text-subtle-foreground transition-colors hover:border-border-strong focus:border-primary focus:outline-none focus:ring-2 focus:ring-ring disabled:cursor-not-allowed disabled:opacity-50 data-[invalid]:border-destructive";

export function TextField(props: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  name?: string;
  type?: "text" | "email" | "url" | "number" | "password" | "datetime-local" | "search";
  placeholder?: string;
  description?: JSX.Element;
  error?: string | null;
  required?: boolean;
  disabled?: boolean;
  multiline?: boolean;
  autocomplete?: string;
  inputMode?: "text" | "numeric" | "decimal" | "email" | "url";
  class?: string;
  inputClass?: string;
  hideLabel?: boolean;
}) {
  return (
    <KTextField
      class={cn("space-y-1.5", props.class)}
      value={props.value}
      onChange={props.onChange}
      name={props.name}
      required={props.required}
      disabled={props.disabled}
      validationState={props.error ? "invalid" : "valid"}
    >
      <KTextField.Label
        class={cn("block text-xs font-medium text-foreground", props.hideLabel && "sr-only")}
      >
        {props.label}
      </KTextField.Label>
      <Show
        when={props.multiline}
        fallback={
          <KTextField.Input
            type={props.type ?? "text"}
            placeholder={props.placeholder}
            autocomplete={props.autocomplete}
            inputMode={props.inputMode}
            class={cn(field, "h-9", props.inputClass)}
          />
        }
      >
        <KTextField.TextArea
          placeholder={props.placeholder}
          class={cn(field, "min-h-20 py-2", props.inputClass)}
        />
      </Show>
      <Show when={props.description && !props.error}>
        <KTextField.Description class="text-xs text-muted-foreground">
          {props.description}
        </KTextField.Description>
      </Show>
      <KTextField.ErrorMessage class="text-xs text-destructive">
        {props.error}
      </KTextField.ErrorMessage>
    </KTextField>
  );
}

export interface SelectOption {
  value: string;
  label: string;
  description?: string;
  disabled?: boolean;
}

export function Select(props: {
  label: string;
  value: string | null;
  onChange: (value: string) => void;
  options: SelectOption[];
  placeholder?: string;
  description?: JSX.Element;
  error?: string | null;
  disabled?: boolean;
  class?: string;
  hideLabel?: boolean;
}) {
  const selected = () => props.options.find((o) => o.value === props.value) ?? null;
  return (
    <KSelect<SelectOption>
      class={cn("space-y-1.5", props.class)}
      options={props.options}
      optionValue="value"
      optionTextValue="label"
      optionDisabled="disabled"
      value={selected()}
      onChange={(option) => option && props.onChange(option.value)}
      disabled={props.disabled}
      placeholder={props.placeholder ?? "Choose…"}
      validationState={props.error ? "invalid" : "valid"}
      itemComponent={(item) => (
        <KSelect.Item
          item={item.item}
          class="flex cursor-pointer flex-col rounded-sm px-2 py-1.5 text-sm outline-none data-[disabled]:cursor-not-allowed data-[highlighted]:bg-surface-secondary data-[disabled]:opacity-50"
        >
          <KSelect.ItemLabel>{item.item.rawValue.label}</KSelect.ItemLabel>
          <Show when={item.item.rawValue.description}>
            <KSelect.ItemDescription class="text-xs text-muted-foreground">
              {item.item.rawValue.description}
            </KSelect.ItemDescription>
          </Show>
        </KSelect.Item>
      )}
    >
      <KSelect.Label class={cn("block text-xs font-medium", props.hideLabel && "sr-only")}>
        {props.label}
      </KSelect.Label>
      <KSelect.Trigger class={cn(field, "flex h-9 items-center justify-between text-left")}>
        <KSelect.Value<SelectOption> class="truncate">
          {(state) => state.selectedOption()?.label}
        </KSelect.Value>
        <KSelect.Icon class="ml-2 text-muted-foreground" aria-hidden="true">
          ▾
        </KSelect.Icon>
      </KSelect.Trigger>
      <Show when={props.description && !props.error}>
        <KSelect.Description class="text-xs text-muted-foreground">
          {props.description}
        </KSelect.Description>
      </Show>
      <KSelect.ErrorMessage class="text-xs text-destructive">{props.error}</KSelect.ErrorMessage>
      <KSelect.Portal>
        <KSelect.Content class="z-50 max-h-80 overflow-auto rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-lg">
          <KSelect.Listbox class="outline-none" />
        </KSelect.Content>
      </KSelect.Portal>
    </KSelect>
  );
}

/** A native checkbox with its label. */
export function Checkbox(props: {
  label: JSX.Element;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  description?: JSX.Element;
  class?: string;
}) {
  return (
    <label
      class={cn(
        "flex cursor-pointer items-start gap-2 text-sm",
        props.disabled && "cursor-not-allowed opacity-60",
        props.class,
      )}
    >
      <input
        type="checkbox"
        class="mt-0.5 h-4 w-4 accent-[var(--primary)]"
        checked={props.checked}
        disabled={props.disabled}
        onChange={(e) => props.onChange(e.currentTarget.checked)}
      />
      <span>
        {props.label}
        <Show when={props.description}>
          <span class="block text-xs text-muted-foreground">{props.description}</span>
        </Show>
      </span>
    </label>
  );
}

/** A group of radio buttons, each with an optional description. */
export function RadioGroup(props: {
  legend: string;
  name: string;
  value: string;
  onChange: (value: string) => void;
  options: SelectOption[];
  class?: string;
}) {
  return (
    <fieldset class={cn("space-y-2", props.class)}>
      <legend class="mb-1 text-xs font-medium">{props.legend}</legend>
      <For each={props.options}>
        {(option) => (
          <label
            class={cn(
              "flex cursor-pointer items-start gap-2 text-sm",
              option.disabled && "cursor-not-allowed opacity-60",
            )}
          >
            <input
              type="radio"
              class="mt-0.5 h-4 w-4 accent-[var(--primary)]"
              name={props.name}
              value={option.value}
              checked={props.value === option.value}
              disabled={option.disabled}
              onChange={() => props.onChange(option.value)}
            />
            <span>
              {option.label}
              <Show when={option.description}>
                <span class="block text-xs text-muted-foreground">{option.description}</span>
              </Show>
            </span>
          </label>
        )}
      </For>
    </fieldset>
  );
}

/** A plain `<form>` that never submits natively. */
export function Form(props: JSX.FormHTMLAttributes<HTMLFormElement> & { onSubmit: () => void }) {
  const [local, rest] = splitProps(props, ["onSubmit", "class"]);
  return (
    <form
      class={cn("space-y-4", local.class)}
      onSubmit={(e) => {
        e.preventDefault();
        local.onSubmit();
      }}
      {...rest}
    />
  );
}
