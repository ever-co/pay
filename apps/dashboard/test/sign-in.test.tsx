// SPDX-License-Identifier: Apache-2.0
/**
 * The sign-in page against the dev mock with two providers offered: one button per provider in the
 * server's order (Ever ID first), the first in the brand style, each starting its own provider's
 * sign-in; the development email form stays below them. Under them, the operator's own Terms and
 * Privacy Policy, each only with an address to read it at.
 */

import { installMock, type MockOptions } from "@ever-pay/api-client/mock";
import { setLocale } from "@ever-pay/kit";
import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { App } from "../src/App";

const realFetch = globalThis.fetch;

/** A deployment that offers both providers, and names the pages it is given. */
function deployment(pages: Pick<MockOptions, "termsUrl" | "privacyUrl"> = {}) {
  globalThis.fetch = realFetch;
  installMock({
    latencyMs: 0,
    signedIn: false,
    signInProviders: [
      { id: "ever_id", label: "Ever ID", login_url: "/auth/login/ever-id" },
      { id: "rauthy", label: "Rauthy", login_url: "/auth/login/rauthy" },
    ],
    ...pages,
  });
}

beforeAll(() => {
  setLocale("en-US");
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

beforeEach(() => deployment());
afterEach(() => cleanup());

const slow = { timeout: 8000 };

/** The sign-in page once its buttons are there, so `GET /v1/meta` has answered. */
async function openSignIn() {
  window.history.pushState({}, "", "/sign-in");
  const { container } = render(() => <App />);
  await screen.findByRole("button", { name: "Sign in with Ever ID" }, slow);
  return container;
}

describe("sign-in page", () => {
  it("shows one button per offered provider, Ever ID first, above the dev login", async () => {
    window.history.pushState({}, "", "/sign-in?return_to=/flows");
    render(() => <App />);
    const ever = await screen.findByRole("button", { name: "Sign in with Ever ID" }, slow);
    const rauthy = screen.getByRole("button", { name: "Sign in with Rauthy" });
    // Ever ID comes before Rauthy in the document
    expect(ever.compareDocumentPosition(rauthy) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByLabelText("Email")).toBeTruthy();
    expect(screen.queryByText(/Sign-in is not configured/)).toBeNull();
  });

  it("links the operator's Terms and Privacy Policy before anyone signs in", async () => {
    deployment({
      termsUrl: "https://example.com/terms",
      privacyUrl: "https://example.com/privacy",
    });
    const page = await openSignIn();
    expect(page.textContent).toContain(
      "By continuing you agree to the Terms and acknowledge the Privacy Policy.",
    );
    const address = (name: string) => screen.getByRole("link", { name }).getAttribute("href");
    expect(address("Terms")).toBe("https://example.com/terms");
    expect(address("Privacy Policy")).toBe("https://example.com/privacy");
  });

  it("names only the document that has an address", async () => {
    deployment({ termsUrl: "https://example.com/terms" });
    const onlyTerms = await openSignIn();
    expect(onlyTerms.textContent).toContain("By continuing you agree to the Terms.");
    expect(onlyTerms.textContent).not.toContain("Privacy Policy");
    cleanup();

    deployment({ privacyUrl: "https://example.com/privacy" });
    const onlyPrivacy = await openSignIn();
    expect(onlyPrivacy.textContent).toContain("By continuing you acknowledge the Privacy Policy.");
    expect(onlyPrivacy.textContent).not.toContain("Terms");
  });

  it("claims no agreement when the operator names neither", async () => {
    const page = await openSignIn();
    expect(page.textContent).not.toMatch(/By continuing|Terms|Privacy Policy/);
  });
});
