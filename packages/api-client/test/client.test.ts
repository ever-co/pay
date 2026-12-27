// SPDX-License-Identifier: Apache-2.0
import { describe, expect, it } from "vitest";
import {
  classifyProblem,
  createClient,
  decimalToMinor,
  EverPayError,
  instantToNs,
  listAll,
  minorToDecimal,
  nsToInstant,
  Pager,
  parseProblem,
  problemMessage,
} from "../src/index";
import type { List } from "../src/types";

type Call = { url: string; init: RequestInit };

function recorder(response: () => Response) {
  const calls: Call[] = [];
  const fetchFn = (async (input: RequestInfo | URL, init?: RequestInit) => {
    calls.push({ url: String(input), init: init ?? {} });
    return response();
  }) as typeof fetch;
  return { calls, fetchFn };
}

const json = (body: unknown, status = 200, type = "application/json") =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": type } });

describe("RFC 9457 problems", () => {
  it("parses a problem document into a typed error with its extra members", async () => {
    const { fetchFn } = recorder(() =>
      json(
        {
          type: "https://pay-app.ever.co/errors/payee_not_connected",
          title: "Payee not connected",
          status: 409,
          detail: "Alice has not connected a Stripe account yet.",
          slug: "payee_not_connected",
          param: "payee",
          connect_url: "https://pay-app.ever.co/p/connect/cs_1",
        },
        409,
        "application/problem+json",
      ),
    );
    const client = createClient({ fetch: fetchFn });
    const error = await client.flows
      .open({
        payer: "pyr_1",
        payee: "pye_1",
        rate: { amount: "120.00", currency: "USD", per: "hour" },
      })
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(EverPayError);
    const e = error as EverPayError;
    expect(e.status).toBe(409);
    expect(e.slug).toBe("payee_not_connected");
    expect(e.param).toBe("payee");
    expect(e.extra.connect_url).toBe("https://pay-app.ever.co/p/connect/cs_1");
    expect(e.message).toBe("Alice has not connected a Stripe account yet.");
    expect(classifyProblem(e)).toBe("refused");
  });

  it("falls back to the slug in `type`, then to http_<status>", () => {
    expect(parseProblem(404, { type: "https://pay-app.ever.co/errors/resource_missing" }).slug).toBe(
      "resource_missing",
    );
    const plain = parseProblem(502, "Bad gateway", "Bad Gateway");
    expect(plain.slug).toBe("http_502");
    expect(plain.detail).toBe("Bad gateway");
    expect(plain.type).toBe("https://pay-app.ever.co/errors/http_502");
    expect(classifyProblem(new EverPayError(plain))).toBe("unavailable");
  });

  it("turns a network failure into an unreachable error, and reports 401s", async () => {
    let unauthenticated = 0;
    const offline = createClient({
      fetch: (async () => {
        throw new TypeError("Failed to fetch");
      }) as typeof fetch,
    });
    const e = (await offline.meta.retrieve().catch((x: unknown) => x)) as EverPayError;
    expect(e.unreachable).toBe(true);
    expect(classifyProblem(e)).toBe("unavailable");
    expect(problemMessage(e)).toBe("Ever Pay could not be reached.");

    const { fetchFn } = recorder(() =>
      json({ slug: "unauthenticated", title: "Sign in", status: 401, detail: "" }, 401),
    );
    const signedOut = createClient({ fetch: fetchFn, onUnauthenticated: () => unauthenticated++ });
    await signedOut.auth.me().catch(() => undefined);
    expect(unauthenticated).toBe(1);
  });
});

describe("transport", () => {
  it("sends a fresh Idempotency-Key on every POST and none on GET", async () => {
    const { calls, fetchFn } = recorder(() => json({ id: "flow_1" }));
    const client = createClient({ fetch: fetchFn });
    await client.flows.pause("flow_1", { reason: "lunch" });
    await client.flows.pause("flow_1");
    await client.flows.retrieve("flow_1");
    const keys = calls.map((c) => new Headers(c.init.headers).get("idempotency-key"));
    expect(keys[0]).toMatch(/^[0-9a-f-]{36}$/);
    expect(keys[1]).toMatch(/^[0-9a-f-]{36}$/);
    expect(keys[0]).not.toBe(keys[1]);
    expect(keys[2]).toBeNull();
    expect(calls[0]?.init.body).toBe(JSON.stringify({ reason: "lunch" }));
    expect(calls[0]?.url).toBe("/v1/flows/flow_1/pause");
  });

  it("keeps a caller's key for a retry, sends cookies, and bearer keys when given", async () => {
    const { calls, fetchFn } = recorder(() => json({}));
    const client = createClient({
      fetch: fetchFn,
      apiKey: "sk_test_x",
      baseUrl: "https://api.example/",
    });
    await client.flows.close("flow_1", {}, { idempotencyKey: "retry-1" });
    const headers = new Headers(calls[0]?.init.headers);
    expect(headers.get("idempotency-key")).toBe("retry-1");
    expect(headers.get("authorization")).toBe("Bearer sk_test_x");
    expect(calls[0]?.init.credentials).toBe("include");
    expect(calls[0]?.url).toBe("https://api.example/v1/flows/flow_1/close");
  });

  it("serialises list filters and drops empty ones", async () => {
    const { calls, fetchFn } = recorder(() =>
      json({ object: "list", data: [], has_more: false, next_cursor: null }),
    );
    const client = createClient({ fetch: fetchFn });
    await client.charges.list({ limit: 10, payer: "pyr_1", cursor: null });
    expect(calls[0]?.url).toBe("/v1/charges?limit=10&payer=pyr_1");
    expect(client.live.url(["flow:flow_1", "account"])).toBe(
      "/v1/live?topics=flow%3Aflow_1%2Caccount",
    );
  });
});

describe("pagination", () => {
  const pages: Record<string, List<number>> = {
    first: { object: "list", data: [1, 2], has_more: true, next_cursor: "c2" },
    c2: { object: "list", data: [3, 4], has_more: true, next_cursor: "c3" },
    c3: { object: "list", data: [5], has_more: false, next_cursor: null },
  };
  const fetchPage = async (cursor: string | null) => pages[cursor ?? "first"] as List<number>;

  it("walks every page", async () => {
    expect(await listAll(fetchPage)).toEqual([1, 2, 3, 4, 5]);
    expect(await listAll(fetchPage, 3)).toEqual([1, 2, 3]);
  });

  it("loads more on demand", async () => {
    const pager = new Pager(fetchPage);
    await pager.more();
    expect(pager.items).toEqual([1, 2]);
    await pager.more();
    await pager.more();
    expect(pager.items).toEqual([1, 2, 3, 4, 5]);
    expect(pager.hasMore).toBe(false);
  });
});

describe("exact decimals and instants", () => {
  it("converts amounts without floats", () => {
    expect(decimalToMinor("29.06", "USD")).toBe(2906n);
    expect(decimalToMinor("245.36", "USD")).toBe(24536n);
    expect(decimalToMinor("1200", "JPY")).toBe(1200n);
    expect(decimalToMinor("1.234", "KWD")).toBe(1234n);
    expect(decimalToMinor("0.0001", "USD", true)).toBe(0n);
    expect(() => decimalToMinor("0.001", "USD")).toThrow();
    expect(minorToDecimal(2906n, "USD")).toBe("29.06");
    expect(minorToDecimal(5n, "USD")).toBe("0.05");
    expect(minorToDecimal(-120n, "USD")).toBe("-1.20");
    expect(minorToDecimal(7n, "JPY")).toBe("7");
    expect(minorToDecimal(92233720368547758070n, "USD")).toBe("922337203685477580.70");
  });

  it("parses RFC 3339 with nanoseconds and offsets", () => {
    const ns = instantToNs("2026-10-31T14:14:32.000000001Z");
    expect(nsToInstant(ns)).toBe("2026-10-31T14:14:32.000000001Z");
    expect(instantToNs("2026-10-31T16:14:32.5+02:00")).toBe(
      instantToNs("2026-10-31T14:14:32.500000000Z"),
    );
    expect(instantToNs("2026-10-31T14:14:32Z") + 4_000_000n).toBe(
      instantToNs("2026-10-31T14:14:32.004Z"),
    );
    expect(() => instantToNs("yesterday")).toThrow();
  });
});

describe("sign-in URLs", () => {
  it("defaults to /auth/login and follows a provider's login_url", () => {
    const client = createClient({ baseUrl: "https://pay-app.ever.co/" });
    expect(client.auth.loginUrl("/flows")).toBe(
      "https://pay-app.ever.co/auth/login?return_to=%2Fflows",
    );
    expect(client.auth.loginUrl("/flows", "/auth/login/ever-id")).toBe(
      "https://pay-app.ever.co/auth/login/ever-id?return_to=%2Fflows",
    );
    expect(createClient().auth.loginUrl(undefined, "/auth/login/ever-id")).toBe(
      "/auth/login/ever-id",
    );
  });
});
