// Starts both clients on the profile that seed-electron-profile.mjs filled, the GPUI client for the
// first time, and puts what they show side by side in `first-start/`. Then it starts the GPUI client
// again. It fails when anything was imported twice, or when a browser tab is not signed in as it is
// in Electron.
//
//   node packages/app/gpui/parity/first-start.mjs [--pages]
//
// `--pages` has the browser tabs in the pictures too, for which the display has to be awake.
import { cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import path from "node:path";
import sharp from "sharp";
import { gpuiBuild, launchElectron, launchGpui } from "./launch.mjs";
import { parityRoot, readState } from "./paths.mjs";
import { workspaceRow } from "./scenes.mjs";
import { ATTACHMENTS_FOLDER, PROFILE_FOLDER, serveLogin } from "./seed-electron-profile.mjs";

const DATA = "first-start-user-data";
// WebKit keeps pages' data under the name of the program, outside the data folder. With a name of
// its own, this run starts without any and leaves nothing in that of other runs.
const NAME = "paseo-first-start";
const executable = path.join(parityRoot, NAME);
const pagesData = path.join(homedir(), "Library/WebKit", NAME);
const outDir = path.join(parityRoot, "first-start");
const profile = path.join(parityRoot, process.env.PARITY_PROFILE ?? PROFILE_FOLDER);
const withPages = process.argv.includes("--pages");
const state = await readState();
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const settings = (section) => [
  `settings-${section}`,
  async (click) => {
    await click("sidebar-settings");
    await click(`settings-section-${section}`);
  },
  (click) => click("settings-back-to-workspace"),
];
const SCENES = [
  ["first-workspace", (click) => click(workspaceRow(state))],
  [
    "second-workspace",
    (click) => click(`sidebar-workspace-row-${state.serverId}:${state.secondWorkspaceId}`),
  ],
  settings("general"),
  settings("appearance"),
  settings("shortcuts"),
  settings("hosts"),
];

async function capture(name, click, screenshot) {
  for (const [scene, run, leave] of SCENES) {
    await run(click);
    await sleep(1_500);
    await writeFile(path.join(outDir, `${scene}.${name}.png`), await screenshot());
    await leave?.(click);
  }
}

function restoreAttachments() {
  const attachments = path.join(state.paseoHome, "desktop-attachments");
  return cp(path.join(parityRoot, ATTACHMENTS_FOLDER), attachments, { recursive: true });
}

async function captureElectron() {
  const own = path.join(parityRoot, "electron-user-data");
  await rm(own, { recursive: true, force: true });
  await cp(profile, own, { recursive: true });
  const { desktop, page, close } = await launchElectron(state);
  try {
    await page.waitForLoadState("load");
    // It starts at another origin, which has no drafts, and deletes the files it finds.
    await sleep(3_000);
    await restoreAttachments();
    await page.goto("paseo://app/", { waitUntil: "domcontentloaded" });
    await sleep(5_000);
    const click = async (testID) => {
      const target = page.locator(`[data-testid="${testID}"]`).filter({ visible: true }).first();
      await target.dispatchEvent("click");
      await sleep(700);
    };
    await capture("electron", click, async () => {
      // Playwright's own picture ends early when the page is enlarged.
      const png = await desktop.evaluate(async ({ BrowserWindow }) => {
        const image = await BrowserWindow.getAllWindows()[0].webContents.capturePage();
        return image.toPNG().toString("base64");
      });
      return Buffer.from(png, "base64");
    });
  } finally {
    await close();
  }
}

async function startGpui() {
  const { app } = await launchGpui({
    dataDir: DATA,
    executable,
    composited: withPages,
    env: {
      PASEO_IMPORT_ELECTRON_PROFILE: profile,
      ...(withPages ? {} : { RN_GPUI_TEST_HEADLESS: "1" }),
    },
  });
  await app.setWindowSize(1200, 800);
  await sleep(5_000);
  const click = async (testID) => {
    const nodes = await app.query("testID", testID, { exact: true });
    const node = nodes.find(({ visible, frame }) => visible && frame.width > 0);
    if (!node) throw new Error(`No visible element with testID ${testID}`);
    await app.click(node.tag);
    await sleep(700);
    await app.mouseMove({ x: 700, y: 799 });
  };
  return { app, click };
}

async function importLines() {
  const log = path.join(parityRoot, DATA, "logs/sh.paseo.gpui/main.log");
  const lines = (await readFile(log, "utf8")).split("\n");
  return lines.filter((line) => line.includes("[migration]"));
}

await rm(outDir, { recursive: true, force: true });
await mkdir(outDir, { recursive: true });
const shown = [];
const login = await serveLogin((text) => shown.push(text.replace(/\s+/g, " ").trim()));
/** What the browser tabs of the last run showed. */
const takeShown = () => [...new Set(shown.splice(0))];
await captureElectron();
const signedIn = takeShown();

await restoreAttachments();
await rm(path.join(parityRoot, DATA), { recursive: true, force: true });
await rm(pagesData, { recursive: true, force: true });
await cp(gpuiBuild, executable);
const first = await startGpui();
try {
  await capture("gpui", first.click, () => first.app.screenshot());
} finally {
  await first.app.close({ force: true });
}
const imported = await importLines();
console.log(imported.join("\n"));

const pages = [takeShown()];

const second = await startGpui();
try {
  await capture("gpui-again", second.click, () => second.app.screenshot());
} finally {
  await second.app.close({ force: true });
}
await rm(executable);
await rm(pagesData, { recursive: true, force: true });
if (imported.length === 0 || (await importLines()).length !== imported.length) {
  throw new Error("The import did not run once");
}
pages.push(takeShown());
console.log({ electron: signedIn, gpui: pages[0], "gpui-again": pages[1] });
const isSame = (page) =>
  signedIn.every((text) => page.includes(text)) &&
  !page.some((text) => text.startsWith("signed out"));
if (!pages.every(isSame)) throw new Error("The pages differ");

for (const [scene] of SCENES) {
  const pictures = await Promise.all(
    ["electron", "gpui", "gpui-again"].map(async (name) => {
      const file = path.join(outDir, `${scene}.${name}.png`);
      return sharp(file).resize({ width: 1200 }).toBuffer();
    }),
  );
  const { height } = await sharp(pictures[0]).metadata();
  await sharp({ create: { width: 3620, height, channels: 3, background: "#f0f" } })
    .composite(pictures.map((input, index) => ({ input, left: index * 1210, top: 0 })))
    .png()
    .toFile(path.join(outDir, `${scene}.png`));
}
login.close();
login.closeAllConnections();
console.log(outDir);
