// SPDX-License-Identifier: Apache-2.0
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig, type Plugin, type ProxyOptions } from "vite";
import solid from "vite-plugin-solid";

const require = createRequire(import.meta.url);

/** The Rust server's default port (crates/server); override with PAY_API_URL. */
const API = process.env.PAY_API_URL ?? "http://localhost:8790";

/** Serves the kit's pre-paint theme script as /theme-init.js (the CSP forbids inline scripts). */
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

/**
 * In `--mode mock` there is no server: the browser-side mock answers the API, and this stands in
 * for the one route the browser navigates to itself (`/auth/login` and `/auth/login/ever-id`, the
 * identity providers' redirects).
 */
function mockLogin(): Plugin {
  return {
    name: "ever-pay-mock-login",
    configureServer(server) {
      server.middlewares.use("/auth/login", (req, res) => {
        const url = new URL(req.url ?? "/", "http://localhost");
        const back = url.searchParams.get("return_to") ?? "/";
        const target = back.startsWith("/") ? back : "/";
        res.statusCode = 302;
        res.setHeader("location", `${target}${target.includes("?") ? "&" : "?"}mock_sign_in=1`);
        res.end();
      });
    },
  };
}

const proxied = (): Record<string, string | ProxyOptions> => ({
  "/v1": { target: API, changeOrigin: false },
  "/auth": { target: API, changeOrigin: false },
  "/hooks": { target: API, changeOrigin: false },
  "/admin": { target: API, changeOrigin: false },
  // `/p/portal?token=…` is the server's (it sets the scoped session, then sends the browser to
  // `/p/portal`); `/p/portal` without the credential is the SPA's page.
  "/p/portal": {
    target: API,
    changeOrigin: false,
    bypass: (req) => (req.url?.includes("token=") ? undefined : "/index.html"), // vocab-ok: the server's query parameter name
  },
});

export default defineConfig(({ mode }) => ({
  plugins: [themeInit(), ...(mode === "mock" ? [mockLogin()] : []), solid(), tailwindcss()],
  server: {
    port: 5180,
    proxy: mode === "mock" ? undefined : proxied(),
  },
  preview: { port: 5180, proxy: mode === "mock" ? undefined : proxied() },
  build: {
    target: "es2022",
    sourcemap: false,
    outDir: mode === "mock" ? "dist-mock" : "dist",
  },
}));
