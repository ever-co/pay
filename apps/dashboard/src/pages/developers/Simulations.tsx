// SPDX-License-Identifier: Apache-2.0
/**
 * Simulations (test mode only) fabricate the outside world: make a charge succeed, fail or be
 * disputed, or make a reservation's next capture decline. Each is a POST, like every money action.
 */

import { listAll } from "@ever-pay/api-client";
import type { Reservation } from "@ever-pay/api-client/types";
import {
  Alert,
  Button,
  chargeKindText,
  InstantText,
  Loaded,
  MoneyText,
  Section,
  Table,
} from "@ever-pay/kit";
import { Show } from "solid-js";
import { ChargeStatusBadge } from "../../components/common";
import { createAction } from "../../lib/actions";
import { api } from "../../lib/api";
import { useRefresh } from "../../lib/live";
import { useDirectory } from "../../lib/names";
import { useLoad, useSession } from "../../lib/session";

export function Simulations() {
  const session = useSession();
  const names = useDirectory();
  const [charges, { refetch }] = useLoad(() => api.charges.list({ limit: 25 }));
  const [reservations, { refetch: refetchReservations }] = useLoad<Reservation[]>(async () => {
    const payers = await listAll((cursor) => api.payers.list({ limit: 100, cursor }), 200);
    const lists = await Promise.all(
      payers.map((p) =>
        api.payers.reservations(p.id, { limit: 20 }).then(
          (l) => l.data,
          () => [],
        ),
      ),
    );
    return lists.flat().filter((r) => r.status === "active");
  });
  useRefresh(() => {
    void refetch();
    void refetchReservations();
  });

  const simulate = createAction(
    (key, id: string, outcome: "succeed" | "fail" | "dispute") =>
      api.simulations.charge(id, outcome, { idempotencyKey: key }),
    { success: "Simulated", failure: "Could not simulate" },
  );
  const decline = createAction(
    (key, id: string) => api.simulations.declineNextCapture(id, { idempotencyKey: key }),
    {
      success: "The next capture on this reservation will decline",
      failure: "Could not simulate",
    },
  );

  return (
    <Show
      when={!session.livemode()}
      fallback={
        <Alert tone="info">
          Simulations are for test mode. Switch to test at the top of the page.
        </Alert>
      }
    >
      <Section
        title="Charges"
        description="Pick an outcome for a charge; a failure pauses its flow at once, as in live."
      >
        <Loaded resource={charges} subject="charges" onRetry={() => void refetch()}>
          {(list) => (
            <Table
              caption="Recent charges"
              rows={list().data}
              rowKey={(c) => c.id}
              empty={
                <p class="py-6 text-center text-sm text-muted-foreground">
                  No charges yet. Open a flow first.
                </p>
              }
              columns={[
                { header: "When", cell: (c) => <InstantText value={c.created} /> },
                {
                  header: "Who",
                  cell: (c) => `${names.payerName(c.payer)} → ${names.payeeName(c.payee)}`,
                },
                { header: "What", cell: (c) => chargeKindText(c.kind) },
                { header: "Amount", numeric: true, cell: (c) => <MoneyText money={c.amount} /> },
                { header: "Status", cell: (c) => <ChargeStatusBadge status={c.status} /> },
                {
                  header: "Simulate",
                  cell: (c) => (
                    <div class="flex flex-wrap gap-1">
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={simulate.busy()}
                        onClick={async () =>
                          (await simulate.act(c.id, "succeed")) && void refetch()
                        }
                      >
                        Succeed
                      </Button>
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={simulate.busy()}
                        onClick={async () => (await simulate.act(c.id, "fail")) && void refetch()}
                      >
                        Fail
                      </Button>
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={simulate.busy()}
                        onClick={async () =>
                          (await simulate.act(c.id, "dispute")) && void refetch()
                        }
                      >
                        Dispute
                      </Button>
                    </div>
                  ),
                },
              ]}
            />
          )}
        </Loaded>
      </Section>
      <Section
        title="Reservations"
        description="Authorizations held for a running block. Make the next capture decline to see the flow pause."
      >
        <Loaded
          resource={reservations}
          subject="reservations"
          onRetry={() => void refetchReservations()}
        >
          {(list) => (
            <Table
              caption="Active reservations"
              rows={list()}
              rowKey={(r) => r.id}
              empty={
                <p class="py-6 text-center text-sm text-muted-foreground">
                  No active reservations.
                </p>
              }
              columns={[
                { header: "Payer", cell: (r) => names.payerName(r.payer) },
                { header: "Amount", numeric: true, cell: (r) => <MoneyText money={r.amount} /> },
                { header: "Expires", cell: (r) => <InstantText value={r.expires_at} /> },
                {
                  header: "Simulate",
                  cell: (r) => (
                    <Button
                      size="sm"
                      variant="secondary"
                      loading={decline.busy()}
                      onClick={() => void decline.act(r.id)}
                    >
                      Decline next capture
                    </Button>
                  ),
                },
              ]}
            />
          )}
        </Loaded>
      </Section>
    </Show>
  );
}
