// Captures the GPUI client against the parity daemon, in the same scenes as
// electron.mjs. Needs a build with `--features test-driver,visual-capture` whose
// bundle was made with EXPO_PUBLIC_LOCAL_DAEMON set to the parity endpoint.
//
//   node packages/app/gpui/parity/gpui.mjs [--headed] [scene ...]
import { mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { launchGpui } from "./launch.mjs";
import { parityRoot, readState } from "./paths.mjs";
import {
  allowPlugins,
  isTab,
  loadScenes,
  RESTING_POINTER,
  shownTabPoint,
  TAB_STRIP,
  toStripCenter,
  workspaceRow,
} from "./scenes.mjs";

const outDir = path.join(parityRoot, "gpui");
const state = await readState();
const headed = process.argv.includes("--headed");
const selected = await loadScenes(
  state,
  process.argv.slice(2).filter((arg) => !arg.startsWith("--")),
);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

await mkdir(outDir, { recursive: true });
// Each run starts like a first run, as the Electron capture does after a reload.
await rm(path.join(parityRoot, "gpui-user-data"), { recursive: true, force: true });
// The composited window differs in its corners and window buttons, so scenes
// with a page have a run of their own.
const composited = selected.length > 0 && selected.every((scene) => scene.composited);
const captured = composited ? selected : selected.filter((scene) => !scene.composited);
if (captured.length < selected.length) {
  console.log("Left out, capture them by name: scenes with a page");
}
const { app } = await launchGpui({ headed, composited });

async function screenshot() {
  if (!composited) return app.screenshot();
  // The window server takes the next frame of a window that is on no display
  // only when something reads the window.
  await app.request("compositeCapture", {}, 20_000);
  await sleep(500);
  const { png } = await app.request("compositeCapture", {}, 20_000);
  return Buffer.from(png, "base64");
}

async function find(testID, timeout = 20_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const nodes = await app.query("testID", testID, { exact: true });
    const match = nodes.find((node) => node.visible && node.frame.width > 0);
    if (match) return match;
    // Playwright scrolls to what it clicks. Here only tabs can be out of sight.
    if (nodes.length > 0 && isTab(testID)) {
      const [strip] = await app.query("testID", TAB_STRIP, { exact: true });
      if (strip) await app.scroll(strip.tag, -toStripCenter(nodes[0].frame, strip.frame), 0);
    }
    await sleep(100);
  }
  throw new Error(`No visible element with testID ${testID}`);
}

const KEY_NAMES = { Meta: "cmd", Control: "ctrl", Alt: "alt", Shift: "shift" };
// Playwright writes "Meta+ArrowDown", GPUI "cmd-down".
const toGpuiKey = (key) =>
  key
    .split("+")
    .map((part) => KEY_NAMES[part] ?? part.replace(/^Arrow/, "").toLowerCase())
    .join("-");

/** Where a point of an element is in the window. */
async function pointIn(testID, { x, y }) {
  const { frame } = await find(testID);
  return { x: frame.x + x, y: frame.y + y };
}

async function clickAt(at, options) {
  await app.mouseMove(at);
  await app.mouseDown(at, options);
  await app.mouseUp(at, options);
}

async function clickOn(testID, point, options) {
  if (point) return clickAt(await pointIn(testID, point), options);
  const { tag, frame } = await find(testID);
  if (!isTab(testID)) return app.click(tag, options);
  const strips = await app.query("testID", TAB_STRIP, { exact: true });
  const shown = strips.filter((strip) => strip.visible && strip.frame.y <= frame.y);
  const at = shown.map((strip) => shownTabPoint(frame, strip.frame)).find(Boolean);
  return at ? clickAt(at, options) : app.click(tag, options);
}

const ui = {
  has: async (testID) =>
    (await app.query("testID", testID, { exact: true })).some((node) => node.visible),
  click: async (testID, point) => {
    await clickOn(testID, point);
    await sleep(700);
  },
  rightClick: async (testID, point) => {
    await clickOn(testID, point, { button: "right" });
    await sleep(700);
  },
  hover: async (testID, point) => {
    if (point) await app.mouseMove(await pointIn(testID, point));
    else await app.hover((await find(testID)).tag);
    await sleep(900);
  },
  drag: async (testID, from, to) => {
    const [start, end] = [await pointIn(testID, from), await pointIn(testID, to)];
    await app.mouseMove(start);
    await app.mouseDown(start);
    await app.mouseMove(end, { button: "left" });
    await app.mouseUp(end);
    await sleep(500);
  },
  hold: async (testID) => {
    const { frame } = await find(testID);
    const at = { x: frame.x + frame.width / 2, y: frame.y + frame.height / 2 };
    await app.mouseMove(at);
    await app.mouseDown(at);
    await sleep(400);
  },
  release: async () => {
    await app.mouseMove(RESTING_POINTER, { button: "left" });
    await app.mouseUp(RESTING_POINTER);
  },
  // Without a testID the text goes to the focused field.
  type: async (testID, text) => {
    let tag = testID && (await find(testID)).tag;
    if (tag) {
      await app.click(tag);
      // A field may select its text when it takes the focus.
      await sleep(200);
    } else tag = (await app.focusReadout()).focusedTag;
    await app.typeText(tag, text);
    await sleep(500);
  },
  insert: async (text) => {
    const { focusedTag } = await app.focusReadout();
    if (!focusedTag) throw new Error("Nothing has focus to take text");
    await app.typeText(focusedTag, text);
    await sleep(500);
  },
  dropFiles: async (testID, paths) => {
    const { frame } = await find(testID);
    const at = { x: frame.x + frame.width / 2, y: frame.y + frame.height / 2 };
    await app.request("dragFiles", { ...at, paths });
    await app.request("dropFiles", at);
    await sleep(1_000);
  },
  press: async (key) => {
    await app.press(toGpuiKey(key));
    await sleep(500);
  },
  // The driver takes the platform's wheel deltas, which point the other way than Playwright's.
  scroll: async (testID, dx, dy) => {
    await app.scroll((await find(testID)).tag, -dx, -dy);
    await sleep(700);
  },
  wait: sleep,
};

// `tree` gives frames relative to the parent; `query` gives window coordinates,
// and an empty value matches every node that has the attribute.
async function layout() {
  const byTag = new Map();
  for (const by of ["testID", "text"]) {
    for (const node of await app.query(by, "")) byTag.set(node.tag, node);
  }
  return [...byTag.values()]
    .filter((node) => node.visible && node.frame.width > 0 && node.frame.height > 0)
    .map(({ testID, text, frame, component }) => ({
      testID: testID || null,
      text: text || null,
      frame: [frame.x, frame.y, frame.width, frame.height],
      component,
    }));
}

let failed = 0;
try {
  await app.setWindowSize(1200, 800);
  // Electron's page counts as focused, and only a focused window reports that an input is.
  await app.request("setWindowActive", { active: true });
  await allowPlugins(ui, state);
  for (const scene of captured) {
    try {
      await ui.click(workspaceRow(state));
      await scene.run(ui);
      if (!scene.keepsPointer) await app.mouseMove(RESTING_POINTER);
      await sleep(1_000);
      await writeFile(path.join(outDir, `${scene.name}.png`), await screenshot());
      const rows = await layout();
      await writeFile(
        path.join(outDir, `${scene.name}.json`),
        `${JSON.stringify(rows, null, 1)}\n`,
      );
      console.log(`[${scene.name}] ${rows.length} rows`);
      await scene.leave?.(ui);
    } catch (error) {
      failed += 1;
      console.log(`[${scene.name}] FAILED ${error.message}`);
    }
  }
} finally {
  await app.close({ force: true });
}
process.exitCode = failed ? 1 : 0;
