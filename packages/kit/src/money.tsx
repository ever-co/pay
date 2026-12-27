// SPDX-License-Identifier: Apache-2.0
/** Money and time on screen: tabular numerals, reserved width, the viewer's locale. */

import type { FeeRate, Rate } from "@ever-pay/api-client/types";
import { Show } from "solid-js";
import { cn } from "./cn";
import {
  formatAsOf,
  formatFeeParts,
  formatInstant,
  formatMinor,
  formatMoney,
  formatRate,
} from "./format";

/** An amount, from `Money`, `{amount, currency}` or minor units. */
export function MoneyText(props: {
  money?: { amount: string; currency: string } | null;
  minor?: bigint | null;
  currency?: string;
  class?: string;
}) {
  const text = () =>
    props.minor !== undefined && props.minor !== null && props.currency
      ? formatMinor(props.minor, props.currency)
      : formatMoney(props.money);
  return <span class={cn("money", props.class)}>{text()}</span>;
}

export function RateText(props: { rate: Rate | null | undefined; class?: string }) {
  return <span class={cn("money", props.class)}>{formatRate(props.rate ?? null)}</span>;
}

/** A fee as money per second and per hour — the only way a fee is ever shown. */
export function FeeText(props: { fee: FeeRate | null | undefined; class?: string }) {
  return (
    <Show when={props.fee} fallback={<span class={props.class}>None</span>}>
      {(fee) => {
        const parts = () => formatFeeParts(fee());
        return (
          <span class={cn("money", props.class)}>
            {parts().perSecond}
            <span class="text-muted-foreground"> · </span>
            {parts().perHour}
          </span>
        );
      }}
    </Show>
  );
}

export function InstantText(props: { value: string | null | undefined; class?: string }) {
  return (
    <Show when={props.value} fallback={<span class={props.class}>—</span>}>
      {(value) => (
        <time class={cn("money", props.class)} datetime={value()} title={value()}>
          {formatInstant(value())}
        </time>
      )}
    </Show>
  );
}

/** "as of 14:32", for figures that are not live. */
export function AsOf(props: { value: string | number; class?: string }) {
  return (
    <span class={cn("text-xs text-muted-foreground", props.class)}>{formatAsOf(props.value)}</span>
  );
}
