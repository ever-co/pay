// SPDX-License-Identifier: Apache-2.0
// The credential attributes and the links widgets open.

import { afterEach, describe, expect, it, vi } from "vitest";
import { api, authHeaders, credentialProblem, goTo, safeHref, WidgetError } from "../src/common";

const realFetch = globalThis.fetch;

function captureFetch() {
  const calls: Array<{ url: string; init: RequestInit | undefined }> = [];
  globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
    calls.push({ url: String(url), init });
    return new Response(JSON.stringify({ id: "pye_1" }), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  }) as typeof fetch;
  return calls;
}

afterEach(() => {
  globalThis.fetch = realFetch;
  vi.restoreAllMocks();
});

describe("publishable-key", () => {
  it("is refused unless it is a publishable key, and never sent", async () => {
    for (const key of ["sk_live_abc", "sk_test_abc", "rk_live_abc", "whatever"]) {
      expect(credentialProblem({ publishableKey: key }), key).toMatch(/publishable key \(pk_/);
      expect(authHeaders({ publishableKey: key }).authorization, key).toBeUndefined();
    }
    const calls = captureFetch();
    const e = await api({ publishableKey: "sk_live_abc" }, "GET", "/v1/payees/pye_1").catch(
      (x: unknown) => x,
    );
    expect(e).toBeInstanceOf(WidgetError);
    expect(calls).toHaveLength(0);
  });

  it("is sent without cookies; cookies ride only when no key is sent", async () => {
    const calls = captureFetch();
    await api({ publishableKey: "pk_test_abc", baseUrl: "https://api.test" }, "GET", "/v1/x");
    expect(calls[0]?.init?.credentials).toBe("omit");
    expect(new Headers(calls[0]?.init?.headers).get("authorization")).toBe("Bearer pk_test_abc");
    await api({ baseUrl: "https://api.test" }, "GET", "/v1/x");
    expect(calls[1]?.init?.credentials).toBe("include");
    expect(new Headers(calls[1]?.init?.headers).get("authorization")).toBeNull();
    expect(credentialProblem({ publishableKey: "pk_live_abc" })).toBeNull();
    expect(credentialProblem({})).toBeNull();
  });
});

describe("links from the server", () => {
  it("open only when relative or http(s)", () => {
    expect(safeHref("https://connect.stripe.com/x")).toBe("https://connect.stripe.com/x");
    expect(safeHref("/hosted/connect/cs_1")).toMatch(/^https?:\/\/[^/]+\/hosted\/connect\/cs_1$/);
    for (const bad of [
      "javascript:alert(1)",
      "JaVaScRiPt:alert(1)",
      " javascript:alert(1)",
      "java\tscript:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "vbscript:x",
      "https://user:pw@evil.example/",
      "",
      null,
      undefined,
    ]) {
      expect(safeHref(bad), String(bad)).toBeNull();
    }
    expect(() => goTo("javascript:alert(1)")).toThrow(WidgetError);
  });
});
