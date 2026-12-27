// SPDX-License-Identifier: Apache-2.0
import type { Payee } from "@ever-pay/api-client/types";
import {
  Badge,
  Button,
  connectStatusText,
  Dialog,
  Form,
  InstantText,
  Loaded,
  LoadMore,
  PageHeader,
  Section,
  standingText,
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

export default function Payees() {
  const list = usePaged<Payee>((cursor) => api.payees.list({ limit: 50, cursor }));
  useRefresh(list.refetch, (e) => e.type.startsWith("payee."));
  const navigate = useNavigate();
  const [open, setOpen] = createSignal(false);
  const [name, setName] = createSignal("");
  const [email, setEmail] = createSignal("");
  const [external, setExternal] = createSignal("");
  const [country, setCountry] = createSignal("US");
  const create = createAction(
    (key) =>
      api.payees.create(
        {
          name: name().trim(),
          email: email().trim() || undefined,
          external_id: external().trim() || undefined,
          country: country().trim() || undefined,
        },
        { idempotencyKey: key },
      ),
    { success: (p) => `${p.name} added`, failure: "Could not add the payee" },
  );

  return (
    <div>
      <PageHeader
        title="Payees"
        description="The people and businesses paid by the second. Each connects their own Stripe account."
        eyebrow={<LiveNote />}
        actions={<Button onClick={() => setOpen(true)}>Add a payee</Button>}
      />
      <Section title="All payees">
        <Loaded resource={list.first} subject="payees" onRetry={list.refetch}>
          {() => (
            <>
              <Table
                caption="Payees"
                rows={list.items()}
                rowKey={(p) => p.id}
                href={(p) => `/payees/${p.id}`}
                empty={
                  <p class="py-6 text-center text-sm text-muted-foreground">
                    No payees yet. Add one to start.
                  </p>
                }
                columns={[
                  { header: "Name", cell: (p) => p.name },
                  { header: "Email", wide: true, cell: (p) => p.email ?? "—" },
                  {
                    header: "Stripe",
                    cell: (p) => (
                      <Badge tone={p.connect.status === "connected" ? "success" : "warning"}>
                        {connectStatusText(p.connect.status)}
                      </Badge>
                    ),
                  },
                  { header: "Standing", wide: true, cell: (p) => standingText(p.standing) },
                  { header: "Added", wide: true, cell: (p) => <InstantText value={p.created} /> },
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
        title="Add a payee"
        description="They connect their own Stripe account next; until then flows to them are refused."
      >
        <Form
          onSubmit={async () => {
            const p = await create.act();
            if (p) {
              setOpen(false);
              navigate(`/payees/${p.id}`);
            }
          }}
        >
          <TextField label="Name" value={name()} onChange={setName} required />
          <TextField label="Email" type="email" value={email()} onChange={setEmail} />
          <TextField label="Your reference (optional)" value={external()} onChange={setExternal} />
          <TextField
            label="Country"
            value={country()}
            onChange={setCountry}
            description="Two letters, ISO 3166 (US)."
          />
          <div class="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button type="submit" loading={create.busy()} disabled={!name().trim()}>
              Add payee
            </Button>
          </div>
        </Form>
      </Dialog>
    </div>
  );
}
