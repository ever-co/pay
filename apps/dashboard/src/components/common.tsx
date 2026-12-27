// SPDX-License-Identifier: Apache-2.0
/** Small pieces every page uses: the live note, confirm dialogs, the show-once secret. */

import { Badge, Button, Dialog, formatAsOf, TextField } from "@ever-pay/kit";
import { createSignal, type JSX, Show } from "solid-js";
import { copyText } from "../lib/actions";
import { asOf, isLive, liveStatus } from "../lib/live";

/** "Live" while the stream is up; "as of 14:32 · reconnecting" while it is down. */
export function LiveNote(props: { class?: string }) {
  return (
    <span class={props.class} role="status">
      <Show
        when={isLive()}
        fallback={
          <span class="text-xs text-muted-foreground">
            <Show
              when={liveStatus().state === "connecting" && liveStatus().attempt === 0}
              fallback={
                <>
                  {formatAsOf(asOf())}
                  {liveStatus().fatal ? " · sign in again for live updates" : " · reconnecting"}
                </>
              }
            >
              Connecting…
            </Show>
          </span>
        }
      >
        <Badge tone="success">Live</Badge>
      </Show>
    </span>
  );
}

/** A confirm dialog with an optional reason the other party sees. */
export function ConfirmDialog(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  confirmLabel: string;
  destructive?: boolean;
  withReason?: boolean;
  reasonLabel?: string;
  busy?: boolean;
  onConfirm: (reason: string) => void;
  children?: JSX.Element;
}) {
  const [reason, setReason] = createSignal("");
  return (
    <Dialog
      open={props.open}
      onOpenChange={props.onOpenChange}
      title={props.title}
      description={props.description}
      footer={
        <>
          <Button variant="secondary" onClick={() => props.onOpenChange(false)}>
            Cancel
          </Button>
          <Button
            variant={props.destructive ? "destructive" : "default"}
            loading={props.busy}
            onClick={() => props.onConfirm(reason().trim())}
          >
            {props.confirmLabel}
          </Button>
        </>
      }
    >
      {props.children}
      <Show when={props.withReason}>
        <TextField
          label={props.reasonLabel ?? "Reason (optional; the other party sees it)"}
          value={reason()}
          onChange={setReason}
          multiline
        />
      </Show>
    </Dialog>
  );
}

/** Shows a key or signing secret once, with copy. */
export function SecretOnce(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  secret: string;
  note?: string;
}) {
  return (
    <Dialog
      open={props.open}
      onOpenChange={props.onOpenChange}
      title={props.title}
      description={props.note ?? "Copy it now. It is shown once and cannot be shown again."}
      footer={
        <>
          <Button variant="secondary" onClick={() => void copyText(props.secret, "Copied")}>
            Copy
          </Button>
          <Button onClick={() => props.onOpenChange(false)}>Done</Button>
        </>
      }
    >
      <input
        readOnly
        aria-label={props.title}
        value={props.secret}
        class="money w-full rounded-lg border border-input bg-card px-3 py-2 font-mono text-xs"
        onFocus={(e) => e.currentTarget.select()}
      />
    </Dialog>
  );
}

/** A status badge for a flow. */
export function FlowStatusBadge(props: { status: string }) {
  const tone = () =>
    props.status === "active"
      ? "success"
      : props.status === "paused" || props.status === "frozen"
        ? "warning"
        : "neutral";
  const label = () =>
    ({
      active: "Running",
      paused: "Paused",
      closed: "Closed",
      scheduled: "Scheduled",
      frozen: "Frozen",
    })[props.status] ?? props.status;
  return <Badge tone={tone()}>{label()}</Badge>;
}

export function ChargeStatusBadge(props: { status: string }) {
  const tone = () =>
    props.status === "succeeded"
      ? "success"
      : props.status === "failed"
        ? "danger"
        : props.status === "pending"
          ? "info"
          : "neutral";
  return (
    <Badge tone={tone()}>{props.status.charAt(0).toUpperCase() + props.status.slice(1)}</Badge>
  );
}
