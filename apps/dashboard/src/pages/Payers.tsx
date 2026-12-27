// SPDX-License-Identifier: Apache-2.0
import type { Payer } from "@ever-pay/api-client/types";
import {
  Button,
  Dialog,
  Form,
  Loaded,
  LoadMore,
  MoneyText,
  methodLabel,
  nextChargeText,
  PageHeader,
  Section,
  Table,
  TextField,
} from "@ever-pay/kit";
import { useNavigate } from "@solidjs/router";
import { createSignal } from "solid-js";
import { LiveNote } from "../components/common";
import { createAction } from "../lib/actions";
import { api } from "../lib/api";
import { useRefresh } from "../lib/live";
import { usePaged } from "../lib/paged";

export default function Payers() {
  const list = usePaged<Payer>((cursor) => api.payers.list({ limit: 50, cursor }));
  useRefresh(list.refetch, (e) => e.type.startsWith("payer.") || e.type.startsWith("charge."));
  const navigate = useNavigate();
  const [open, setOpen] = createSignal(false);
  const [name, setName] = createSignal("");
  const [email, setEmail] = createSignal("");
  const [external, setExternal] = createSignal("");
  const create = createAction(
    (key) =>
      api.payers.create(
        {
          name: name().trim(),
          email: email().trim() || undefined,
          external_id: external().trim() || undefined,
        },
        { idempotencyKey: key },
      ),
    { success: (p) => `${p.name} added`, failure: "Could not add the payer" },
  );

  return (
    <div>
      <PageHeader
        title="Payers"
        description="The clients who pay for time. Each saves a card or bank account once."
        eyebrow={<LiveNote />}
        actions={<Button onClick={() => setOpen(true)}>Add a payer</Button>}
      />
      <Section title="All payers">
        <Loaded resource={list.first} subject="payers" onRetry={list.refetch}>
          {() => (
            <>
              <Table
                caption="Payers"
                rows={list.items()}
                rowKey={(p) => p.id}
                href={(p) => `/payers/${p.id}`}
                empty={<p class="py-6 text-center text-sm text-muted-foreground">No payers yet.</p>}
                columns={[
                  { header: "Name", cell: (p) => p.name },
                  {
                    header: "Payment method",
                    cell: (p) => {
                      const pm = p.payment_methods.find((m) => m.status === "active");
                      return pm ? methodLabel(pm) : <span class="text-warning">None saved</span>;
                    },
                  },
                  {
                    header: "Next charge",
                    cell: (p) => <span class="money">{nextChargeText(p.charges.next)}</span>,
                  },
                  {
                    header: "Charged today",
                    numeric: true,
                    wide: true,
                    cell: (p) => <MoneyText money={p.charges.today} />,
                  },
                  {
                    header: "This week",
                    numeric: true,
                    wide: true,
                    cell: (p) => <MoneyText money={p.charges.this_week} />,
                  },
                ]}
              />
              <LoadMore hasMore={list.hasMore()} loading={list.loading()} onMore={list.more} />
            </>
          )}
        </Loaded>
      </Section>

      <Dialog
        open={open()}
        onOpenChange={setOpen}
        title="Add a payer"
        description="They save a payment method next, on a secure page."
      >
        <Form
          onSubmit={async () => {
            const p = await create.act();
            if (p) {
              setOpen(false);
              navigate(`/payers/${p.id}`);
            }
          }}
        >
          <TextField label="Name" value={name()} onChange={setName} required />
          <TextField label="Email" type="email" value={email()} onChange={setEmail} />
          <TextField label="Your reference (optional)" value={external()} onChange={setExternal} />
          <div class="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button type="submit" loading={create.busy()} disabled={!name().trim()}>
              Add payer
            </Button>
          </div>
        </Form>
      </Dialog>
    </div>
  );
}
