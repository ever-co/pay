// SPDX-License-Identifier: Apache-2.0
/* @refresh reload */
import "./app.css";

import { watchSystemTheme } from "@ever-pay/kit";
import { render } from "solid-js/web";
import { App } from "./App";

async function start() {
  if (import.meta.env.MODE === "mock") {
    const { installMock } = await import("@ever-pay/api-client/mock");
    installMock();
  }
  watchSystemTheme();
  const root = document.getElementById("root");
  if (root) render(() => <App />, root);
}

void start();
