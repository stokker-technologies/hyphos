// Hyphos — SPDX-License-Identifier: Apache-2.0
// The Guides and References of One Version, Served Under the Product's Public Path.

import { fileURLToPath } from "node:url";
import { unified } from "@astrojs/markdown-remark";
import starlight from "@astrojs/starlight";
import { defineConfig } from "astro/config";
import { remarkDiagrams } from "./src/diagrams";
import { remarkGuides } from "./src/guides";
import { remarkTabs } from "./src/tabs";

// The Docs Task Selects the Path, Entry and Source Revision; Direct Runs Preview the Development Entry.
const root = fileURLToPath(new URL("../..", import.meta.url));
const entry = process.env.DOCS_ENTRY ?? "dev";
const site = "https://stokkertechnologies.ch";
const base = process.env.DOCS_BASE ?? "/products/hyphos/docs/";
const source = process.env.DOCS_SOURCE ?? "https://github.com/stokker-technologies/hyphos/blob/dev/";

export default defineConfig({
  // The Sitemap and Canonical Links Need the Full Public Address.
  site,
  base,
  outDir: `../../target/docs/${entry}`,
  // Product Pages Link Here, and Getting Started Has No Page of Its Own.
  redirects: { "/getting-started": `${base}getting-started/installation/` },
  markdown: {
    processor: unified({ remarkPlugins: [remarkGuides({ root, base, source }), remarkDiagrams(), remarkTabs] }),
  },
  integrations: [
    starlight({
      title: "Hyphos",
      // Notes Such as :::caution Render Only in Directories Starlight Processes.
      markdown: { processedDirs: ["../../docs"] },
      logo: {
        light: "../../branding/simplified-free-light-plain.svg",
        dark: "../../branding/simplified-free-dark-plain.svg",
        replacesTitle: false,
      },
      components: { MarkdownContent: "./src/components/MarkdownContent.astro" },
      // The Build Makes These Files From branding/ for the Entry.
      favicon: "/favicon.svg",
      head: [
        { tag: "meta", attrs: { property: "og:image", content: `${site}${base}preview.png` } },
        { tag: "meta", attrs: { property: "og:image:alt", content: "The Hyphos logo" } },
        { tag: "meta", attrs: { name: "twitter:card", content: "summary" } },
      ],
      customCss: ["./src/theme.css", "./src/diagrams.css"],
      expressiveCode: {
        customizeTheme(theme) {
          theme.fg = "var(--foreground)";
          theme.colors["editor.foreground"] = "var(--foreground)";
          theme.settings = [
            { scope: ["comment", "punctuation.definition.comment"], settings: { foreground: "var(--muted-foreground)" } },
            { scope: ["keyword", "storage", "constant.language"], settings: { foreground: "var(--link)" } },
            { scope: ["string", "entity.name", "support", "constant.numeric"], settings: { foreground: "var(--foreground)" } },
          ];
          return theme;
        },
        styleOverrides: {
          borderRadius: "var(--brand-radius)",
          borderColor: "var(--border)",
          codeBackground: "var(--muted)",
          codeForeground: "var(--foreground)",
          codeSelectionBackground: "var(--input)",
          frames: {
            editorBackground: "var(--muted)",
            terminalBackground: "var(--muted)",
            editorActiveTabBackground: "var(--muted)",
            editorActiveTabForeground: "var(--foreground)",
            editorTabBarBackground: "var(--background)",
            terminalTitlebarBackground: "var(--background)",
            terminalTitlebarForeground: "var(--foreground)",
            inlineButtonForeground: "var(--foreground)",
            inlineButtonBorder: "var(--input)",
            frameBoxShadowCssValue: "none",
          },
        },
      },
      social: [{ icon: "github", label: "Source", href: "https://github.com/stokker-technologies/hyphos" }],
      // Every Product Site Uses These Top Groups in This Order: Overview, Getting Started, Tutorials, Guides, Reference, Explanation,
      // Roadmap, Changelog. A Group Without Content Is Left Out, and Contributor Pages Come Last in Theirs.
      sidebar: [
        { label: "Overview", items: ["index"] },
        { label: "Getting Started", items: ["getting-started/installation", "getting-started/quickstart"] },
        { label: "Tutorials", items: ["tutorials/first-node"] },
        {
          label: "Guides",
          items: [
            { label: "SDKs", items: ["guides/sdks/rust", "guides/sdks/python"] },
            {
              label: "Call Nodes",
              items: [
                "guides/hosts/connect",
                "guides/hosts/operations",
                "guides/hosts/long-work",
                "guides/hosts/leases",
                "guides/hosts/pins",
              ],
            },
            {
              label: "Write Nodes",
              items: ["guides/nodes/operations", "guides/nodes/hardware", "guides/nodes/radio", "guides/nodes/test"],
            },
            "guides/flash",
            "guides/troubleshooting",
            { label: "Contributing", items: ["guides/contributing", "guides/hardware-bench"] },
          ],
        },
        {
          label: "Reference",
          items: [
            "reference/rust",
            "reference/python",
            "reference/cli",
            "reference/operations",
            "reference/board",
            "reference/downloads",
            "reference/wire",
          ],
        },
        {
          label: "Explanation",
          items: ["explanation/how-hyphos-works", "explanation/mesh", "explanation/hardware-safety", "explanation/architecture"],
        },
        { label: "Changelog", items: [{ label: "Releases", link: "https://github.com/stokker-technologies/hyphos/releases" }] },
      ],
    }),
  ],
});
