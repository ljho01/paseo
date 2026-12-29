// Starts either client against the parity daemon, with its own data folders.
import { existsSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launchGpuiApp } from "@react-native-gpui/driver";
import { _electron as electron } from "playwright/test";
import { startStaticWebServer } from "../../e2e/support/static-web-server.mjs";
import { cleanEnvironment, parityRoot, readState, repoRoot } from "./paths.mjs";

export const gpuiBuild =
  process.env.PARITY_GPUI_EXECUTABLE ??
  path.join(repoRoot, "../build/target/release/react-native-gpui-paseo-gpui");

const quietElectron = path.join(import.meta.dirname, "quiet-electron.cjs");

/** What keeps a daemon that an app starts on its own out of the person's home. */
const guardDaemons = (state) => ({
  NODE_OPTIONS: `--require ${path.join(import.meta.dirname, "home-guard.cjs")}`,
  PARITY_USER_HOME: path.join(parityRoot, "user-home"),
  PARITY_LISTEN: state.endpoint,
});

// Both apps follow the system by default, and macOS can switch in the middle of a run.
const theme = process.env.PARITY_THEME === "dark" ? "dark" : "light";

// The system takes room for scroll bars only while a mouse is connected.
const scrollBars = process.env.PARITY_SCROLL_BARS === "overlay" ? "overlay" : "legacy";

/** `close` also stops the static server the unpackaged renderer loads from. */
export async function launchElectron(state) {
  // An unpackaged Electron loads its renderer from a URL, so serve the export.
  const dist = process.env.PARITY_ELECTRON_DIST ?? "packages/app/dist";
  const renderer = await startStaticWebServer(path.resolve(repoRoot, dist));
  const url = `http://localhost:${renderer.port}`;
  const startedAt = performance.now();
  const desktop = await electron.launch({
    args: [
      "-r",
      fileURLToPath(new URL("./electron-preload.cjs", import.meta.url)),
      // PARITY_ELECTRON_VISIBLE=1 shows the window, for measurements that need a real one.
      ...(process.env.PARITY_ELECTRON_VISIBLE === "1" ? [] : ["-r", quietElectron]),
      path.join(repoRoot, "packages/desktop"),
      "-AppleShowScrollBars",
      scrollBars === "overlay" ? "WhenScrolling" : "Always",
    ],
    env: cleanEnvironment({
      // Without this the app would attach to the user's daemon in ~/.paseo and
      // restart it when the versions differ.
      PASEO_HOME: state.paseoHome,
      PASEO_ELECTRON_USER_DATA_DIR: path.join(parityRoot, "electron-user-data"),
      PASEO_DISABLE_SINGLE_INSTANCE_LOCK: "1",
      ...guardDaemons(state),
      EXPO_DEV_URL: url,
    }),
  });
  // The page gets a silent microphone, so the system is never asked for the real one.
  await desktop.context().addInitScript(() => {
    if (!navigator.mediaDevices) return;
    navigator.mediaDevices.getUserMedia = async () =>
      new AudioContext().createMediaStreamDestination().stream;
  });
  const page = await desktop.firstWindow();
  await page.emulateMedia({ colorScheme: theme });
  return {
    desktop,
    page,
    url,
    startedAt,
    pid: desktop.process().pid,
    close: async () => {
      await desktop.close();
      await renderer.close();
    },
  };
}

/** The app bundle, or a copy of it that connects to this fixture's daemon instead of the one it was built for. */
async function bundleFor({ endpoint }) {
  const built = path.join(repoRoot, ".artifacts/gpui/paseo.bundle");
  const source = await readFile(built, "utf8");
  if (source.includes(endpoint)) return built;
  const own = path.join(parityRoot, "paseo.bundle");
  await writeFile(own, source.replace(/127\.0\.0\.1:67(?!67)\d\d/g, endpoint));
  return own;
}

/**
 * `composited` is for native views, a page above all. They draw nothing in the
 * window of an offscreen run, so this one is a shown window beyond all displays.
 * `endpoint` is another way to the fixture's daemon.
 */
export async function launchGpui({
  headed = false,
  composited = false,
  dataDir = "gpui-user-data",
  executable = gpuiBuild,
  args = theme === "dark"
    ? ["-AppleInterfaceStyle", "Dark"]
    : ["-NSRequiresAquaSystemAppearance", "YES"],
  endpoint,
  env = {},
} = {}) {
  if (!existsSync(executable)) throw new Error(`No GPUI build at ${executable}`);
  const data = path.join(parityRoot, dataDir);
  await mkdir(data, { recursive: true });
  const state = await readState();
  const bundle = await bundleFor(endpoint ? { endpoint } : state);
  const startedAt = performance.now();
  const app = await launchGpuiApp({
    executable,
    args,
    bundle,
    offscreen: !headed && !composited,
    headed,
    // The fixture has running agents, whose indicators never stop animating.
    idleOptions: { ignore: ["animations", "timers", "frames"] },
    env: cleanEnvironment({
      RN_GPUI_DEV_MODE: "0",
      // A headless run reads no user defaults, so `args` do not reach it.
      RN_GPUI_TEST_APPEARANCE: theme,
      RN_GPUI_SCROLLER_STYLE: scrollBars,
      ...(composited ? { RN_GPUI_TEST_OFF_DISPLAY: "1" } : {}),
      // A question in a window of the app, which stays hidden like the others. The system's own
      // sheet would come up on the real screen and bring the hidden window with it.
      ...(headed ? {} : { RN_GPUI_ALERT_DIALOG: "1" }),
      RN_GPUI_ASSETS_DIR: path.join(repoRoot, ".artifacts/gpui/assets/assets"),
      // Both keep the test run out of the user's own app data.
      RN_GPUI_APP_DATA_DIR: data,
      XDG_DATA_HOME: data,
      // Files instead of the user's microphone and speakers.
      RN_GPUI_FAKE_AUDIO: path.join(data, "audio"),
      ...guardDaemons(state),
      // The daemon the app takes for the one of this computer.
      PASEO_HOME: state.paseoHome,
      PASEO_DISABLE_SINGLE_INSTANCE_LOCK: "1",
      // Notifications go into this file instead of onto the screen.
      PATH: `${path.join(import.meta.dirname, "stand-ins")}:${process.env.PATH}`,
      PARITY_NOTIFICATIONS: path.join(data, "notifications.txt"),
      ...env,
    }),
  });
  return { app, startedAt, pid: app.pid };
}
