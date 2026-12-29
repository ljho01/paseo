// Compares what the engine draws with KaTeX's rendering in Electron: the position, size, font and
// color of every character, line, box and path of every formula in tests/, in display and inline
// style. It measures in the parity Electron, so it needs a fixture daemon
// (packages/app/gpui/parity). Run it from the repository:
//
//   node <this file> [--px <font size>] [formula ...]

import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { SETTINGS, listFormulas } from "./formulas.mjs";
import { readPath } from "./svg-path.mjs";

const engine = fileURLToPath(new URL("..", import.meta.url));
const app = path.resolve(engine, "../../../app");
const katexDist = path.dirname(createRequire(import.meta.url).resolve("katex"));

/** Large, so that rounding to pixels does not matter, and no ascent is half a pixel over. */
const DEFAULT_FONT_SIZE = 999.99;
const BATCH = 100;

const given = process.argv.slice(2);
const fontSize = given[0] === "--px" ? Number(given.splice(0, 2)[1]) : DEFAULT_FONT_SIZE;
const formulas = given.length > 0 ? given : listFormulas();
const jobs = formulas.flatMap((formula) => [
  [formula, true],
  [formula, false],
]);

// ── In the page ─────────────────────────────────────────────────────────

async function prepare({ katexSource, css, fonts, fontSize }) {
  for (const { name, data } of fonts) {
    const [, family, face] = /^(.*)-(.*)$/.exec(name);
    const bytes = Uint8Array.from(atob(data), (char) => char.charCodeAt(0));
    const font = new FontFace(family, bytes, {
      weight: face.startsWith("Bold") ? "bold" : "normal",
      style: face.endsWith("Italic") ? "italic" : "normal",
    });
    document.fonts.add(await font.load());
  }
  const module = { exports: {} };
  new Function("module", "exports", katexSource)(module, module.exports);
  const style = document.createElement("style");
  // The counter of the equations starts again for each formula. Its number becomes text, which can
  // be measured, of three parts like the counter.
  style.textContent = `${css}
    .compared { counter-reset: katexEqnNo }
    .compared .katex { font-size: ${fontSize}px }
    .compared .eqn-num::before { content: none !important }`;
  document.head.append(style);
  const host = document.createElement("div");
  host.className = "enrm-text";
  host.style.cssText = `position: fixed; left: 0; top: 0; color: rgb(1, 2, 3);
    width: ${fontSize * 60}px; font-size: ${fontSize / 1.21}px; line-height: 1`;
  document.body.append(host);
  window.comparison = { katex: module.exports, host };
}

/** Everything is in physical pixels here, as the engine has it. */
function measure({ jobs, settings }) {
  const { katex, host } = window.comparison;
  const physical = (pixels) => pixels * window.devicePixelRatio;
  const metrics = new Map();
  const canvas = document.createElement("canvas").getContext("2d");
  /** The ascent of a font, which the browser rounds to physical pixels as it does the descent. */
  const ascentOf = (style, height) => {
    const key = `${style.fontStyle} ${style.fontWeight} 1000px ${style.fontFamily}`;
    if (!metrics.has(key)) {
      canvas.font = key;
      const { fontBoundingBoxAscent, fontBoundingBoxDescent } = canvas.measureText("x");
      metrics.set(key, [fontBoundingBoxAscent / 1000, fontBoundingBoxDescent / 1000]);
    }
    const size = physical(Number.parseFloat(style.fontSize));
    // The browser cuts the size to two decimals, and the style has it rounded already.
    const hundredths = Math.trunc(Math.fround(Math.fround(size) * 100));
    const rounded = [0, 1, -1].map((step) =>
      metrics.get(key).map((part) => Math.round((part * (hundredths + step)) / 100)),
    );
    const isSeen = ([ascent, descent]) => ascent + descent === Math.round(physical(height));
    return (rounded.find(isSeen) ?? rounded[0])[0] / window.devicePixelRatio;
  };
  const colorOf = (color) => {
    if (color === "rgb(1, 2, 3)") return null;
    const [r, g, b, a = 1] = color.match(/[\d.]+/g).map(Number);
    return [r, g, b, a];
  };
  const fontOf = (style) => {
    const family = /^"?KaTeX_([^",]*)/.exec(style.fontFamily)?.[1] ?? style.fontFamily;
    const bold = Number(style.fontWeight) >= 600 ? "Bold" : "";
    const italic = style.fontStyle === "italic" ? "Italic" : "";
    return `${family}-${bold + italic || "Regular"}`;
  };
  const segmenter = new Intl.Segmenter();

  const measurePart = (part) => {
    const probe = document.createElement("span");
    probe.style.display = "inline-block";
    part.prepend(probe);
    const baseline = probe.getBoundingClientRect().bottom;
    probe.remove();
    const rect = part.getBoundingClientRect();
    const x = (pixels) => physical(pixels - rect.left);
    const y = (pixels) => physical(pixels - baseline);
    const box = (rect) => [x(rect.left), y(rect.top), physical(rect.width), physical(rect.height)];
    const items = [];

    const addText = (node) => {
      const style = getComputedStyle(node.parentElement);
      const color = colorOf(style.color);
      const range = document.createRange();
      for (const { segment, index } of segmenter.segment(node.data)) {
        range.setStart(node, index);
        range.setEnd(node, index + segment.length);
        const glyph = range.getClientRects()[0];
        if (!glyph || segment === "\u200b") continue;
        const text = {
          kind: "text",
          text: segment,
          font: fontOf(style),
          at: [x(glyph.left), y(glyph.top + ascentOf(style, glyph.height))],
          size: physical(Number.parseFloat(style.fontSize)),
          width: physical(glyph.width),
          color,
        };
        if (style.textShadow !== "none") {
          const [dx, dy] = style.textShadow.replace(/rgba?\(.*?\)/, "").match(/[-\d.]+/g);
          const at = [text.at[0] + physical(dx), text.at[1] + physical(dy)];
          items.push({ ...text, at, shadow: true });
        }
        items.push(text);
      }
    };

    const addSvg = (svg) => {
      const color = colorOf(getComputedStyle(svg).color);
      const at = box(svg.getBoundingClientRect());
      const lines = [...svg.querySelectorAll("line")];
      if (lines.length > 0) {
        const slope = (line) => {
          const [y1, y2] = ["y1", "y2"].map((name) => line[name].baseVal.value);
          return y2 > y1;
        };
        items.push({
          kind: "strokes",
          at,
          thickness: physical(Number.parseFloat(getComputedStyle(lines[0]).strokeWidth)),
          falls: lines.some(slope),
          rises: lines.some((line) => !slope(line)),
          color,
        });
      }
      for (const path of svg.querySelectorAll("path")) {
        const { a, d, e, f } = path.getScreenCTM();
        items.push({
          kind: "image",
          at,
          data: path.getAttribute("d"),
          transform: [physical(a), physical(d), x(e), y(f)],
          color,
        });
      }
    };

    const addBox = (element) => {
      const style = getComputedStyle(element);
      const rect = element.getBoundingClientRect();
      const sides = ["Top", "Right", "Bottom", "Left"];
      const [top, right, bottom, left] = sides.map((side) =>
        style[`border${side}Style`] === "none"
          ? 0
          : physical(Number.parseFloat(style[`border${side}Width`])),
      );
      const isDashed = sides.some((side) => style[`border${side}Style`] === "dashed");
      const background = colorOf(style.backgroundColor);
      const isFilled = background !== null && background[3] > 0;
      const at = box(rect);
      if (element.classList.contains("rule")) {
        items.push({ kind: "rule", at, color: colorOf(style.borderTopColor) });
      } else if (element.classList.contains("vertical-separator")) {
        const end = x(rect.right);
        items.push({
          kind: "separator",
          at: [end, at[1], at[3]],
          thickness: right,
          dashed: isDashed,
          color: colorOf(style.borderRightColor),
        });
      } else if (top > 0 || right > 0 || isFilled) {
        items.push({
          kind: "frame",
          at,
          background: isFilled ? background : null,
          border: top,
          angle: right > 0 && left === 0,
          color: colorOf(style.borderTopColor),
        });
      } else if (bottom > 0) {
        items.push({
          kind: "line",
          at: [at[0], y(rect.bottom), at[2]],
          thickness: bottom,
          dashed: isDashed,
          color: colorOf(style.borderBottomColor),
        });
      }
    };

    const walk = (element) => {
      for (const node of element.childNodes) {
        if (node.nodeType === Node.TEXT_NODE) {
          addText(node);
        } else if (node.localName === "svg") {
          addSvg(node);
        } else {
          addBox(node);
          walk(node);
        }
      }
    };
    walk(part);
    return {
      width: physical(rect.width),
      above: -y(rect.top),
      below: y(rect.bottom),
      baseline,
      right: rect.right,
      items: items.filter((item) => item.color?.[3] !== 0 || item.background),
    };
  };

  return jobs.map(([formula, displayMode]) => {
    let html;
    try {
      html = katex.renderToString(formula, { ...settings, displayMode });
    } catch (error) {
      return { error: String(error.message), internal: true };
    }
    host.innerHTML = `<div class="compared">${html}</div>`;
    const error = host.querySelector(".katex-error");
    if (error) {
      return { error: error.title, internal: false };
    }
    const root = host.querySelector(".katex-html");
    // KaTeX's MathML for ‼ is not closed as HTML needs it, and hides what comes after.
    if (root.closest(".katex-mathml")) {
      return { hidden: true };
    }
    host.querySelectorAll(".eqn-num").forEach((element, index) => {
      element.replaceChildren("(", String(index + 1), ")");
    });
    const lines = [{ bases: [] }];
    let tag = null;
    for (const part of root.children) {
      if (part.classList.contains("newline")) {
        lines.push({ bases: [] });
      } else if (part.classList.contains("tag")) {
        tag = measurePart(part);
        tag.gap = physical(root.getBoundingClientRect().right - tag.right);
      } else {
        lines.at(-1).bases.push(measurePart(part));
      }
    }
    const start = lines[0].bases[0]?.baseline ?? 0;
    for (const part of [...lines.flatMap((line) => line.bases), ...(tag ? [tag] : [])]) {
      part.baseline = physical(part.baseline - start);
    }
    host.replaceChildren();
    return { lines, tag };
  });
}

/** The widths of characters that KaTeX's fonts lack, by the engine's names for them. */
function measureRuns(names) {
  const { host } = window.comparison;
  host.innerHTML = '<span class="katex"><span></span></span>';
  const span = host.querySelector(".katex > span");
  span.style.whiteSpace = "nowrap";
  const widthOf = (text) => {
    span.textContent = text;
    return span.getBoundingClientRect().width * window.devicePixelRatio;
  };
  const widths = names.map((name) => {
    const [, list, text] = /^(\[.*?\]) ([^\]]*)$/s.exec(name);
    const [font, isLastFont, missing, size] = JSON.parse(list);
    const [, family, face] = /^(.*)-(.*)$/.exec(font);
    span.style.fontFamily = `KaTeX_${family}${isLastFont ? "" : ', "Times New Roman", serif'}`;
    span.style.fontWeight = face.startsWith("Bold") ? "bold" : "normal";
    span.style.fontStyle = face.endsWith("Italic") ? "italic" : "normal";
    span.style.fontSize = `${size / window.devicePixelRatio}px`;
    // Many times, because a width is rounded. The bar is of no script, and nothing moves closer
    // to it.
    const many = (part) => widthOf(missing + part.repeat(33)) - widthOf(missing + part);
    return [name, (many(`|${text}`) - many("|")) / 32];
  });
  host.replaceChildren();
  return Object.fromEntries(widths);
}

// ── Here ────────────────────────────────────────────────────────────────

/** The points of a path as far as its image shows them. Some are 400 em away. */
function clip(path, [left, top, width, height]) {
  const into = (value, start, size) => Math.min(Math.max(value, start), start + size);
  return path.map(([name, ...points]) => [
    name,
    ...points.map(([x, y]) => [into(x, left, width), into(y, top, height)]),
  ]);
}

/** KaTeX writes some paths twice over, which looks the same. */
function withoutRepeats(path) {
  const parts = [];
  for (const command of path) {
    if (command[0] === "M") parts.push([]);
    parts.at(-1).push(command);
  }
  const seen = new Set();
  const isNew = (key) => !seen.has(key) && seen.add(key);
  return parts.filter((part) => isNew(JSON.stringify(part))).flat();
}

const round = (value) => Math.round(value * 1e3) / 1e3;

let tolerance = 0;

/** How two values differ, or null. */
function difference(expected, actual, name) {
  if (typeof expected === "number" && typeof actual === "number") {
    return Math.abs(expected - actual) <= tolerance
      ? null
      : `${name} ${round(expected)} but ${round(actual)}`;
  }
  if (Array.isArray(expected) && Array.isArray(actual)) {
    if (expected.length !== actual.length) {
      return `${name} has ${expected.length} but ${actual.length}`;
    }
    for (const [index, value] of expected.entries()) {
      const found = difference(value, actual[index], `${name}[${index}]`);
      if (found) return found;
    }
    return null;
  }
  return Object.is(expected, actual) ? null : `${name} ${expected} but ${actual}`;
}

const COMPARED = {
  text: ["at", "size", "font", "shadow", "color"],
  line: ["at", "thickness", "dashed", "color"],
  separator: ["at", "thickness", "dashed", "color"],
  rule: ["at", "color"],
  frame: ["at", "border", "angle", "background", "color"],
  strokes: ["at", "thickness", "rises", "falls", "color"],
  image: ["at", "path", "color"],
};

function compareItems(expected, actual) {
  const label = (item) => (item.kind === "text" ? JSON.stringify(item.text) : item.kind);
  const left = [...actual];
  for (const item of expected) {
    let closest = null;
    let least = Number.POSITIVE_INFINITY;
    left.forEach((candidate, index) => {
      if (candidate.kind !== item.kind || candidate.text !== item.text) return;
      if (Boolean(candidate.shadow) !== Boolean(item.shadow)) return;
      const distance =
        Math.abs(candidate.at[0] - item.at[0]) + Math.abs(candidate.at[1] - item.at[1]);
      if (distance < least) [closest, least] = [index, distance];
    });
    if (closest === null) return `${label(item)} is missing at ${item.at.map(round)}`;
    const [candidate] = left.splice(closest, 1);
    for (const name of COMPARED[item.kind]) {
      const values = [item, candidate].map((side) => side[name] ?? false);
      const found = difference(...values, `${label(item)} ${name}`);
      if (found) return found;
    }
  }
  return left.length > 0 ? `${label(left[0])} is extra at ${left[0].at.map(round)}` : null;
}

/** The engine gives a run of characters that a font lacks in one piece. */
function joinFallback(expected, actual) {
  const runs = actual.filter((item) => item.fallback && [...item.text].length > 1);
  // The browser paints the shadow of a character right before it.
  const items = expected.toSorted((a, b) => Boolean(b.shadow) - Boolean(a.shadow));
  let next = 0;
  for (const run of runs.toSorted((a, b) => Boolean(b.shadow) - Boolean(a.shadow))) {
    for (let start = next; start < items.length; start += 1) {
      let [text, end] = ["", start];
      while (items[end]?.kind === "text" && run.text.startsWith(text + items[end].text)) {
        text += items[end].text;
        end += 1;
        if (text === run.text) break;
      }
      if (text !== run.text) continue;
      // Text from right to left starts at its left end.
      const left = Math.min(...items.slice(start, end).map((item) => item.at[0]));
      items.splice(start, end - start, { ...items[start], at: [left, items[start].at[1]], text });
      next = start + 1;
      break;
    }
  }
  return items;
}

function comparePicture(expected, actual) {
  if (expected.hidden) return null;
  if (expected.error || actual.error) {
    return expected.error && actual.error
      ? difference(expected.internal, actual.internal, "internal error")
      : `error ${expected.error} but ${actual.error}`;
  }
  const counts = (picture) => picture.lines.map((line) => line.bases.length);
  const found = difference(counts(expected), counts(actual), "bases");
  if (found) return found;
  const comparePart = (part, own, baseline) =>
    difference(part.baseline, baseline, "baseline") ??
    compareItems(joinFallback(part.items, own.items), own.items) ??
    difference(part.width, own.width, "width") ??
    difference(part.above, own.above, "above") ??
    difference(part.below, own.below, "below");
  for (const [index, line] of actual.lines.entries()) {
    for (const [position, base] of line.bases.entries()) {
      const found = comparePart(expected.lines[index].bases[position], base, line.baseline);
      if (found) return found;
    }
  }
  if (!expected.tag || !actual.tag) {
    return difference(Boolean(expected.tag), Boolean(actual.tag), "tag");
  }
  return (
    difference(expected.tag.gap, 0, "distance of the tag from the right") ??
    comparePart(expected.tag, actual.tag, actual.tag.baseline)
  );
}

/** The characters that KaTeX's fonts lack, as the engine measures them: a run in a font. */
function runEngine(advances) {
  const output = execFileSync(
    "cargo",
    ["run", "--quiet", "--release", "-p", "ratex-layout", "--example", "display_list"],
    {
      cwd: engine,
      input: JSON.stringify({ formulas: jobs, advances, fontSize, deviceScale }),
      maxBuffer: 2 ** 30,
      encoding: "utf8",
    },
  );
  return output.trimEnd().split("\n").map((line) => JSON.parse(line));
}

const itemsOf = (picture) =>
  [...(picture.lines ?? []).flatMap((line) => line.bases), picture.tag].flatMap(
    (part) => part?.items ?? [],
  );

const { launchElectron } = await import(pathToFileURL(path.join(app, "gpui/parity/launch.mjs")));
const { readState } = await import(pathToFileURL(path.join(app, "gpui/parity/paths.mjs")));
const styles = readFileSync(
  path.join(app, "src/components/markdown/katex-styles.web.ts"),
  "utf8",
);
const css = /KATEX_BASE_CSS\s*=\s*'([^']*)'/.exec(styles)[1].replaceAll("\\n", "\n");
const fonts = readdirSync(path.join(katexDist, "fonts"))
  .filter((file) => file.endsWith(".woff2"))
  .map((file) => ({
    name: path.basename(file, ".woff2"),
    data: readFileSync(path.join(katexDist, "fonts", file), "base64"),
  }));

const electron = await launchElectron(await readState());
const expected = [];
let deviceScale = 1;
let advances = {};
try {
  const katexSource = readFileSync(path.join(katexDist, "katex.min.js"), "utf8");
  await electron.page.waitForLoadState("load");
  await electron.page.evaluate(prepare, { katexSource, css, fonts, fontSize });
  deviceScale = await electron.page.evaluate(() => window.devicePixelRatio);
  for (let start = 0; start < jobs.length; start += BATCH) {
    const batch = jobs.slice(start, start + BATCH);
    const settings = SETTINGS;
    expected.push(...(await electron.page.evaluate(measure, { jobs: batch, settings })));
  }
  const names = runEngine(advances).flatMap(itemsOf).flatMap((item) => item.fallback ?? []);
  advances = await electron.page.evaluate(measureRuns, names);
} finally {
  await electron.close();
}

/**
 * In physical pixels. The browser lays out in 64ths of them, and the engine's arrows are 400 em
 * wide in single precision.
 */
const TOLERANCE = 1.2 / 64 + fontSize * deviceScale * 6e-5;

let failed = 0;
for (const [index, actual] of runEngine(advances).entries()) {
  for (const item of itemsOf(expected[index])) {
    if (item.kind !== "image") continue;
    item.path = clip(withoutRepeats(readPath(item.data, item.transform)), item.at);
  }
  for (const item of itemsOf(actual)) {
    if (item.kind === "image") item.path = clip(item.path, item.at);
  }
  // The engine gets the width of a run in a font of the system from the page, rounded.
  tolerance = TOLERANCE + itemsOf(actual).filter((item) => item.fallback).length / 64;
  const found = comparePicture(expected[index], actual);
  if (found) {
    failed += 1;
    const [formula, displayMode] = jobs[index];
    console.log(`${displayMode ? "display" : "inline "} ${formula}\n        ${found}`);
  }
}
console.log(`${jobs.length - failed} of ${jobs.length} pictures agree`);
process.exitCode = failed > 0 ? 1 : 0;
