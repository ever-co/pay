// SPDX-License-Identifier: Apache-2.0
// pay-app.ever.co/docs — Docusaurus 3. Pages are plain Markdown (CommonMark, not MDX) so the same
// files are served verbatim as `.md` and listed in llms.txt by the markdown-export plugin.

import { themes as prismThemes } from "prism-react-renderer";

/** @type {import('@docusaurus/types').Config} */
const config = {
  title: "Ever Pay",
  tagline: "Pay people and services by the second.",
  favicon: "img/favicon.svg",
  url: "https://pay-app.ever.co",
  baseUrl: "/docs/",
  trailingSlash: false,
  onBrokenLinks: "throw",
  onBrokenAnchors: "throw",
  markdown: {
    format: "md",
    hooks: { onBrokenMarkdownLinks: "throw" },
  },
  i18n: { defaultLocale: "en", locales: ["en"] },
  presets: [
    [
      "classic",
      /** @type {import('@docusaurus/preset-classic').Options} */
      ({
        docs: {
          routeBasePath: "/",
          sidebarPath: "./sidebars.mjs",
          editUrl: undefined,
          showLastUpdateTime: false,
        },
        blog: false,
        pages: false,
        theme: { customCss: "./src/css/custom.css" },
        sitemap: { changefreq: "weekly", priority: 0.5 },
      }),
    ],
  ],
  plugins: ["./plugins/markdown-export.mjs"],
  themeConfig:
    /** @type {import('@docusaurus/preset-classic').ThemeConfig} */
    ({
      colorMode: { respectPrefersColorScheme: true },
      navbar: {
        // The Ever lockup (docs/brand/ever-logo-lockup.md): the figure and "ever® pay" in one image,
        // so the bar carries no second, typed name.
        logo: {
          alt: "Ever Pay",
          src: "img/ever-pay-logo.svg",
          srcDark: "img/ever-pay-logo-dark.svg",
          width: 150,
          height: 32,
        },
        items: [
          { type: "docSidebar", sidebarId: "docs", position: "left", label: "Docs" },
          { href: "pathname:///docs/api/", label: "API reference", position: "left" },
          { href: "pathname:///docs/llms.txt", label: "llms.txt", position: "right" },
          { href: "https://github.com/ever-co/pay", label: "GitHub", position: "right" },
        ],
      },
      footer: {
        style: "dark",
        links: [
          {
            title: "Start",
            items: [
              { label: "Quickstart", to: "/quickstart" },
              { label: "Concepts", to: "/concepts" },
              { label: "API reference", href: "pathname:///docs/api/" },
            ],
          },
          {
            title: "For machines",
            items: [
              { label: "llms.txt", href: "pathname:///docs/llms.txt" },
              { label: "OpenAPI", href: "pathname:///docs/openapi/ever-pay.v1.json" },
              { label: "MCP", to: "/mcp" },
            ],
          },
          {
            title: "Ever",
            items: [
              { label: "ever.co", href: "https://ever.co" },
              { label: "Compliance for integrators", to: "/compliance" },
            ],
          },
        ],
        copyright: "Ever Pay is open source under Apache-2.0.",
      },
      prism: {
        theme: prismThemes.github,
        darkTheme: prismThemes.dracula,
        additionalLanguages: ["bash", "json", "rust", "toml"],
      },
    }),
};

export default config;
