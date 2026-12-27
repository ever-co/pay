// SPDX-License-Identifier: Apache-2.0
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";

const require = createRequire(import.meta.url);

/** The staff listener (`ever-pay-server serve --admin-bind`, default :8791); override with PAY_ADMIN_URL. */
const ADMIN = process.env.PAY_ADMIN_URL ?? "http://localhost:8791";

function themeInit(): Plugin {
  const source = () => readFileSync(require.resolve("@ever-pay/kit/theme-init.js"), "utf8");
  return {
    name: "ever-pay-theme-init",
    configureServer(server) {
      server.middlewares.use("/theme-init.js", (_req, res) => {
        res.setHeader("content-type", "text/javascript");
        res.end(source());
      });
    },
    generateBundle() {
      this.emitFile({ type: "asset", fileName: "theme-init.js", source: source() });
    },
  };
}

export default defineConfig(({ mode }) => ({
  plugins: [themeInit(), solid(), tailwindcss()],
  server: {
    port: 5181,
    proxy: mode === "mock" ? undefined : { "/admin": { target: ADMIN, changeOrigin: false } },
  },
  build: { target: "es2022", sourcemap: false },
}));
