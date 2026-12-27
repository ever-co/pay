// SPDX-License-Identifier: Apache-2.0

/** @type {import('@docusaurus/plugin-content-docs').SidebarsConfig} */
const sidebars = {
  docs: [
    "index",
    "quickstart",
    "concepts",
    {
      type: "category",
      label: "Money",
      collapsed: false,
      items: ["pipes", "compliance", "test-clocks"],
    },
    {
      type: "category",
      label: "Integrate",
      collapsed: false,
      items: ["webhooks", "live", "mandates-and-agents", "mcp", "sdks", "cli", "errors"],
    },
    {
      type: "category",
      label: "Run and extend",
      collapsed: false,
      items: ["self-hosting", "plugins", "ever-now"],
    },
    { type: "link", label: "API reference", href: "pathname:///docs/api/" },
  ],
};

export default sidebars;
