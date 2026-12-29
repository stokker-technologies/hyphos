// Hyphos — SPDX-License-Identifier: Apache-2.0
// Prove Link Routing and Language Tabs.

import assert from "node:assert/strict";
import { join, resolve } from "node:path";
import { test } from "node:test";
import type { Root, RootContent } from "mdast";
import { remarkGuides } from "../src/guides.ts";
import { remarkTabs } from "../src/tabs.ts";

const code = (lang: string, value = lang): RootContent => ({ type: "code", lang, value });

const label = (tab: RootContent) => (tab.data as { hProperties?: { label?: string } } | undefined)?.hProperties?.label;

/** The Tab Labels at Each Top-Level Position, or the Fence Language Where No Tabs Formed. */
function shape(children: RootContent[]): unknown[] {
  const tree: Root = { type: "root", children };
  remarkTabs()(tree);
  return tree.children.map((node) =>
    node.type === "blockquote" ? node.children.map(label) : node.type === "code" ? node.lang : node.type,
  );
}

test("relative links cross guide folders and retain repository targets", () => {
  const root = resolve("repository");
  const link = (url: string) => ({ type: "link" as const, url, children: [] });
  const tree: Root = {
    type: "root",
    children: [
      { type: "heading", depth: 1, children: [] },
      {
        type: "paragraph",
        children: [link("sdks/rust.md#errors"), link("../index.md"), link("../../examples/feather/README.md"), link("#here")],
      },
    ],
  };
  remarkGuides({ root, base: "/dev/", source: "https://example.test/source/" })()(tree, { path: join(root, "docs/guides/nodes.md") });
  assert.deepEqual(tree.children, [
    {
      type: "paragraph",
      children: [
        link("/dev/guides/sdks/rust/#errors"),
        link("/dev/"),
        link("https://example.test/source/examples/feather/README.md"),
        link("#here"),
      ],
    },
  ]);
});

test("neighbouring languages become tabs in one order", () => {
  assert.deepEqual(shape([code("python"), code("rust")]), [["Rust", "Python"]]);
  assert.deepEqual(shape([code("cpp"), code("csharp"), code("python"), code("rust"), code("sh")]), [["Rust", "Python", "C#", "C++"], "sh"]);
});

test("a lone, repeated or separated language stays a code block", () => {
  assert.deepEqual(shape([code("rust")]), ["rust"]);
  assert.deepEqual(shape([code("rust"), code("rust")]), ["rust", "rust"]);
  assert.deepEqual(shape([code("rust"), { type: "paragraph", children: [] }, code("python")]), ["rust", "paragraph", "python"]);
  assert.deepEqual(shape([code("rust"), code("python"), code("rust"), code("python")]), [
    ["Rust", "Python"],
    ["Rust", "Python"],
  ]);
});
