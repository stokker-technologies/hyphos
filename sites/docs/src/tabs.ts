// Hyphos — SPDX-License-Identifier: Apache-2.0
// Show Neighbouring Code Blocks in Several Languages as One Set of Tabs.

import type { Code, Root, RootContent } from "mdast";
import { SKIP, visit } from "unist-util-visit";

/** Fence Languages That Form Tabs, in the Order Every Product Site Shows Them. */
const LANGUAGES = new Map([
  ["rust", "Rust"],
  ["python", "Python"],
  ["csharp", "C#"],
  ["cpp", "C++"],
]);

/** The Elements components/MarkdownContent.astro Turns Into Starlight's Synced Tabs. */
export const TABS = "language-tabs";
export const TAB = "language-tab";

/** Group Fences That Follow Each Other Directly, Each in Another Language; on GitHub They Stay a Plain Sequence. */
export function remarkTabs() {
  return (tree: Root) => {
    visit(tree, "code", (_node, index, parent) => {
      if (!parent || index === undefined) {
        return;
      }
      const run: Code[] = [];
      for (const sibling of parent.children.slice(index)) {
        if (sibling.type !== "code" || !LANGUAGES.has(sibling.lang ?? "") || run.some((code) => code.lang === sibling.lang)) {
          break;
        }
        run.push(sibling);
      }
      if (run.length < 2) {
        return;
      }
      const languages = [...LANGUAGES.keys()];
      const ordered = run.toSorted((left, right) => languages.indexOf(left.lang ?? "") - languages.indexOf(right.lang ?? ""));
      const tabs = ordered.map((code) => element(TAB, [code], { label: LANGUAGES.get(code.lang ?? "") ?? "" }));
      parent.children.splice(index, run.length, element(TABS, tabs));
      return [SKIP, index + 1];
    });
  };
}

function element(name: string, children: RootContent[], properties: Record<string, string> = {}): RootContent {
  return { type: "blockquote", data: { hName: name, hProperties: properties }, children } as RootContent;
}
