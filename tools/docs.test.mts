import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";

const root = join(import.meta.dirname, "..");

// Agents load these pages in full at the start of every session.
const WORD_LIMITS = { "AGENTS.md": 1000, "PRODUCT.md": 1200, "ARCHITECTURE.md": 1500 };

for (const [page, limit] of Object.entries(WORD_LIMITS)) {
  test(`${page} has at most ${limit} words`, () => {
    const words = readFileSync(join(root, page), "utf8").trim().split(/\s+/).length;
    assert.ok(
      words <= limit,
      `${page} has ${words} words. Report this instead of cutting text your task isn't about.`,
    );
  });
}

function headingAnchors(file: string): string[] {
  return [...readFileSync(file, "utf8").matchAll(/^#+ (.+)$/gm)].map(([, heading]) =>
    heading!.toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, "").replaceAll(" ", "-"));
}

test("links in documents lead to existing files and headings", () => {
  const documents = execFileSync(
    "git", ["ls-files", "--cached", "--others", "--exclude-standard", "*.md"],
    { cwd: root, encoding: "utf8" },
  ).trim().split("\n").filter((document) => existsSync(join(root, document)));

  const dead = documents.flatMap((document) =>
    [...readFileSync(join(root, document), "utf8").matchAll(/\]\(([^)\s]+)\)/g)]
      .map(([, link]) => link!)
      .filter((link) => {
        if (/^[a-z]+:/.test(link)) return false;
        const [path, anchor] = link.split("#");
        const target = path ? join(root, dirname(document), path) : join(root, document);
        return !existsSync(target)
          || (anchor !== undefined && !headingAnchors(target).includes(anchor));
      })
      .map((link) => `${document}: ${link}`));
  assert.deepEqual(dead, []);
});
