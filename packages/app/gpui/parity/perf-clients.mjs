// One way to drive and to measure both clients, for perf.mjs.
//
// Work is counted in instructions, because other programs change how long the same
// work takes but hardly how many instructions it needs. Electron's are those of all
// its processes. A press goes to a point found before, so that finding it is not
// part of what is measured.
import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { promisify } from "node:util";
import { launchElectron, launchGpui } from "./launch.mjs";
import { parityRoot, readState } from "./paths.mjs";

const run = promisify(execFile);
export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const usageTool = path.join(parityRoot, "perf-usage");
const WAIT_MS = 30_000;

async function usageOf(pids) {
  if (!existsSync(usageTool)) {
    await run("cc", ["-O2", "-o", usageTool, path.join(import.meta.dirname, "perf-usage.c")]);
  }
  const { stdout } = await run(usageTool, pids.map(String));
  return stdout
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
}

async function processTree(root) {
  const { stdout } = await run("ps", ["-axo", "pid=,ppid="]);
  const pairs = stdout
    .trim()
    .split("\n")
    .map((line) => line.trim().split(/\s+/).map(Number));
  const found = [root];
  for (const pid of found) {
    for (const [child, parent] of pairs) if (parent === pid) found.push(child);
  }
  return found;
}

/** The sum over all processes. One that ends in between counts no more, so take both ends alive. */
async function usage(pid) {
  const total = { cpuMs: 0, instructions: 0, energyMj: 0, wakeups: 0, bytes: 0, processes: 0 };
  for (const each of await usageOf(await processTree(pid))) {
    for (const key of Object.keys(total)) total[key] += each[key] ?? 0;
    total.processes += 1;
  }
  return total;
}

/** What `work` cost the client, and how long it took. */
async function measure(client, work) {
  const before = await usage(client.pid);
  const from = performance.now();
  await work();
  const seconds = (performance.now() - from) / 1000;
  const after = await usage(client.pid);
  return {
    seconds,
    mega: (after.instructions - before.instructions) / 1e6,
    cpuMs: after.cpuMs - before.cpuMs,
    energyMj: after.energyMj - before.energyMj,
    wakeups: after.wakeups - before.wakeups,
    megabytes: after.bytes / 1024 / 1024,
  };
}

/** Of both clients. */
export const WINDOW_WIDTH = 1200;

const centre = ({ x, y, width, height }) => ({ x: x + width / 2, y: y + height / 2 });

async function until(what, probe) {
  const deadline = Date.now() + WAIT_MS;
  while (Date.now() < deadline) {
    const found = await probe();
    if (found) return found;
    await sleep(50);
  }
  throw new Error(`No ${what}`);
}

const KEY_NAMES = { Meta: "cmd", Control: "ctrl", Alt: "alt", Shift: "shift" };
// Playwright writes "Meta+ArrowDown", GPUI "cmd-down".
const toGpuiKey = (key) =>
  key
    .split("+")
    .map((part) => KEY_NAMES[part] ?? part.replace(/^Arrow/, "").toLowerCase())
    .join("-");

async function openGpui({ env, dataDir }) {
  // Without a display, a headless run draws as often as one with it.
  const { app, pid, startedAt } = await launchGpui({
    env: { RN_GPUI_TEST_DRAW_ON_FRAMES: "1", ...env },
    dataDir,
  });
  await app.setWindowSize(WINDOW_WIDTH, 800);
  await app.request("setWindowActive", { active: true });
  const matches = async (by, value, exact) =>
    (await app.query(by, value, { exact })).filter((node) => node.visible && node.frame.width > 0);
  return {
    kind: "gpui",
    app,
    pid,
    startedAt,
    boxes: async (testID, { exact = true } = {}) =>
      (await matches("testID", testID, exact)).map(({ testID: id, frame }) => ({
        id,
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
      })),
    hasText: async (text) => (await matches("text", text, false)).length > 0,
    clickAt: async (point) => {
      await app.mouseMove(point);
      await app.mouseDown(point);
      await app.mouseUp(point);
    },
    moveTo: (point) => app.mouseMove(point),
    /** Turns the wheel over an element, down for a positive `dy`. */
    scroller: async (testID) => {
      const [{ tag }] = await matches("testID", testID, true);
      return (dy) => app.scroll(tag, 0, -dy);
    },
    press: (key) => app.press(toGpuiKey(key)),
    screenshot: () => app.screenshot(),
    close: () => app.close({ force: true }),
  };
}

async function openElectron(state) {
  const { page, pid, startedAt, close } = await launchElectron(state);
  await page.waitForLoadState("load");
  return {
    kind: "electron",
    page,
    pid,
    startedAt,
    boxes: (testID, { exact = true } = {}) =>
      page.evaluate(
        ([value, isExact]) =>
          [...document.querySelectorAll(`[data-testid${isExact ? "" : "*"}="${value}"]`)]
            .filter((element) => element.checkVisibility({ visibilityProperty: true }))
            .map((element) => {
              const { x, y, width, height } = element.getBoundingClientRect();
              return { id: element.dataset.testid, x, y, width, height };
            })
            .filter((box) => box.width > 0),
        [testID, exact],
      ),
    hasText: (text) =>
      page.evaluate((value) => {
        const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
          const { textContent, parentElement } = walker.currentNode;
          if (textContent.includes(value) && parentElement.checkVisibility()) return true;
        }
        return false;
      }, text),
    clickAt: ({ x, y }) => page.mouse.click(x, y),
    moveTo: ({ x, y }) => page.mouse.move(x, y),
    scroller: async (testID) => {
      await page.getByTestId(testID).filter({ visible: true }).hover();
      return (dy) => page.mouse.wheel(0, dy);
    },
    press: (key) => page.keyboard.press(key),
    screenshot: () => page.screenshot(),
    close,
  };
}

/** `name` is "electron" or "gpui". `env` and `dataDir` are for GPUI. */
export async function openClient(name, { env = {}, dataDir = "gpui-perf-data" } = {}) {
  const state = await readState();
  const client = name === "electron" ? await openElectron(state) : await openGpui({ env, dataDir });
  const find = (testID, options) =>
    until(testID, async () => (await client.boxes(testID, options))[0]);
  return {
    ...client,
    state,
    find,
    /** Where to press an element. */
    pointOf: async (testID) => centre(await find(testID)),
    click: async (testID) => client.clickAt(centre(await find(testID))),
    waitForText: (text) => until(`text ${text}`, () => client.hasText(text)),
    waitForNo: (testID) =>
      until(`end of ${testID}`, async () => !(await client.boxes(testID)).length),
    usage: () => usage(client.pid),
    measure: (work) => measure(client, work),
  };
}
