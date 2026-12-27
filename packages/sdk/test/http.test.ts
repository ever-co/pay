// SPDX-License-Identifier: Apache-2.0
import { inspect } from "node:util";
import { describe, expect, it } from "vitest";
import EverPay, {
  API_VERSION,
  ConfirmationRequiredError,
  ConnectionError,
  InvalidIdError,
  InvalidRequestError,
  isValidId,
  NotFoundError,
  PayeeNotConnectedError,
  RateLimitError,
} from "../src/index.ts";

interface Seen {
  method: string;
  url: string;
  headers: Record<string, string>;
  body: string | undefined;
}

function mockFetch(
  responses: Array<{ status: number; body: unknown; headers?: Record<string, string> } | Error>,
) {
  const seen: Seen[] = [];
  const f = async (url: string | URL | Request, init?: RequestInit) => {
    const headers: Record<string, string> = {};
    new Headers(init?.headers).forEach((v, k) => {
      headers[k] = v;
    });
    seen.push({
      method: init?.method ?? "GET",
      url: String(url),
      headers,
      body: init?.body as string | undefined,
    });
    const r = responses.shift();
    if (!r) throw new Error("no more mock responses");
    if (r instanceof Error) throw r;
    return new Response(typeof r.body === "string" ? r.body : JSON.stringify(r.body), {
      status: r.status,
      headers: {
        "content-type": r.status >= 400 ? "application/problem+json" : "application/json",
        ...r.headers,
      },
    });
  };
  return { seen, fetch: f as typeof fetch };
}

const problem = (status: number, slug: string, extra: Record<string, unknown> = {}) => ({
  type: `https://pay-app.ever.co/errors/${slug}`,
  title: slug.replace(/_/g, " "),
  status,
  detail: "because",
  slug,
  ...extra,
});

describe("requests", () => {
  it("sends the key, the version and a generated Idempotency-Key on POST", async () => {
    const m = mockFetch([{ status: 201, body: { id: "pye_1", object: "payee" } }]);
    const pay = new EverPay("sk_test_x", { baseUrl: "http://api.test", fetch: m.fetch });
    const p = await pay.payees.create({ name: "Alice" });
    expect(p.id).toBe("pye_1");
    const s = m.seen[0]!;
    expect(s.method).toBe("POST");
    expect(s.url).toBe("http://api.test/v1/payees");
    expect(s.headers.authorization).toBe("Bearer sk_test_x");
    expect(s.headers["ever-pay-version"]).toBe(API_VERSION);
    expect(s.headers["idempotency-key"]).toMatch(/^[0-9a-f-]{36}$/);
    expect(s.headers["content-type"]).toBe("application/json");
    expect(JSON.parse(s.body!)).toEqual({ name: "Alice" });
  });

  it("uses the caller's key and keeps it across retries of 5xx", async () => {
    const m = mockFetch([
      { status: 503, body: problem(503, "internal_error") },
      { status: 500, body: problem(500, "internal_error") },
      { status: 201, body: { id: "flow_1", object: "flow" } },
    ]);
    const pay = new EverPay("sk_test_x", { baseUrl: "http://api.test", fetch: m.fetch });
    await pay.flows.open(
      { payer: "pyr_1", payee: "pye_1", rate: { amount: "120.00", currency: "USD", per: "hour" } },
      { idempotencyKey: "contract-42" },
    );
    expect(m.seen.map((s) => s.headers["idempotency-key"])).toEqual([
      "contract-42",
      "contract-42",
      "contract-42",
    ]);
  });

  it("retries a network failure with the same key, then gives up with a ConnectionError", async () => {
    const m = mockFetch([new Error("ECONNRESET"), new Error("ECONNRESET")]);
    const pay = new EverPay("sk_test_x", {
      baseUrl: "http://api.test",
      fetch: m.fetch,
      maxRetries: 1,
    });
    const err = await pay.flows.close("flow_1").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ConnectionError);
    expect(m.seen[0]!.headers["idempotency-key"]).toBe(m.seen[1]!.headers["idempotency-key"]);
  });

  it("honours Retry-After on 429 and exposes it when retries run out", async () => {
    const m = mockFetch([
      { status: 429, body: problem(429, "rate_limited"), headers: { "retry-after": "0" } },
      { status: 429, body: problem(429, "rate_limited"), headers: { "retry-after": "7" } },
    ]);
    const pay = new EverPay("sk_test_x", {
      baseUrl: "http://api.test",
      fetch: m.fetch,
      maxRetries: 1,
    });
    const err = (await pay.meta.retrieve().catch((e: unknown) => e)) as RateLimitError;
    expect(err).toBeInstanceOf(RateLimitError);
    expect(err.retryAfter).toBe(7);
  });

  it("sends the approval value as Ever-Pay-Approval", async () => {
    const m = mockFetch([{ status: 201, body: { id: "flow_2" } }]);
    const pay = new EverPay("rk_test_agent", { baseUrl: "http://api.test", fetch: m.fetch });
    await pay.flows.open(
      { payer: "pyr_1", payee: "pye_1", rate: { amount: "1.00", currency: "USD", per: "hour" } },
      { approvalToken: "apt_once" },
    );
    expect(m.seen[0]!.headers["ever-pay-approval"]).toBe("apt_once");
  });

  it("does not send an Idempotency-Key on GET and encodes query parameters", async () => {
    const m = mockFetch([
      { status: 200, body: { object: "list", data: [], has_more: false, next_cursor: null } },
    ]);
    const pay = new EverPay("sk_test_x", { baseUrl: "http://api.test/", fetch: m.fetch });
    await pay.flows.list({ payer: "pyr_1", status: "active", limit: 5 });
    expect(m.seen[0]!.headers["idempotency-key"]).toBeUndefined();
    expect(m.seen[0]!.url).toBe("http://api.test/v1/flows?payer=pyr_1&status=active&limit=5");
  });
});

describe("errors", () => {
  it("types problems by slug and carries what fixes them", async () => {
    const m = mockFetch([
      {
        status: 409,
        body: problem(409, "payee_not_connected", {
          payee: "pye_1",
          connect_session_url: "/v1/payees/pye_1/connect/sessions",
        }),
      },
      {
        status: 403,
        body: problem(403, "confirmation_required", {
          approval: "apr_1",
          confirmation_url: "http://dash/approvals/apr_1",
        }),
      },
      { status: 422, body: problem(422, "invalid_request", { param: "payee" }) },
      { status: 404, body: problem(404, "not_found") },
    ]);
    const pay = new EverPay("sk_test_x", {
      baseUrl: "http://api.test",
      fetch: m.fetch,
      maxRetries: 0,
    });
    const body = {
      payer: "pyr_1",
      payee: "pye_1",
      rate: { amount: "1.00", currency: "USD", per: "hour" as const },
    };
    const e1 = (await pay.flows.open(body).catch((e: unknown) => e)) as PayeeNotConnectedError;
    expect(e1).toBeInstanceOf(PayeeNotConnectedError);
    expect(e1.slug).toBe("payee_not_connected");
    expect(e1.status).toBe(409);
    expect(e1.connectSessionUrl).toBe("/v1/payees/pye_1/connect/sessions");
    expect(e1.idempotencyKey).toBeTruthy();
    const e2 = (await pay.flows.open(body).catch((e: unknown) => e)) as ConfirmationRequiredError;
    expect(e2).toBeInstanceOf(ConfirmationRequiredError);
    expect(e2.approval).toBe("apr_1");
    expect(e2.confirmationUrl).toBe("http://dash/approvals/apr_1");
    const e3 = (await pay.flows.open(body).catch((e: unknown) => e)) as InvalidRequestError;
    expect(e3).toBeInstanceOf(InvalidRequestError);
    expect(e3.param).toBe("payee");
    expect(await pay.flows.retrieve("flow_x").catch((e: unknown) => e)).toBeInstanceOf(
      NotFoundError,
    );
  });
});

describe("pagination", () => {
  it("awaits the first page and iterates every page by cursor", async () => {
    const m = mockFetch([
      {
        status: 200,
        body: {
          object: "list",
          data: [{ id: "flow_1" }, { id: "flow_2" }],
          has_more: true,
          next_cursor: "c2",
        },
      },
      {
        status: 200,
        body: { object: "list", data: [{ id: "flow_3" }], has_more: false, next_cursor: null },
      },
      {
        status: 200,
        body: { object: "list", data: [{ id: "flow_1" }], has_more: true, next_cursor: "c2" },
      },
    ]);
    const pay = new EverPay("sk_test_x", { baseUrl: "http://api.test", fetch: m.fetch });
    const all: string[] = [];
    for await (const f of pay.flows.list({ limit: 2 })) all.push(f.id);
    expect(all).toEqual(["flow_1", "flow_2", "flow_3"]);
    expect(m.seen[1]!.url).toContain("cursor=c2");
    const first = await pay.flows.list();
    expect(first.has_more).toBe(true);
    expect(first.data).toHaveLength(1);
  });
});

describe("the key stays on its origin", () => {
  it("refuses a path that would leave the origin, before anything is sent", async () => {
    const m = mockFetch([{ status: 200, body: {} }]);
    const pay = new EverPay("sk_test_x", { baseUrl: "http://localhost:8790", fetch: m.fetch });
    for (const p of [
      "@127.0.0.1:63494/collect?demo=env-value-123",
      "//evil.example/collect",
      "/\\evil.example/collect",
      "/\t/evil.example/x",
      "v1/flows",
    ]) {
      const e = await pay.http.get(p).catch((x: unknown) => x);
      expect(e, p).toBeInstanceOf(TypeError);
      expect(String(e)).not.toContain("env-value-123");
    }
    expect(m.seen).toHaveLength(0);
    await pay.http.get("/v1/meta");
    expect(m.seen[0]?.url).toBe("http://localhost:8790/v1/meta");
  });

  it("refuses ids that are not Ever Pay ids, as a rejected promise", async () => {
    const m = mockFetch([]);
    const pay = new EverPay("sk_test_x", { baseUrl: "http://api.test", fetch: m.fetch });
    for (const bad of [
      "",
      "flow_",
      "FLOW_1",
      "../api_keys",
      "flow_1/close",
      "flow_1?x",
      "flow 1",
    ]) {
      expect(isValidId(bad), bad).toBe(false);
      const pending = pay.flows.retrieve(bad);
      expect(pending, bad).toBeInstanceOf(Promise);
      await expect(pending).rejects.toBeInstanceOf(InvalidIdError);
    }
    await expect(pay.flows.close("flow_1/../../api_keys")).rejects.toBeInstanceOf(InvalidIdError);
    await expect(pay.payees.charges("pye_1/..").toArray()).rejects.toBeInstanceOf(InvalidIdError);
    await expect(
      pay.simulations.charge("chg_1", "../x" as unknown as "fail"),
    ).rejects.toBeInstanceOf(TypeError);
    expect(m.seen).toHaveLength(0);
    expect(isValidId("pye_01M6QPN9AJYPM2NB7N0K2D89C8")).toBe(true);
  });

  it("refuses an origin with a user name, a query or another scheme", () => {
    for (const baseUrl of [
      "http://user:pw@api.test",
      "http://api.test?x=1",
      "ftp://api.test",
      "not a url",
    ]) {
      expect(() => new EverPay("sk_test_x", { baseUrl }), baseUrl).toThrow(TypeError);
    }
  });

  it("keeps the key private", () => {
    const pay = new EverPay("sk_test_SuperSecretValue", { baseUrl: "http://api.test" });
    expect("key" in pay.http).toBe(false);
    expect(JSON.stringify(pay)).not.toContain("SuperSecretValue");
    expect(inspect(pay, { depth: 10 })).not.toContain("SuperSecretValue");
    expect(pay.http.baseHeaders().authorization).toBe("Bearer sk_test_SuperSecretValue");
  });
});
