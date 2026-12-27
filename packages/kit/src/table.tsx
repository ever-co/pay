// SPDX-License-Identifier: Apache-2.0
import { For, type JSX, Show } from "solid-js";
import { cn } from "./cn";

export interface Column<T> {
  header: string;
  cell: (row: T) => JSX.Element;
  /** Right-align (money, counts). */
  numeric?: boolean;
  class?: string;
  /** Hidden below the `sm` breakpoint. */
  wide?: boolean;
}

/**
 * A plain, accessible data table: a real `<table>` with a caption, column headers and, when
 * `href` is given, the first cell as the row's link (keyboard reachable, no click-only rows).
 */
export function Table<T>(props: {
  caption: string;
  columns: Column<T>[];
  rows: T[];
  rowKey: (row: T) => string;
  href?: (row: T) => string;
  empty?: JSX.Element;
  class?: string;
  /** Show the caption visibly (default: screen readers only). */
  showCaption?: boolean;
  /** Pause reordering while the pointer is over the list (doc 10 §6). */
  onPointerInside?: (inside: boolean) => void;
}) {
  return (
    <Show
      when={props.rows.length > 0}
      fallback={
        props.empty ?? (
          <p class="py-6 text-center text-sm text-muted-foreground">Nothing here yet.</p>
        )
      }
    >
      <div
        class={cn("-mx-5 overflow-x-auto", props.class)}
        onPointerEnter={() => props.onPointerInside?.(true)}
        onPointerLeave={() => props.onPointerInside?.(false)}
      >
        <table class="w-full border-collapse text-sm">
          <caption
            class={
              props.showCaption ? "px-5 pb-2 text-left text-xs text-muted-foreground" : "sr-only"
            }
          >
            {props.caption}
          </caption>
          <thead>
            <tr class="border-b border-border">
              <For each={props.columns}>
                {(col) => (
                  <th
                    scope="col"
                    class={cn(
                      "whitespace-nowrap px-5 py-2 text-left text-xs font-medium text-muted-foreground",
                      col.numeric && "text-right",
                      col.wide && "hidden sm:table-cell",
                      col.class,
                    )}
                  >
                    {col.header}
                  </th>
                )}
              </For>
            </tr>
          </thead>
          <tbody>
            <For each={props.rows}>
              {(row) => (
                <tr class="border-b border-border last:border-0 hover:bg-card-hover">
                  <For each={props.columns}>
                    {(col, i) => (
                      <td
                        class={cn(
                          "px-5 py-2.5 align-top",
                          col.numeric && "money text-right",
                          col.wide && "hidden sm:table-cell",
                          col.class,
                        )}
                      >
                        <Show when={i() === 0 && props.href} fallback={col.cell(row)}>
                          {(href) => (
                            <a
                              class="font-medium text-foreground hover:underline"
                              href={href()(row)}
                            >
                              {col.cell(row)}
                            </a>
                          )}
                        </Show>
                      </td>
                    )}
                  </For>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </Show>
  );
}
