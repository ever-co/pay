// SPDX-License-Identifier: Apache-2.0
/** Theme runtime: dark by default, light by explicit choice, or following the OS on request. */

import { createSignal } from "solid-js";

export type ThemePreference = "dark" | "light" | "system";

const KEY = "ever-pay-theme";

function stored(): ThemePreference {
  try {
    const value = localStorage.getItem(KEY);
    return value === "light" || value === "system" ? value : "dark";
  } catch {
    return "dark";
  }
}

function systemLight(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-color-scheme: light)").matches
  );
}

/** Whether a preference resolves to light right now. */
export function resolvesLight(preference: ThemePreference): boolean {
  return preference === "light" || (preference === "system" && systemLight());
}

const [preference, setPreferenceSignal] = createSignal<ThemePreference>(
  typeof window === "undefined" ? "dark" : stored(),
);

export { preference };

/** Applies a preference to a root element (the document, or a widget's host) and remembers it. */
export function setPreference(next: ThemePreference, root?: HTMLElement): void {
  setPreferenceSignal(next);
  try {
    if (next === "dark") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, next);
  } catch {
    // Storage blocked: the choice lasts for this page only.
  }
  (root ?? document.documentElement).classList.toggle("light", resolvesLight(next));
}

/** Flips between dark and light (an explicit choice). */
export function toggleTheme(): void {
  setPreference(document.documentElement.classList.contains("light") ? "dark" : "light");
}

/** Keeps `system` in sync when the OS switches. Call once at startup. */
export function watchSystemTheme(): () => void {
  if (typeof window.matchMedia !== "function") return () => {};
  const media = window.matchMedia("(prefers-color-scheme: light)");
  const listener = () => {
    if (preference() === "system")
      document.documentElement.classList.toggle("light", media.matches);
  };
  media.addEventListener("change", listener);
  return () => media.removeEventListener("change", listener);
}
