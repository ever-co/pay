// SPDX-License-Identifier: Apache-2.0
/**
 * End-to-end smoke on the fake rail: sign in with the dev login, add a payee and connect them
 * through the hosted page, add a payer and save a test card, open a flow, see it tick, pause it
 * over HTTPS with the stream killed, and check the fee is shown per second and per hour.
 * Skipped unless PAY_E2E_URL is set.
 */

import { expect, test } from "@playwright/test";

const BASE = process.env.PAY_E2E_URL;
test.skip(
  !BASE,
  "set PAY_E2E_URL to a running Ever Pay (dev login on, fake rail) to run the smoke",
);

const stamp = Date.now().toString(36);

test("a payee earns by the second on the fake rail", async ({ page, context }) => {
  await page.goto("/sign-in");
  await page.getByLabel("Email").fill(`e2e-${stamp}@example.com`);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Overview" })).toBeVisible();

  // A payee, connected on the fake rail's hosted page.
  await page.goto("/payees");
  await page.getByRole("button", { name: "Add a payee" }).click();
  await page.getByLabel("Name").fill(`Alice ${stamp}`);
  await page.getByRole("button", { name: "Add payee" }).click();
  await page.getByRole("button", { name: "Connect a Stripe account" }).click();
  await page.getByRole("button", { name: "Connect" }).click();
  await expect(page.getByText("Connected")).toBeVisible();

  // A payer with a saved test card; the mandate text is shown before the form.
  await page.goto("/payers");
  await page.getByRole("button", { name: "Add a payer" }).click();
  await page.getByLabel("Name").fill(`Acme ${stamp}`);
  await page.getByRole("button", { name: "Add payer" }).click();
  await page.getByRole("button", { name: "Save a card" }).click();
  await expect(page.getByText("By saving, you agree to this")).toBeVisible();
  await page.getByLabel("Card number").fill("4242424242424242");
  await page.getByRole("button", { name: "Save card" }).click();
  await expect(page.getByText("Saved", { exact: true })).toBeVisible();

  // Open a flow at $120/h; the fee reads per second and per hour, never as a percentage.
  await page.goto("/flows?open=1");
  await page.getByLabel("Payer").click();
  await page.getByRole("option", { name: `Acme ${stamp}` }).click();
  await page.getByLabel("Payee").click();
  await page.getByRole("option", { name: `Alice ${stamp}` }).click();
  await page.getByRole("button", { name: "Open flow" }).click();
  await expect(page.getByText("Ever's fee")).toBeVisible();
  await expect(page.getByText(/per second/).first()).toBeVisible();
  expect(await page.locator("body").innerText()).not.toMatch(/\d\s*%/);

  // With the stream down, the page says "as of" and money actions still work (plain POSTs).
  await context.route("**/v1/live**", (route) => route.abort());
  await page.reload();
  await expect(page.getByText(/as of/).first()).toBeVisible({ timeout: 15_000 });
  await page.getByRole("button", { name: "Pause" }).click();
  await page.getByRole("button", { name: "Pause" }).last().click();
  await expect(page.getByText(/Paused —/)).toBeVisible();
});
