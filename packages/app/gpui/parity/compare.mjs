// Compares the two captures. For each scene it lists testIDs whose boxes differ,
// testIDs only one client shows, and the share of pixels that differ, and writes
// a side-by-side image (Electron, GPUI, difference).
//
//   node packages/app/gpui/parity/compare.mjs [--tolerance 0.5] [scene ...]
import { existsSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import sharp from "sharp";
import { parityRoot, readState } from "./paths.mjs";
import { loadScenes } from "./scenes.mjs";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { tolerance: { type: "string", default: "0.5" } },
});
const tolerance = Number(values.tolerance);
// A channel step below this is antialiasing noise between the two rasterizers.
const PIXEL_THRESHOLD = 24;
const outDir = path.join(parityRoot, "diff");
await mkdir(outDir, { recursive: true });

// Elements are matched by testID, and text without one by what it says. An
// identifier used more than once keeps its order of appearance.
function byIdentity(rows) {
  const found = new Map();
  for (const row of rows) {
    const identity =
      row.testID ?? (row.text ? `text:${row.text.replace(/\s+/g, " ").trim()}` : null);
    if (!identity) continue;
    let key = identity;
    for (let index = 2; found.has(key); index += 1) key = `${identity}#${index}`;
    found.set(key, row);
  }
  return found;
}

function compareLayout(electron, gpui) {
  const left = byIdentity(electron);
  const right = byIdentity(gpui);
  const moved = [];
  for (const [testID, row] of left) {
    const other = right.get(testID);
    if (!other) continue;
    const delta = row.frame.map(
      (value, index) => Math.round((other.frame[index] - value) * 100) / 100,
    );
    if (delta.some((value) => Math.abs(value) > tolerance)) {
      moved.push({ testID, electron: row.frame, gpui: other.frame, delta });
    }
  }
  return {
    shared: [...left.keys()].filter((testID) => right.has(testID)).length,
    moved,
    onlyElectron: [...left.keys()].filter((testID) => !right.has(testID)),
    onlyGpui: [...right.keys()].filter((testID) => !left.has(testID)),
  };
}

async function comparePixels(name) {
  const [electron, gpui] = ["electron", "gpui"].map((side) =>
    sharp(path.join(parityRoot, side, `${name}.png`)).removeAlpha(),
  );
  const { width, height } = await electron.metadata();
  const size = await gpui.metadata();
  const same = size.width === width && size.height === height;
  const resized = same ? gpui : gpui.resize(width, height, { fit: "fill" });
  const [a, b] = await Promise.all([electron.raw().toBuffer(), resized.raw().toBuffer()]);
  const out = Buffer.alloc(a.length, 255);
  let differing = 0;
  for (let i = 0; i < a.length; i += 3) {
    const step = Math.max(
      Math.abs(a[i] - b[i]),
      Math.abs(a[i + 1] - b[i + 1]),
      Math.abs(a[i + 2] - b[i + 2]),
    );
    if (step <= PIXEL_THRESHOLD) continue;
    differing += 1;
    out[i] = 220;
    out[i + 1] = 255 - step;
    out[i + 2] = 255 - step;
  }
  const raw = { raw: { width, height, channels: 3 } };
  await sharp({ create: { width: width * 3, height, channels: 3, background: "#000" } })
    .composite([
      { input: a, ...raw, left: 0, top: 0 },
      { input: b, ...raw, left: width, top: 0 },
      { input: out, ...raw, left: width * 2, top: 0 },
    ])
    .png()
    .toFile(path.join(outDir, `${name}.png`));
  return {
    differingPercent: Math.round((differing / (width * height)) * 10_000) / 100,
    sizes: same ? null : `${width}x${height} vs ${size.width}x${size.height}`,
  };
}

const state = await readState();
const report = {};
for (const { name } of await loadScenes(state, positionals)) {
  const files = ["electron", "gpui"].map((side) => path.join(parityRoot, side, `${name}.json`));
  if (!files.every((file) => existsSync(file))) {
    console.log(`${name}: not captured on both sides`);
    continue;
  }
  const [electron, gpui] = await Promise.all(
    files.map(async (file) => JSON.parse(await readFile(file, "utf8"))),
  );
  const layout = compareLayout(electron, gpui);
  const pixels = await comparePixels(name);
  report[name] = { ...layout, ...pixels };
  console.log(
    `${name}: ${pixels.differingPercent}% pixels, ${layout.moved.length}/${layout.shared} boxes moved, ` +
      `${layout.onlyElectron.length} only in Electron, ${layout.onlyGpui.length} only in GPUI` +
      (pixels.sizes ? `, size ${pixels.sizes}` : ""),
  );
}
await writeFile(path.join(outDir, "report.json"), `${JSON.stringify(report, null, 1)}\n`);
