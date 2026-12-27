// SPDX-License-Identifier: Apache-2.0
import { prepareSync } from "@ever-pay/live";
import { syncSource } from "@ever-pay/live/solid";
import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it } from "vitest";
import {
  Badge,
  Button,
  EarnedTicker,
  FeeText,
  Logo,
  setLocale,
  Table,
  TickerPauseButton,
  tickersPaused,
} from "../src/index";

setLocale("en-US");

describe("components", () => {
  it("renders a button that shows it is busy", () => {
    render(() => (
      <Button loading onClick={() => {}}>
        Pause flow
      </Button>
    ));
    const button = screen.getByRole("button", { name: /pause flow/i });
    expect(button.getAttribute("aria-busy")).toBe("true");
    expect((button as HTMLButtonElement).disabled).toBe(true);
  });

  it("renders a table with a caption, headers and row links", () => {
    render(() => (
      <Table
        caption="Payees"
        columns={[
          { header: "Name", cell: (r: { id: string; name: string }) => r.name },
          { header: "Status", cell: () => <Badge tone="success">Connected</Badge> },
        ]}
        rows={[{ id: "pye_1", name: "Alice" }]}
        rowKey={(r) => r.id}
        href={(r) => `/payees/${r.id}`}
      />
    ));
    expect(screen.getByRole("table", { name: "Payees" })).toBeTruthy();
    expect(screen.getByRole("columnheader", { name: "Status" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Alice" }).getAttribute("href")).toBe("/payees/pye_1");
  });

  it("shows a fee per second and per hour", () => {
    const { container } = render(() => (
      <FeeText
        fee={{
          per_second: "0.000166",
          per_hour: "0.60",
          currency: "USD",
          rate_exact: { num: "1", den: "60" },
        }}
      />
    ));
    expect(container.textContent).toBe("$0.000166 per second · $0.60 per hour");
    expect(container.textContent).not.toContain("%");
  });

  it("keeps the ticking number out of the live region, and pauses with one control", () => {
    const sync = prepareSync({
      flow: "flow_1",
      settled: "29.06",
      residue_nano: "0",
      rate: { num: "10", den: "3" },
      currency: "USD",
      state: "paused",
      settled_through: "2026-10-31T14:14:32.000000000Z",
      stops_at: null,
      server_now: "2026-10-31T14:14:32.000000000Z",
    });
    const { container } = render(() => (
      <>
        <TickerPauseButton />
        <EarnedTicker source={() => syncSource(sync)} currency="USD" state="Paused" />
      </>
    ));
    const number = [...container.querySelectorAll("p")].find((p) => p.textContent === "$29.06");
    expect(number?.getAttribute("aria-hidden")).toBe("true");
    const region = container.querySelector("[aria-live]");
    expect(region?.getAttribute("aria-atomic")).toBe("true");
    expect(region?.getAttribute("aria-live")).toBe("polite");
    expect(region?.textContent).toBe("Earned $29.06. Paused");
    fireEvent.click(screen.getByRole("button", { name: /pause ticking/i }));
    expect(tickersPaused()).toBe(true);
    expect(region?.getAttribute("aria-live")).toBe("off");
    fireEvent.click(screen.getByRole("button", { name: /resume ticking/i }));
  });
});

// The Ever lockup (docs/brand/ever-logo-lockup.md): the numbers every Ever product shares.
describe("Logo", () => {
  it("is the Ever lockup, named Ever Pay by default: the figure, 8 px, the wordmark", () => {
    const { container } = render(() => <Logo />);
    const logo = container.querySelector("[data-logo='ever-pay']");
    expect(logo?.getAttribute("class")).toContain("items-center");
    expect(logo?.getAttribute("class")).toContain("gap-2");
    const [figure, wordmark] = [...(logo?.children ?? [])];
    expect(logo?.children).toHaveLength(2);
    expect(figure?.getAttribute("data-logo-part")).toBe("figure");
    expect(wordmark?.getAttribute("data-logo-part")).toBe("wordmark");
    // The wordmark carries the name; the figure is decoration.
    expect(figure?.getAttribute("aria-hidden")).toBe("true");
    expect(wordmark?.getAttribute("role")).toBe("img");
    expect(wordmark?.getAttribute("aria-label")).toBe("Ever Pay");
    expect(container.querySelectorAll("[role='img']")).toHaveLength(1);
  });

  it("draws the figure in a 32 px box: white, then the gradient, turning unless motion is reduced", () => {
    const { container } = render(() => <Logo />);
    const figure = container.querySelector("[data-logo-part='figure']");
    expect(figure?.getAttribute("viewBox")).toBe("0 0 40 42");
    expect(figure?.getAttribute("class")).toContain("size-8");
    expect(figure?.getAttribute("class")).toContain("ever-turn");
    const star = figure?.querySelector("defs path");
    expect(star?.getAttribute("d")?.startsWith("M0.301305 30.0417")).toBe(true);
    expect(star?.getAttribute("fill-rule")).toBe("evenodd");
    const gradient = figure?.querySelector("linearGradient");
    const layers = [...(figure?.querySelectorAll("use") ?? [])];
    expect(layers.map((layer) => layer.getAttribute("href"))).toEqual([
      `#${star?.id}`,
      `#${star?.id}`,
    ]);
    expect(layers.map((layer) => layer.getAttribute("fill"))).toEqual([
      "white",
      `url(#${gradient?.id})`,
    ]);
    expect(gradient?.getAttribute("gradientUnits")).toBe("userSpaceOnUse");
    expect(["x1", "y1", "x2", "y2"].map((name) => gradient?.getAttribute(name))).toEqual([
      "0.807175",
      "7.04867",
      "40.6148",
      "7.78312",
    ]);
    const stops = [...(gradient?.querySelectorAll("stop") ?? [])];
    expect(stops.map((stop) => stop.getAttribute("stop-color"))).toEqual(["#FF1CF7", "#00F0FF"]);
  });

  it("draws the wordmark at one unit = one pixel, in the text colour, the letters in the middle", () => {
    const { container } = render(() => <Logo />);
    const wordmark = container.querySelector("[data-logo-part='wordmark']");
    const [left = Number.NaN, top = Number.NaN, width = Number.NaN, height = Number.NaN] = (
      wordmark?.getAttribute("viewBox") ?? ""
    )
      .split(" ")
      .map(Number);
    expect(left).toBe(0);
    expect(wordmark?.getAttribute("width")).toBe(String(width));
    expect(wordmark?.getAttribute("height")).toBe(String(height));
    // The "ever" letters run from 0 to 15.723: their middle is the box's middle.
    expect(top + height / 2).toBeCloseTo(15.723 / 2, 1);
    // The feet of "p" and "y" (18.606) stay inside the box.
    expect(top + height).toBeGreaterThan(18.606);
    expect(wordmark?.querySelectorAll("path")).toHaveLength(1);
    expect(wordmark?.querySelector("path")?.getAttribute("fill")).toBe("currentColor");
  });

  it("gives two logos on one page their own gradient and star", () => {
    const { container } = render(() => (
      <>
        <Logo />
        <Logo />
      </>
    ));
    const ids = [...container.querySelectorAll("linearGradient, defs path")].map((node) => node.id);
    expect(new Set(ids).size).toBe(4);
  });

  it("is decorative when a heading names it, and a class only places it", () => {
    const { container } = render(() => <Logo label={null} class="self-start" />);
    const logo = container.querySelector("[data-logo='ever-pay']");
    for (const part of logo?.children ?? []) expect(part.getAttribute("aria-hidden")).toBe("true");
    expect(container.querySelector("[role='img']")).toBeNull();
    expect(container.querySelector("[aria-label]")).toBeNull();
    expect(logo?.getAttribute("class")).toContain("self-start");
  });
});
