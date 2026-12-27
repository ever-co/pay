// SPDX-License-Identifier: Apache-2.0
import { cva, type VariantProps } from "class-variance-authority";
import { type JSX, Show, splitProps } from "solid-js";
import { cn } from "./cn";

// ── Spinner ─────────────────────────────────────────────────────────────────

export function Spinner(props: { class?: string; label?: string }) {
  return (
    <svg
      class={cn("animate-spin text-current", props.class ?? "h-4 w-4")}
      viewBox="0 0 24 24"
      fill="none"
      role={props.label ? "img" : undefined}
      aria-label={props.label}
      aria-hidden={props.label ? undefined : "true"}
    >
      <circle class="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4" />
      <path class="opacity-75" fill="currentColor" d="M4 12a8 8 0 018-8v4a4 4 0 00-4 4H4z" />
    </svg>
  );
}

// ── Button ──────────────────────────────────────────────────────────────────

export const buttonVariants = cva(
  "inline-flex cursor-pointer select-none items-center justify-center gap-2 whitespace-nowrap rounded-md font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50",
  {
    variants: {
      variant: {
        default: "bg-action text-action-foreground hover:bg-action-hover",
        secondary: "border border-border bg-card text-foreground hover:bg-card-hover",
        ghost: "text-foreground hover:bg-surface-secondary",
        destructive: "bg-destructive text-destructive-foreground hover:opacity-90",
        link: "text-primary underline-offset-4 hover:underline",
        brand: "bg-primary text-primary-foreground hover:bg-primary-hover",
      },
      size: {
        sm: "h-8 px-3 text-xs",
        md: "h-9 px-4 text-sm",
        lg: "h-11 px-6 text-base",
        icon: "h-8 w-8 p-0",
      },
    },
    defaultVariants: { variant: "default", size: "md" },
  },
);

export type ButtonProps = JSX.ButtonHTMLAttributes<HTMLButtonElement> &
  VariantProps<typeof buttonVariants> & { loading?: boolean; fullWidth?: boolean };

export function Button(props: ButtonProps) {
  const [local, rest] = splitProps(props, [
    "class",
    "variant",
    "size",
    "loading",
    "fullWidth",
    "children",
    "disabled",
    "type",
  ]);
  return (
    <button
      type={local.type ?? "button"}
      class={cn(
        buttonVariants({ variant: local.variant, size: local.size }),
        local.fullWidth && "w-full",
        local.class,
      )}
      disabled={local.disabled || local.loading}
      aria-busy={local.loading ? "true" : undefined}
      {...rest}
    >
      <Show when={local.loading}>
        <Spinner class="h-3.5 w-3.5" />
      </Show>
      {local.children}
    </button>
  );
}

export type LinkButtonProps = JSX.AnchorHTMLAttributes<HTMLAnchorElement> &
  VariantProps<typeof buttonVariants>;

/** An anchor styled as a button, for navigation. */
export function LinkButton(props: LinkButtonProps) {
  const [local, rest] = splitProps(props, ["class", "variant", "size"]);
  return (
    <a
      class={cn(buttonVariants({ variant: local.variant, size: local.size }), local.class)}
      {...rest}
    />
  );
}

// ── Card ────────────────────────────────────────────────────────────────────

export function Card(props: JSX.HTMLAttributes<HTMLDivElement>) {
  const [local, rest] = splitProps(props, ["class"]);
  return (
    <div
      class={cn("rounded-lg border border-border bg-card text-card-foreground", local.class)}
      {...rest}
    />
  );
}

export function CardHeader(props: JSX.HTMLAttributes<HTMLDivElement>) {
  const [local, rest] = splitProps(props, ["class"]);
  return <div class={cn("flex flex-col gap-1 p-5 pb-3", local.class)} {...rest} />;
}

/** A card heading: an `h2` under the page's `h1`; `level={3}` inside another section. */
export function CardTitle(props: JSX.HTMLAttributes<HTMLHeadingElement> & { level?: 2 | 3 }) {
  const [local, rest] = splitProps(props, ["class", "level"]);
  const classes = () => cn("text-base font-semibold", local.class);
  return local.level === 3 ? (
    <h3 class={classes()} {...rest} />
  ) : (
    <h2 class={classes()} {...rest} />
  );
}

export function CardDescription(props: JSX.HTMLAttributes<HTMLParagraphElement>) {
  const [local, rest] = splitProps(props, ["class"]);
  return <p class={cn("text-sm text-muted-foreground", local.class)} {...rest} />;
}

export function CardContent(props: JSX.HTMLAttributes<HTMLDivElement>) {
  const [local, rest] = splitProps(props, ["class"]);
  return <div class={cn("p-5 pt-0", local.class)} {...rest} />;
}

// ── Badge ───────────────────────────────────────────────────────────────────

export type BadgeTone = "neutral" | "primary" | "success" | "warning" | "danger" | "info";

const badgeTones: Record<BadgeTone, string> = {
  neutral: "bg-surface-secondary text-muted-foreground",
  primary: "bg-primary/10 text-primary",
  success: "bg-success/15 text-success",
  warning: "bg-warning/15 text-warning",
  danger: "bg-destructive/15 text-destructive",
  info: "bg-info/10 text-info",
};

export function Badge(props: { tone?: BadgeTone; class?: string; children: JSX.Element }) {
  return (
    <span
      class={cn(
        "inline-flex items-center gap-1 whitespace-nowrap rounded-full px-2 py-0.5 text-xs font-medium",
        badgeTones[props.tone ?? "neutral"],
        props.class,
      )}
    >
      {props.children}
    </span>
  );
}

// ── Alert ───────────────────────────────────────────────────────────────────

export type AlertTone = "info" | "success" | "warning" | "danger";

const alertTones: Record<AlertTone, string> = {
  info: "border-info/30 bg-info/10",
  success: "border-success/30 bg-success/10",
  warning: "border-warning/40 bg-warning/10",
  danger: "border-destructive/40 bg-destructive/10",
};

export function Alert(props: {
  tone?: AlertTone;
  title?: string;
  children?: JSX.Element;
  class?: string;
  /** `alert` interrupts a screen reader; default `status` for info/success/warning. */
  role?: "alert" | "status" | "note";
}) {
  return (
    <div
      role={props.role ?? (props.tone === "danger" ? "alert" : "status")}
      class={cn(
        "rounded-lg border px-4 py-3 text-sm text-foreground",
        alertTones[props.tone ?? "info"],
        props.class,
      )}
    >
      <Show when={props.title}>
        <p class="font-medium">{props.title}</p>
      </Show>
      {props.children}
    </div>
  );
}

// ── Misc ────────────────────────────────────────────────────────────────────

/** Small-caps section label. */
export function Eyebrow(props: { children: JSX.Element; class?: string }) {
  return (
    <p
      class={cn(
        "text-[11px] font-medium uppercase tracking-wide text-subtle-foreground",
        props.class,
      )}
    >
      {props.children}
    </p>
  );
}

export function Skeleton(props: { class?: string }) {
  return <div class={cn("animate-pulse rounded-md bg-surface-secondary", props.class)} />;
}

export function Separator(props: { class?: string }) {
  return <hr class={cn("h-px w-full shrink-0 border-0 bg-border", props.class)} />;
}

/** A definition list row: label on the left, value on the right. */
export function Detail(props: { label: string; children: JSX.Element; class?: string }) {
  return (
    <div class={cn("flex items-baseline justify-between gap-4 py-1.5 text-sm", props.class)}>
      <dt class="text-muted-foreground">{props.label}</dt>
      <dd class="text-right">{props.children}</dd>
    </div>
  );
}

/** A monospace id with a copy button. */
export function Code(props: { children: JSX.Element; class?: string }) {
  return (
    <code
      class={cn(
        "rounded bg-surface-secondary px-1.5 py-0.5 font-mono text-[12px] text-muted-foreground",
        props.class,
      )}
    >
      {props.children}
    </code>
  );
}
