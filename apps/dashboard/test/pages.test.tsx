// SPDX-License-Identifier: Apache-2.0
/**
 * The dashboard against the dev mock: each main page renders its headline content, the payee page
 * leads with the ticker and the promise, the payer page with the next charge, the pipe editor
 * shows each setting's note, and the hosted save page shows the mandate text verbatim.
 */

import { createClient } from "@ever-pay/api-client";
import { installMock } from "@ever-pay/api-client/mock";
import { setLocale } from "@ever-pay/kit";
import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { App } from "../src/App";

const client = createClient();

beforeAll(() => {
  setLocale("en-US");
  installMock({ latencyMs: 0, signedIn: true });
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

afterEach(() => cleanup());

function at(path: string) {
  window.history.pushState({}, "", path);
  return render(() => <App />);
}

const slow = { timeout: 8000 };

describe("dashboard pages on the mock", () => {
  it("overview: earned across running flows, and the next charge", async () => {
    at("/");
    expect(await screen.findByText("Earned on the running flows", {}, slow)).toBeTruthy();
    expect(screen.getAllByText("Next charge").length).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: /pause ticking/i })).toBeTruthy();
  });

  it("payee page: ticker first, the promise, three separate numbers", async () => {
    const alice = (await client.payees.list()).data.find((p) => p.name === "Alice Martin");
    at(`/payees/${alice?.id}`);
    expect(
      await screen.findByText(
        "Every second is billed to the payer and lands in Alice Martin's own Stripe account.",
        {},
        slow,
      ),
    ).toBeTruthy();
    expect(screen.getByText("In Alice Martin's Stripe balance")).toBeTruthy();
    expect(screen.getByText("Charged today")).toBeTruthy();
    // The paused bank-debit flow states why, in words.
    expect(screen.getByText(/Paused — Globex LLC's bank account debit failed/)).toBeTruthy();
  });

  it("payer page: the next charge, the method with its mandate, no counter by default", async () => {
    const acme = (await client.payers.list()).data.find((p) => p.name === "Acme Inc.");
    at(`/payers/${acme?.id}`);
    expect(
      await screen.findByText(
        "Your card is authorized for the next hour and charged for the seconds worked.",
        {},
        slow,
      ),
    ).toBeTruthy();
    expect(screen.getByText("Show the per-second counter")).toBeTruthy();
    expect(screen.getByText(/You authorize the payee to charge this card/)).toBeTruthy();
  });

  it("flow page: fees per second and per hour, the rail cost and who pays it", async () => {
    const flow = (await client.flows.list({ status: "active" })).data[0];
    at(`/flows/${flow?.id}`);
    expect(await screen.findByText("Ever's fee", {}, slow)).toBeTruthy();
    expect(screen.getAllByText(/per second/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/paid by the payee/).length).toBeGreaterThan(0);
    expect(document.body.textContent).not.toMatch(/\d\s*%/);
  });

  it("pipe editor: each setting's note beside it, flags shown when off", async () => {
    at("/pipes/new");
    expect(
      await screen.findByText(/The payee is the merchant on their own Stripe account/, {}, slow),
    ).toBeTruthy();
    expect(
      screen.getByText("The payee's own provider schedule pays them out; nothing is held back."),
    ).toBeTruthy();
    expect(screen.getByText("Fees on this pipe")).toBeTruthy();
  });

  it("developers: API keys and webhooks", async () => {
    at("/developers/keys");
    expect(await screen.findByRole("table", { name: "API keys" }, slow)).toBeTruthy();
    cleanup();
    at("/developers/webhooks");
    expect(
      await screen.findByText("https://northwind.example/hooks/ever-pay", {}, slow),
    ).toBeTruthy();
  });

  it("hosted save-method page shows the mandate text before the form", async () => {
    const acme = (await client.payers.list()).data.find((p) => p.name === "Acme Inc.");
    const s = await client.payers.setupSession(acme?.id ?? "", { kind: "card" });
    at(s.url);
    expect(await screen.findByText("By saving, you agree to this", {}, slow)).toBeTruthy();
    expect(screen.getByLabelText("Card number")).toBeTruthy();
  });
});
