// Compares the parser with KaTeX's: the tree of every formula in tests/, in display and inline
// style. Run it from the repository: node <this file> [formula ...]

import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import katex from "katex";
import { SETTINGS, listFormulas } from "./formulas.mjs";

const engine = fileURLToPath(new URL("..", import.meta.url));

// What only one side keeps, and says nothing about the tree.
const IGNORED = new Set(["loc", "token", "leqno"]);

function normalize(value) {
  if (Array.isArray(value)) {
    return value.map((item) => normalize(item ?? null));
  }
  if (value === null || typeof value !== "object") {
    return value;
  }
  const entries = Object.entries(value)
    .filter(([key, item]) => !IGNORED.has(key) && item !== undefined && item !== null)
    .filter(([, item]) => item !== false)
    .map(([key, item]) => [key, normalize(item)]);
  return Object.fromEntries(entries.sort(([a], [b]) => (a < b ? -1 : 1)));
}

function parseWithKatex(formula, displayMode) {
  try {
    return katex.__parse(formula, { ...SETTINGS, displayMode });
  } catch (error) {
    if (error instanceof katex.ParseError) {
      return { error: error.rawMessage };
    }
    return { internal: true };
  }
}

function firstDifference(expected, actual, at = "") {
  if (typeof expected !== "object" || typeof actual !== "object" || !expected || !actual) {
    return Object.is(expected, actual)
      ? null
      : `${at}: ${JSON.stringify(expected)} but ${JSON.stringify(actual)}`;
  }
  for (const key of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
    const difference = firstDifference(expected[key], actual[key], `${at}/${key}`);
    if (difference) {
      return difference;
    }
  }
  return null;
}

const given = process.argv.slice(2);
const formulas = given.length > 0 ? given : listFormulas();
const jobs = formulas.flatMap((formula) => [
  [formula, true],
  [formula, false],
]);
const output = execFileSync(
  "cargo",
  ["run", "--quiet", "--release", "-p", "ratex-parser", "--example", "parse"],
  { cwd: engine, input: JSON.stringify(jobs), maxBuffer: 2 ** 30, encoding: "utf8" },
);
const trees = output.trimEnd().split("\n");
let failed = 0;
jobs.forEach(([formula, displayMode], index) => {
  const actual = JSON.parse(trees[index]);
  const difference = firstDifference(
    normalize(parseWithKatex(formula, displayMode)),
    normalize(actual.internal ? { internal: true } : actual),
  );
  if (difference) {
    failed += 1;
    console.log(`${displayMode ? "display" : "inline "} ${formula}\n        ${difference}`);
  }
});
console.log(`${jobs.length - failed} of ${jobs.length} trees agree`);
process.exitCode = failed > 0 ? 1 : 0;
