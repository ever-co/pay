// SPDX-License-Identifier: Apache-2.0
import { defineConfig } from "vitest/config";

// Solid's reactive build is behind the `browser`/`development` conditions; Node would pick the
// server build, where effects never run. Inline it so Vite resolves it with these conditions.
export default defineConfig({
  resolve: { conditions: ["browser", "development"] },
  ssr: {
    resolve: {
      conditions: ["browser", "development"],
      externalConditions: ["browser", "development"],
    },
  },
  test: { environment: "node", server: { deps: { inline: [/solid-js/] } } },
});
