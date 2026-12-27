// SPDX-License-Identifier: Apache-2.0
/* @refresh reload */
import "./app.css";

import { watchSystemTheme } from "@ever-pay/kit";
import { render } from "solid-js/web";
import { App } from "./App";

async function start() {
  // `pnpm dev:mock`: the browser-side mock answers the API, so no server is needed. The import is
  // behind the mode check, so a production build never contains it.
  if (import.meta.env.MODE === "mock") {
    const { installMock } = await import("@ever-pay/api-client/mock");
    const params = new URLSearchParams(window.location.search);
    if (params.has("mock_sign_in")) {
      sessionStorage.setItem("ever-pay-mock-signed-in", "1");
      params.delete("mock_sign_in");
      const rest = params.toString();
      history.replaceState(null, "", `${window.location.pathname}${rest ? `?${rest}` : ""}`);
    }
    installMock();
  }
  watchSystemTheme();
  const root = document.getElementById("root");
  if (root) render(() => <App />, root);
}

void start();
