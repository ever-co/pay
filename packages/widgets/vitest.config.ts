// SPDX-License-Identifier: Apache-2.0
import solid from "vite-plugin-solid";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [solid({ hot: false })],
  test: {
    environment: "happy-dom",
    server: { deps: { inline: [/solid-/, /@kobalte\//] } },
  },
  resolve: { conditions: ["development", "browser"] },
});
