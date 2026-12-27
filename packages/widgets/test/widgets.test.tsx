// SPDX-License-Identifier: Apache-2.0

import { createClient } from "@ever-pay/api-client";
import { installMock } from "@ever-pay/api-client/mock";
import type { Charge } from "@ever-pay/api-client/types";
import { setLocale } from "@ever-pay/kit/format";
import { render, screen, waitFor } from "@solidjs/testing-library";
import { describe, expect, it } from "vitest";
import { buildStatement, Charges, defineAll, hoursText, statementCsv, Ticker } from "../src/index";
import { TICKER_DEFAULTS } from "../src/ticker";

setLocale("en-US");
installMock({ latencyMs: 0, signedIn: true });
const client = createClient();

describe("statement", () => {
  const charge = (over: Partial<Charge>): Charge => ({
    id: "chg_1",
    object: "charge",
    flow: "flow_1",
    payer: "pyr_1",
    payee: "pye_1",
    pipe: "pipe_1",
    kind: "capture",
    amount: { amount: "120.00", currency: "USD", minor: 12000 },
    application_fee: { amount: "0.60", currency: "USD", minor: 60 },
    rail_cost: null,
    rail_cost_paid_by: null,
    status: "succeeded",
    provider_ref: null,
    block: { from: "2026-10-10T10:00:00.000000000Z", through: "2026-10-10T11:00:00.000000000Z" },
    failure: null,
    created: "2026-10-10T11:00:00.000000000Z",
    ...over,
  });

  it("adds up hours and amounts by flow, exactly", () => {
    const st = buildStatement(
      "2026-10",
      [
        charge({}),
        charge({
          id: "chg_2",
          amount: { amount: "60.00", currency: "USD", minor: 6000 },
          block: {
            from: "2026-10-11T10:00:00.000000000Z",
            through: "2026-10-11T10:30:00.000000000Z",
          },
        }),
        charge({ id: "chg_3", status: "failed" }),
        charge({ id: "chg_4", kind: "authorize" }),
        charge({
          id: "chg_5",
          block: {
            from: "2026-11-02T10:00:00.000000000Z",
            through: "2026-11-02T11:00:00.000000000Z",
          },
        }),
      ],
      new Map([
        [
          "flow_1",
          { id: "flow_1", rate: { amount: "120.00", currency: "USD", per: "hour" as const } },
        ],
      ]),
      () => "Acme Inc.",
    );
    expect(st.lines).toHaveLength(1);
    expect(st.totalMinor).toBe(18000n);
    expect(hoursText(st.totalSeconds)).toBe("1:30:00");
    const csv = statementCsv(st);
    expect(csv).toContain("flow_1,Acme Inc.,120.00 USD per hour,1:30:00,2,180.00");
    expect(csv).not.toContain("%");
  });
});

describe("widgets", () => {
  it("registers every custom element", () => {
    defineAll();
    for (const tag of [
      "ever-pay-ticker",
      "ever-pay-connect",
      "ever-pay-save-method",
      "ever-pay-charges",
      "ever-pay-statement",
    ]) {
      expect(customElements.get(tag), tag).toBeDefined();
    }
  });

  it("ticks a flow's earned amount with a pause control and no per-frame live region", async () => {
    const flow = (await client.flows.list({ status: "active" })).data[0];
    render(() => <Ticker {...TICKER_DEFAULTS} flow={flow?.id ?? ""} />);
    const button = await screen.findByRole("button", { name: "Pause ticking" });
    await waitFor(() => expect(screen.getByText("Running")).toBeTruthy());
    const number = document.querySelector(".big");
    expect(number?.getAttribute("aria-hidden")).toBe("true");
    expect(number?.textContent).toMatch(/^\$\d{3}\.\d{2}$/);
    expect(document.querySelector("[aria-live]")?.getAttribute("aria-live")).toBe("polite");
    button.click();
    await waitFor(() =>
      expect(document.querySelector("[aria-live]")?.getAttribute("aria-live")).toBe("off"),
    );
  });

  it("shows a payer the next charge, not a counter", async () => {
    const payer = (await client.payers.list()).data.find((p) => p.charges.next);
    render(() => <Charges party={payer?.id ?? ""} limit="" theme="" />);
    await screen.findByText("Next charge");
    expect(screen.getByText("Charged today")).toBeTruthy();
    expect(screen.getByRole("table", { name: "Charges" })).toBeTruthy();
  });
});
