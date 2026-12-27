// SPDX-License-Identifier: Apache-2.0
/**
 * Playwright smoke for the dashboard. Runs only against a running deployment named by
 * `PAY_E2E_URL` (for example `http://localhost:8790` with `EVER_PAY_DEV_LOGIN=1` on the fake
 * rail); without it every test is skipped, so `pnpm e2e` never needs the backend by accident.
 * Browsers: `pnpm exec playwright install chromium` once.
 */

import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  timeout: 30_000,
  retries: 0,
  reporter: [["list"]],
  use: {
    baseURL: process.env.PAY_E2E_URL,
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
