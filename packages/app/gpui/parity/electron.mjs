// Captures the Electron client against the parity daemon: one PNG and one layout
// dump per scene. The dump holds the box, font and colors of every element that
// has a testID or its own text, which is what the GPUI capture is compared with.
//
//   node packages/app/gpui/parity/electron.mjs [scene ...]
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { launchElectron } from "./launch.mjs";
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

const outDir = path.join(parityRoot, "electron");
const state = await readState();
const selected = await loadScenes(state, process.argv.slice(2));
/** What the system tells the renderer about a file it drops; other files have no type. */
const MIME_TYPES = { ".png": "image/png", ".txt": "text/plain" };

function dumpLayout() {
  const rows = [];
  for (const element of document.querySelectorAll("body *")) {
    const ownText = [...element.childNodes]
      .filter((node) => node.nodeType === Node.TEXT_NODE)
      .map((node) => node.textContent)
      .join("")
      .trim();
    const testID = element.getAttribute("data-testid");
    if (!ownText && !testID) continue;
    // GPUI's query leaves out what is transparent, so leave it out here too.
    if (!element.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const box = element.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) continue;
    const style = getComputedStyle(element);
    rows.push({
      testID,
      text: ownText || null,
      frame: [box.x, box.y, box.width, box.height],
      font: [style.fontFamily, style.fontSize, style.fontWeight, style.lineHeight],
      letterSpacing: style.letterSpacing,
      color: style.color,
      background: style.backgroundColor,
      radius: style.borderRadius,
      shadow: style.boxShadow,
      cursor: style.cursor,
      opacity: style.opacity,
    });
  }
  return rows;
}

await mkdir(outDir, { recursive: true });
const { page, url, close } = await launchElectron(state);
// Chats that were open before stay mounted, so the first match can be a hidden one.
const locate = (testID) =>
  page.locator(`[data-testid="${testID}"]`).filter({ visible: true }).first();

async function clickOn(testID, position, button) {
  const target = locate(testID);
  if (position || !isTab(testID)) return target.click({ button, position, timeout: 20_000 });
  const strip = page.getByTestId(TAB_STRIP).filter({ has: target }).filter({ visible: true });
  const shown = async () => shownTabPoint(await target.boundingBox(), await strip.boundingBox());
  await target.waitFor({ timeout: 20_000 });
  let at = await shown();
  if (!at) {
    const [tab, view] = [await target.boundingBox(), await strip.boundingBox()];
    await strip.evaluate((element, by) => element.scrollBy(by, 0), toStripCenter(tab, view));
    at = await shown();
  }
  return page.mouse.click(at.x, at.y, { button });
}

const ui = {
  has: async (testID) => (await locate(testID).count()) > 0,
  click: async (testID, position) => {
    await clickOn(testID, position);
    await ui.wait(700);
  },
  rightClick: async (testID, position) => {
    await clickOn(testID, position, "right");
    await ui.wait(700);
  },
  hover: async (testID, position) => {
    await locate(testID).hover({ position, timeout: 20_000 });
    await ui.wait(900);
  },
  drag: async (testID, from, to) => {
    const { x, y } = await locate(testID).boundingBox({ timeout: 20_000 });
    await page.mouse.move(x + from.x, y + from.y);
    await page.mouse.down();
    await page.mouse.move(x + to.x, y + to.y, { steps: 4 });
    await page.mouse.up();
    await ui.wait(500);
  },
  hold: async (testID) => {
    await locate(testID).hover({ timeout: 20_000 });
    await page.mouse.down();
    await ui.wait(400);
  },
  release: async () => {
    await page.mouse.move(RESTING_POINTER.x, RESTING_POINTER.y);
    await page.mouse.up();
  },
  // Without a testID the text goes to the focused field.
  type: async (testID, text) => {
    if (testID) await locate(testID).click({ timeout: 20_000 });
    await page.keyboard.insertText(text);
    await ui.wait(500);
  },
  insert: async (text) => {
    await page.keyboard.insertText(text);
    await ui.wait(500);
  },
  dropFiles: async (testID, paths) => {
    const files = await Promise.all(
      paths.map(async (file) => ({
        name: path.basename(file),
        type: MIME_TYPES[path.extname(file)] ?? "",
        bytes: (await readFile(file)).toString("base64"),
      })),
    );
    const transfer = await page.evaluateHandle((dropped) => {
      const data = new DataTransfer();
      for (const { name, type, bytes } of dropped) {
        const content = Uint8Array.from(atob(bytes), (character) => character.charCodeAt(0));
        data.items.add(new File([content], name, { type }));
      }
      return data;
    }, files);
    for (const event of ["dragenter", "dragover", "drop"]) {
      await locate(testID).dispatchEvent(event, { dataTransfer: transfer });
    }
    await ui.wait(1_000);
  },
  press: async (key) => {
    await page.keyboard.press(key);
    await ui.wait(500);
  },
  scroll: async (testID, dx, dy) => {
    await locate(testID).hover({ timeout: 20_000 });
    await page.mouse.wheel(dx, dy);
    await ui.wait(700);
  },
  wait: (ms) => page.waitForTimeout(ms),
};
let failed = 0;
try {
  // The shell's own first load must finish, or the next navigation aborts it.
  await page.waitForLoadState("load");
  page.on("pageerror", (error) => console.log(`[pageerror] ${error.message}`));
  await allowPlugins(ui, state);
  for (const scene of selected) {
    await page.goto(url, { waitUntil: "domcontentloaded" });
    try {
      await ui.click(workspaceRow(state));
      await scene.run(ui);
      if (!scene.keepsPointer) await page.mouse.move(RESTING_POINTER.x, RESTING_POINTER.y);
      await ui.wait(1_000);
      await page.screenshot({ path: path.join(outDir, `${scene.name}.png`), scale: "device" });
      const rows = await page.evaluate(dumpLayout);
      await writeFile(
        path.join(outDir, `${scene.name}.json`),
        `${JSON.stringify(rows, null, 1)}\n`,
      );
      console.log(`[${scene.name}] ${rows.length} rows`);
      await scene.leave?.(ui);
    } catch (error) {
      failed += 1;
      console.log(`[${scene.name}] FAILED ${error.message.split("\n")[0]}`);
    }
  }
} finally {
  await close();
}
process.exitCode = failed ? 1 : 0;
