// SPDX-License-Identifier: Apache-2.0
import { installMock } from "@ever-pay/api-client/mock";
import { setLocale } from "@ever-pay/kit";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { App } from "../src/App";

beforeAll(() => {
  setLocale("en-US");
  installMock({ latencyMs: 0, signedIn: true });
});
afterEach(() => cleanup());

const slow = { timeout: 8000 };

function at(path: string) {
  window.history.pushState({}, "", path);
  return render(() => <App />);
}

describe("staff console on the mock", () => {
  it("shows the overview and walks the ledger", async () => {
    at("/");
    expect(await screen.findByText("Ledger entries", {}, slow)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Verify the ledger" }));
    expect(await screen.findByText(/1842 entries across 2 shard/, {}, slow)).toBeTruthy();
  });

  it("shows Ever's fee as money per hour, never a fraction", async () => {
    at("/accounts");
    expect(
      await screen.findAllByText(/\$0\.60 per hour on a \$120\.00 per hour flow/, {}, slow),
    ).toHaveLength(2);
    expect(document.body.textContent).not.toMatch(/\d\s*%|ppm/);
  });

  it("lists the notes catalogue and the flags", async () => {
    at("/pipes");
    expect(
      await screen.findByText(/The payee is the merchant on their own Stripe account/, {}, slow),
    ).toBeTruthy();
    cleanup();
    at("/plugins");
    expect(await screen.findByText("BALANCE_PIPES off", {}, slow)).toBeTruthy();
  });
});
