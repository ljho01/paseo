// Writes the tables the engine takes from KaTeX as Rust source.
//
//   node packages/react-native-enriched-markdown/desktop/ratex/scripts/tables.mjs
//
// Run it after KaTeX changes in package-lock.json, then `cargo fmt` in the workspace.

import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { build } from "esbuild";
import { readPath } from "./svg-path.mjs";

const require = createRequire(import.meta.url);
const engine = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const katex = path.dirname(require.resolve("katex/package.json"));
const { version } = JSON.parse(await readFile(path.join(katex, "package.json"), "utf8"));

const { fontMetricsData, macros, path: paths, sqrtPath, symbols, unicodeSymbols } =
  await loadSources();
await write("ratex-font/src/data/symbols_data.rs", symbolTables());
await write("ratex-font/src/data/metrics_data.rs", metricTables());
await write("ratex-parser/src/macros_data.rs", macroTable());
await write("ratex-parser/src/unicode_symbols.rs", unicodeTable());
await write("ratex-layout/src/svg_geometry.rs", pathTable());

async function loadSources() {
  const folder = await mkdtemp(path.join(tmpdir(), "katex-tables-"));
  try {
    const outfile = path.join(folder, "sources.mjs");
    await build({
      stdin: {
        contents: `
          export { default as macros } from "./macros";
          export { default as symbols } from "./symbols";
          export { default as fontMetricsData } from "./fontMetricsData";
          export { path, sqrtPath } from "./svgGeometry";
          export { default as unicodeSymbols } from "./unicodeSymbols";
          import "./functions";
          import "./environments";`,
        resolveDir: path.join(katex, "src"),
      },
      bundle: true,
      format: "esm",
      outfile,
      logLevel: "error",
    });
    return await import(pathToFileURL(outfile).href);
  } finally {
    await rm(folder, { recursive: true });
  }
}

function symbolTables() {
  const table = (mode) =>
    entries(symbols[mode])
      // Mathematical alphanumerics are ranges, `symbols.rs` computes them.
      .filter(([name]) => name.length === 1 || name.charCodeAt(0) < 0xd800)
      .map(
        ([name, { font, group, replace }]) =>
          `(${text(name)}, SymbolFont::${camel(font)}, Group::${camel(group)}, ${replace ? `Some(${character(replace)})` : "None"}),`,
      );
  return `use crate::symbols::{Group, SymbolFont};

/// Name, font, group and the character that is drawn, sorted by name.
pub type SymbolEntry = (&'static str, SymbolFont, Group, Option<char>);

pub static MATH: &[SymbolEntry] = &[
${table("math").join("\n")}
];

pub static TEXT: &[SymbolEntry] = &[
${table("text").join("\n")}
];
`;
}

function metricTables() {
  const table = ([font, metrics]) => {
    const rows = Object.entries(metrics)
      .map(([code, row]) => [Number(code), ...row])
      .sort((a, b) => a[0] - b[0])
      .map(([code, ...row]) => `(${code}, ${row.map(float).join(", ")}),`);
    return `pub static ${font.replace("-", "_").toUpperCase()}: &[MetricsEntry] = &[\n${rows.join("\n")}\n];\n`;
  };
  return `#![allow(clippy::approx_constant)]

/// Character, depth, height, italic, skew and width, sorted by character.
pub type MetricsEntry = (u32, f64, f64, f64, f64, f64);

${Object.entries(fontMetricsData).map(table).join("\n")}`;
}

function macroTable() {
  const rows = entries(macros)
    .filter(([, body]) => typeof body === "string")
    .map(([name, body]) => `(${text(name)}, ${text(body)}),`);
  const functions = entries(macros)
    .filter(([, body]) => typeof body === "function")
    .map(([name]) => `    ${text(name)},`);
  return `/// Name and body, sorted by name.
pub static MACROS: &[(&str, &str)] = &[
${rows.join("\n")}
];

/// The macros KaTeX writes as functions. \`macro_expander.rs\` has one for each.
#[cfg(test)]
pub static FUNCTION_MACROS: &[&str] = &[
${functions.join("\n")}
];
`;
}

function unicodeTable() {
  const rows = entries(unicodeSymbols).map(
    ([letter, parts]) => `(${character(letter)}, ${text(parts)}),`,
  );
  return `/// An accented letter and the letter with its combining marks, sorted by letter.
pub static UNICODE_SYMBOLS: &[(char, &str)] = &[
${rows.join("\n")}
];
`;
}

function pathTable() {
  // The root signs that have one size. `minRuleThickness`, which would change them, is not set.
  const roots = ["sqrtMain", "sqrtSize1", "sqrtSize2", "sqrtSize3", "sqrtSize4"];
  const all = { ...paths, ...Object.fromEntries(roots.map((name) => [name, sqrtPath(name, 0, 0)])) };
  const rows = entries(all).map(
    ([name, data]) => `(${text(name)}, ${text(withoutRepeats(data).replace(/\s+/g, " "))}),`,
  );
  return `/// Name and data of KaTeX's paths, sorted by name.
pub static PATHS: &[(&str, &str)] = &[
${rows.join("\n")}
];
`;
}

/** KaTeX writes some strokes twice, for Safari, which would make their edges darker here. */
function withoutRepeats(data) {
  const starts = readPath(data).flatMap(([name], index) => (name === "M" ? [index] : []));
  const parts = new Map();
  for (const [index, text] of data.trim().split(/(?=m)/i).entries()) {
    const commands = readPath(data).slice(starts[index], starts[index + 1]);
    const key = JSON.stringify(commands);
    // A part that is left out must not move the next.
    const [x, y] = commands[0]?.[1] ?? [];
    const part = text.replace(/^m\s*-?[\d.]+[\s,]*-?[\d.]+/, `M${x} ${y}`);
    if (!parts.has(key)) parts.set(key, part);
  }
  return [...parts.values()].join("");
}

/** The entries in the order of their UTF-8 bytes, which is how Rust compares strings. */
function entries(object) {
  return Object.entries(object).sort(([a], [b]) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
}

function camel(name) {
  return name.replace(/(?:^|-)(\w)/g, (_, letter) => letter.toUpperCase()).replace(/ord$/, "Ord");
}

function float(value) {
  return Number.isInteger(value) ? value.toFixed(1) : String(value);
}

function escape(value) {
  return Array.from(value, (letter) => {
    if (letter === "\\") return "\\\\";
    if (letter === "\n") return "\\n";
    const code = letter.codePointAt(0);
    return code >= 0x20 && code < 0x7f ? letter : `\\u{${code.toString(16).toUpperCase()}}`;
  }).join("");
}

function text(value) {
  return `"${escape(value).replaceAll('"', '\\"')}"`;
}

function character(value) {
  return `'${value === "'" ? "\\'" : escape(value)}'`;
}

async function write(file, source) {
  const header = `// Written by scripts/tables.mjs from KaTeX ${version}.\n\n`;
  await writeFile(path.join(engine, "crates", file), header + source);
}
