// SPDX-License-Identifier: Apache-2.0
// Runs synchronously in <head> before first paint (served as /theme-init.js; the CSP forbids
// inline scripts). Dark is the default; light only when the stored choice says so, or when the
// stored choice is "system" and the OS prefers light. Tiny and dependency-free on purpose.
(() => {
  try {
    const stored = localStorage.getItem("ever-pay-theme");
    const light =
      stored === "light" ||
      (stored === "system" && window.matchMedia("(prefers-color-scheme: light)").matches);
    document.documentElement.classList.toggle("light", light);
  } catch {
    // Storage blocked: keep the dark default.
  }
})();
