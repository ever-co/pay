// SPDX-License-Identifier: Apache-2.0
import solid from "vite-plugin-solid";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [solid({ hot: false })],
  test: {
    environment: "happy-dom",
    include: ["test/**/*.test.{ts,tsx}"],
    server: { deps: { inline: [/@kobalte\//, /@corvu\//, /solid-/, /@solidjs\//] } },
    testTimeout: 15_000,
  },
  resolve: { conditions: ["development", "browser"] },
});
