// SPDX-License-Identifier: Apache-2.0
/** A month's statement — hours by flow and rate — with a CSV download (doc 10 §2). */

import type { Charge, Flow } from "@ever-pay/api-client/types";
import { Button, formatMinor, Section, Select, Table } from "@ever-pay/kit";
import { buildStatement, hoursText, statementCsv } from "@ever-pay/widgets";
import { createMemo, createSignal } from "solid-js";

function months(count: number): { value: string; label: string }[] {
  const out: { value: string; label: string }[] = [];
  const d = new Date();
  d.setDate(1);
  for (let i = 0; i < count; i++) {
    const value = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
    out.push({ value, label: d.toLocaleDateString(undefined, { month: "long", year: "numeric" }) });
    d.setMonth(d.getMonth() - 1);
  }
  return out;
}

export function StatementSection(props: {
  party: string;
  charges: Charge[];
  flows: Flow[];
  counterparty: (c: Charge) => string;
}) {
  const options = months(12);
  const [window, setWindow] = createSignal(options[0]?.value ?? "");
  const statement = createMemo(() =>
    buildStatement(
      window(),
      props.charges,
      new Map(props.flows.map((f) => [f.id, f])),
      props.counterparty,
    ),
  );
  const download = () => {
    const url = URL.createObjectURL(new Blob([statementCsv(statement())], { type: "text/csv" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = `ever-pay-statement-${props.party}-${window()}.csv`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  };
  return (
    <Section
      title="Statement"
      description="Hours by flow and rate for a month, in your time zone."
      actions={
        <div class="flex items-end gap-2">
          <Select
            label="Month"
            hideLabel
            value={window()}
            onChange={setWindow}
            options={options}
            class="w-44"
          />
          <Button variant="secondary" onClick={download}>
            Download CSV
          </Button>
        </div>
      }
    >
      <Table
        caption="Hours by flow and rate"
        rows={statement().lines}
        rowKey={(l) => l.flow}
        empty={
          <p class="py-6 text-center text-sm text-muted-foreground">No charges in this month.</p>
        }
        columns={[
          { header: "With", cell: (l) => l.counterparty },
          { header: "Rate", cell: (l) => <span class="money">{l.rate}</span> },
          { header: "Time", numeric: true, cell: (l) => hoursText(l.seconds) },
          { header: "Charges", numeric: true, cell: (l) => String(l.charges) },
          {
            header: "Charged",
            numeric: true,
            cell: (l) => formatMinor(l.amountMinor, statement().currency),
          },
        ]}
      />
      <p class="money mt-3 text-right text-sm">
        Total {hoursText(statement().totalSeconds)} ·{" "}
        {formatMinor(statement().totalMinor, statement().currency)}
      </p>
    </Section>
  );
}
