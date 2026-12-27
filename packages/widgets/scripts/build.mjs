// SPDX-License-Identifier: Apache-2.0
// Builds each widget as its own self-contained ES module (dist/<name>.js), so a page that embeds
// only the ticker downloads only the ticker. `all.js` registers every widget.
import { rmSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import solid from "vite-plugin-solid";

const root = fileURLToPath(new URL("..", import.meta.url));
const entries = ["ticker", "connect", "save-method", "charges", "statement", "all"];

rmSync(new URL("../dist", import.meta.url), { recursive: true, force: true });

for (const name of entries) {
  await build({
    root,
    configFile: false,
    logLevel: "warn",
    plugins: [solid()],
    build: {
      outDir: "dist",
      emptyOutDir: false,
      target: "es2022",
      minify: true,
      sourcemap: false,
      lib: {
        entry: `src/entries/${name}.ts`,
        formats: ["es"],
        fileName: () => `${name}.js`,
      },
      rolldownOptions: { output: { codeSplitting: false, minify: true } },
    },
  });
}
console.log(`built ${entries.length} widget bundles`);
