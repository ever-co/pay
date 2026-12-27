// SPDX-License-Identifier: Apache-2.0
// Links built from server data.

import { describe, expect, it } from "vitest";
import { safeUrl } from "../src/lib/safe-url";

const here = "https://pay-app.ever.co";

describe("safeUrl", () => {
  it("keeps relative and http(s) URLs", () => {
    expect(safeUrl("/hosted/connect/cs_1", here)).toBe("https://pay-app.ever.co/hosted/connect/cs_1");
    expect(safeUrl("https://connect.stripe.com/setup/x", here)).toBe(
      "https://connect.stripe.com/setup/x",
    );
    expect(safeUrl("http://localhost:5173/payees", here)).toBe("http://localhost:5173/payees");
  });

  it("drops every other scheme, however it is written", () => {
    for (const bad of [
      "javascript:alert(document.cookie)",
      "JAVASCRIPT:alert(1)",
      "  javascript:alert(1)",
      "java\nscript:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "vbscript:msgbox(1)",
      "blob:https://pay-app.ever.co/x",
      "https://user:pw@evil.example/",
      "",
      null,
      undefined,
    ]) {
      expect(safeUrl(bad, here), String(bad)).toBeNull();
    }
  });

  it("parses instead of prefix-checking: these look relative but leave the origin", () => {
    // both pass `startsWith("/") && !startsWith("//")`
    for (const tricky of ["/\\evil.example/x", "/\t/evil.example/x"]) {
      const u = safeUrl(tricky, here);
      expect(u, tricky).not.toBeNull();
      expect(new URL(u ?? here).origin, tricky).not.toBe(here);
    }
  });
});
