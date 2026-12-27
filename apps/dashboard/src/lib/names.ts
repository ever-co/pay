// SPDX-License-Identifier: Apache-2.0
/** Payer and payee names for tables that only carry ids (flows, charges). */

import { listAll } from "@ever-pay/api-client";
import type { Payee, Payer, Pipe } from "@ever-pay/api-client/types";
import { api } from "./api";
import { useLoad } from "./session";

export interface Directory {
  payees: Map<string, Payee>;
  payers: Map<string, Payer>;
  pipes: Map<string, Pipe>;
}

export function useDirectory() {
  const [dir, { refetch }] = useLoad<Directory>(async () => {
    const [payees, payers, pipes] = await Promise.all([
      listAll((cursor) => api.payees.list({ limit: 100, cursor })),
      listAll((cursor) => api.payers.list({ limit: 100, cursor })),
      listAll((cursor) => api.pipes.list({ limit: 100, cursor })),
    ]);
    return {
      payees: new Map(payees.map((p) => [p.id, p])),
      payers: new Map(payers.map((p) => [p.id, p])),
      pipes: new Map(pipes.map((p) => [p.id, p])),
    };
  });
  return {
    dir,
    refetch,
    payeeName: (id: string) => dir.latest?.payees.get(id)?.name ?? id,
    payerName: (id: string) => dir.latest?.payers.get(id)?.name ?? id,
    pipeName: (id: string) => dir.latest?.pipes.get(id)?.name ?? id,
  };
}
