// SPDX-License-Identifier: Apache-2.0
import type { Pipe } from "@ever-pay/api-client/types";
import { Badge, LinkButton, Loaded, PageHeader, Section, Table } from "@ever-pay/kit";
import { api } from "../lib/api";
import { useRefresh } from "../lib/live";
import { usePaged } from "../lib/paged";

export default function Pipes() {
  const list = usePaged<Pipe>((cursor) => api.pipes.list({ limit: 50, cursor }));
  useRefresh(list.refetch, (e) => e.type.startsWith("pipe."));
  return (
    <div>
      <PageHeader
        title="Pipes"
        description="The path a flow's money takes: who holds it (on Stripe direct, nobody but the payee), which rails, and every setting's note."
        actions={<LinkButton href="/pipes/new">New pipe</LinkButton>}
      />
      <Section title="All pipes">
        <Loaded resource={list.first} subject="pipes" onRetry={list.refetch}>
          {() => (
            <Table
              caption="Pipes"
              rows={list.items()}
              rowKey={(p) => p.id}
              href={(p) => `/pipes/${p.id}`}
              columns={[
                { header: "Name", cell: (p) => p.name },
                { header: "Funding", cell: (p) => <code class="text-xs">{p.funding_shape}</code> },
                {
                  header: "Rails",
                  wide: true,
                  cell: (p) => `${p.funding_rail} → ${p.payout_rail}`,
                },
                {
                  header: "Can be used",
                  cell: (p) =>
                    p.usable ? (
                      <Badge tone="success">Yes</Badge>
                    ) : (
                      <Badge tone="warning">Needs {p.flags_required.join(", ") || "a flag"}</Badge>
                    ),
                },
                {
                  header: "Default",
                  cell: (p) => (p.default ? <Badge tone="info">Default</Badge> : ""),
                },
              ]}
            />
          )}
        </Loaded>
      </Section>
    </div>
  );
}
