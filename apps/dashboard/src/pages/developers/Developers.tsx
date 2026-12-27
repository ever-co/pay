// SPDX-License-Identifier: Apache-2.0
/** The developer area: keys, webhooks, the events log, test clocks and simulations. */

import { PageHeader } from "@ever-pay/kit";
import { A, useParams } from "@solidjs/router";
import { For, Match, Switch } from "solid-js";
import { ApiKeys } from "./ApiKeys";
import { Events } from "./Events";
import { Simulations } from "./Simulations";
import { TestClocks } from "./TestClocks";
import { Webhooks } from "./Webhooks";

const TABS = [
  { id: "keys", label: "API keys" },
  { id: "webhooks", label: "Webhooks" },
  { id: "events", label: "Events" },
  { id: "test-clocks", label: "Test clocks" },
  { id: "simulations", label: "Simulations" },
];

export default function Developers() {
  const params = useParams();
  const tab = () => params.tab ?? "keys";
  return (
    <div>
      <PageHeader
        title="Developers"
        description="Keys, webhooks and events for your integration; test clocks and simulations to watch a month of streaming in seconds."
      />
      <nav aria-label="Developer sections" class="mb-6 flex flex-wrap gap-1 border-b border-border">
        <For each={TABS}>
          {(t) => (
            <A
              href={`/developers/${t.id}`}
              class="-mb-px border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-foreground"
              activeClass="!border-primary !text-foreground"
              aria-current={tab() === t.id ? "page" : undefined}
              end
            >
              {t.label}
            </A>
          )}
        </For>
      </nav>
      <Switch fallback={<ApiKeys />}>
        <Match when={tab() === "webhooks"}>
          <Webhooks />
        </Match>
        <Match when={tab() === "events"}>
          <Events />
        </Match>
        <Match when={tab() === "test-clocks"}>
          <TestClocks />
        </Match>
        <Match when={tab() === "simulations"}>
          <Simulations />
        </Match>
      </Switch>
    </div>
  );
}
