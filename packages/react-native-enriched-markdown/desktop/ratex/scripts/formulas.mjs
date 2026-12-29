// The formulas that the engine is compared with KaTeX on.

import { readFileSync } from "node:fs";

/** The options of src/web/renderers/KaTeXRenderer.tsx. */
export const SETTINGS = {
  throwOnError: false,
  trust: false,
  maxSize: 20,
  maxExpand: 1000,
  strict: "ignore",
};

const FILES = ["golden/test_cases.txt", "compare/functions.txt", "compare/chats.txt"];

/** One formula a line. Lines that start with `##` are headings. */
export function listFormulas() {
  const lines = FILES.flatMap((file) =>
    readFileSync(new URL(`../tests/${file}`, import.meta.url), "utf8").split("\n"),
  );
  return [...new Set(lines.filter((line) => line.trim() && !line.startsWith("##")))];
}
