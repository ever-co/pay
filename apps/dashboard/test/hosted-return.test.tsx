// SPDX-License-Identifier: Apache-2.0
/**
 * The payer coming back from the bank's security check (3D Secure), signed out: the rail's return
 * page `/p/authenticated` stands outside the shell (no detour to sign-in), shows none of the query
 * Stripe appends (the intent's client secret) and replaces its history entry with one without it;
 * the save-method page, reached again by Stripe's redirect, finishes its session with the returned
 * SetupIntent through the same `complete` call as the in-page path, and offers to try that call
 * again when it fails.
 */

import { installMock } from "@ever-pay/api-client/mock";
import type { HostedSession } from "@ever-pay/api-client/types";
import { setLocale } from "@ever-pay/kit";
import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { api } from "../src/lib/api";
import { checkOutcome } from "../src/pages/hosted/Authenticated";
import { stripeReturn } from "../src/pages/hosted/SaveMethod";

// Stripe.js is never fetched in a test: the form waits on it forever.
vi.mock("../src/lib/stripe", () => ({ loadStripe: () => new Promise(() => {}) }));

beforeAll(() => {
  setLocale("en-US");
  installMock({ latencyMs: 0, signedIn: false });
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const slow = { timeout: 8000 };
const SECRET = "seti_1Rtest_secret_doNotShow";

/** Opens the path; returns the history length it should keep (the query replaced, not pushed). */
function at(path: string): number {
  window.history.pushState({}, "", path);
  render(() => <App />);
  return window.history.length;
}

/** The query is gone from the URL and its history entry was replaced, not a new one pushed. */
async function queryDropped(length: number) {
  await waitFor(() => expect(window.location.search).toBe(""));
  expect(window.history.length).toBe(length);
}

const stripeSession = (over: Partial<HostedSession> = {}): HostedSession => ({
  id: "cs_01RETURN",
  kind: "save_method",
  method_kind: "card",
  rail: "stripe",
  status: "open",
  party: { name: "Acme Inc." },
  return_url: null,
  stripe: { publishable_key: "pk_test_x", client_secret: SECRET, account: null },
  mandate_text: null,
  ...over,
});

describe("the return page after the bank's check", () => {
  it("reads only redirect_status", () => {
    expect(checkOutcome("?setup_intent=seti_1&setup_intent_client_secret=x&source_type=card")).toBe(
      "finished",
    );
    expect(checkOutcome("?payment_intent=pi_1&redirect_status=succeeded")).toBe("succeeded");
    expect(checkOutcome("?payment_intent=pi_1&redirect_status=failed")).toBe("failed");
    expect(checkOutcome("")).toBe("finished");
  });

  it("stands outside the shell for a signed-out payer, shows no secret and drops the query", async () => {
    const length = at(
      `/p/authenticated?setup_intent=seti_1Rtest&setup_intent_client_secret=${SECRET}&source_type=card`,
    );
    expect(await screen.findByText("Check finished", {}, slow)).toBeTruthy();
    // no redirect_status: back from the check, without claiming it went through
    expect(screen.getByText(/You are back from your bank's security check/)).toBeTruthy();
    expect(screen.queryByText(/went through/)).toBeNull();
    expect(window.location.pathname).toBe("/p/authenticated");
    await queryDropped(length);
    expect(document.body.textContent).not.toContain(SECRET);
    expect(document.body.textContent).not.toContain("seti_1Rtest");
  });

  it("says so when Stripe reports the check failed", async () => {
    const length = at(
      "/p/authenticated?payment_intent=pi_1&payment_intent_client_secret=pi_1_secret_x&redirect_status=failed",
    );
    expect(await screen.findByText("Check not completed", {}, slow)).toBeTruthy();
    expect(screen.getByText(/did not go through/)).toBeTruthy();
    await queryDropped(length);
  });

  it("says the check went through only when Stripe says so", async () => {
    at("/p/authenticated?payment_intent=pi_1&redirect_status=succeeded");
    expect(
      await screen.findByText(/Your bank's security check went through/, {}, slow),
    ).toBeTruthy();
  });
});

describe("the save-method page after Stripe's redirect", () => {
  it("reads the SetupIntent and the outcome from the query", () => {
    expect(stripeReturn("")).toBeNull();
    expect(stripeReturn("?redirect_status=succeeded")).toBeNull();
    expect(stripeReturn("?setup_intent=seti_1&redirect_status=succeeded")).toEqual({
      setupIntent: "seti_1",
      failed: false,
    });
    expect(stripeReturn("?setup_intent=seti_1&redirect_status=failed")).toEqual({
      setupIntent: "seti_1",
      failed: true,
    });
    expect(stripeReturn("?setup_intent=seti_1")).toEqual({ setupIntent: "seti_1", failed: false });
  });

  it("finishes the session with the returned SetupIntent", async () => {
    vi.spyOn(api.sessions, "retrieve").mockResolvedValue(stripeSession());
    const complete = vi
      .spyOn(api.sessions, "complete")
      .mockResolvedValue(stripeSession({ status: "complete" }));
    const length = at(
      `/p/save-method/cs_01RETURN?setup_intent=seti_1Rtest&setup_intent_client_secret=${SECRET}&redirect_status=succeeded`,
    );
    expect(await screen.findByText("Saved", {}, slow)).toBeTruthy();
    expect(complete).toHaveBeenCalledTimes(1);
    expect(complete).toHaveBeenCalledWith("cs_01RETURN", { setup_intent: "seti_1Rtest" });
    await queryDropped(length);
    expect(document.body.textContent).not.toContain(SECRET);
  });

  it("shows it is finishing, not the form, while the call runs", async () => {
    vi.spyOn(api.sessions, "retrieve").mockResolvedValue(stripeSession());
    vi.spyOn(api.sessions, "complete").mockReturnValue(new Promise(() => {}));
    at("/p/save-method/cs_01RETURN?setup_intent=seti_1Rtest&redirect_status=succeeded");
    expect(await screen.findByRole("img", { name: "Finishing" }, slow)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
  });

  it("offers to try finishing again when the call fails, never the form", async () => {
    vi.spyOn(api.sessions, "retrieve").mockResolvedValue(stripeSession());
    const complete = vi
      .spyOn(api.sessions, "complete")
      .mockRejectedValueOnce(new Error("The network dropped."))
      .mockResolvedValueOnce(stripeSession({ status: "complete" }));
    at("/p/save-method/cs_01RETURN?setup_intent=seti_1Rtest&redirect_status=succeeded");
    const retry = await screen.findByRole("button", { name: "Try again" }, slow);
    expect(screen.getByText("The network dropped.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
    retry.click();
    expect(await screen.findByText("Saved", {}, slow)).toBeTruthy();
    expect(complete).toHaveBeenCalledTimes(2);
    expect(complete).toHaveBeenLastCalledWith("cs_01RETURN", { setup_intent: "seti_1Rtest" });
  });

  it("does not finish it when the check failed, and asks to try again", async () => {
    vi.spyOn(api.sessions, "retrieve").mockResolvedValue(stripeSession());
    const complete = vi.spyOn(api.sessions, "complete");
    const length = at(
      `/p/save-method/cs_01RETURN?setup_intent=seti_1Rtest&setup_intent_client_secret=${SECRET}&redirect_status=failed`,
    );
    expect(await screen.findByText(/did not go through. Try again./, {}, slow)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save" })).toBeTruthy();
    expect(complete).not.toHaveBeenCalled();
    await queryDropped(length);
  });

  it("shows the session as saved when it was already finished", async () => {
    vi.spyOn(api.sessions, "retrieve").mockResolvedValue(stripeSession({ status: "complete" }));
    const complete = vi.spyOn(api.sessions, "complete");
    at("/p/save-method/cs_01RETURN?setup_intent=seti_1Rtest&redirect_status=succeeded");
    expect(await screen.findByText("Saved", {}, slow)).toBeTruthy();
    expect(complete).not.toHaveBeenCalled();
  });
});
