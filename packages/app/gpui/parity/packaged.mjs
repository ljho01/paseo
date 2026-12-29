// Runs a packaged app on copies whose files are all in one folder. Used by `packaged-app.mjs` and
// `updates.mjs`, which need an app built with `test-release.mjs`.
//
// The copies never start through Finder or `open`. macOS still adds every app that runs to
// LaunchServices, wherever it is and whatever it may access. So the copies claim no links, or macOS
// could open the user's `paseo:` links with one, and `endEverything` takes them off the list.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { connectGpuiDriver, launchGpuiApp } from "@react-native-gpui/driver";
import { loadReleaseConfig } from "../packaging/release-config.mjs";
import { testRelease } from "./test-release.mjs";

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export async function until(what, check, timeout = 40_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const result = await check();
    if (result) return result;
    await sleep(100);
  }
  throw new Error(`Timed out: ${what}`);
}

const LSREGISTER =
  "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/** What LaunchServices knows about the bundles in a folder. */
function recordsIn(folder) {
  const records = execFileSync(LSREGISTER, ["-dump", "Bundle"], {
    encoding: "utf8",
    maxBuffer: 1 << 28,
  });
  return records.split(/^-{20,}$/m).filter((record) => record.includes(`${folder}/`));
}

export function assertClaimsNoLinks(root) {
  const claims = recordsIn(root).filter((record) => /^claimed schemes:/m.test(record));
  assert.deepEqual(claims, [], "a copy claims links");
}

/** Every app of this run, so that a step that failed leaves none behind. */
const running = new Set();
const launched = new Set();

export async function endEverything(root, folder) {
  const pids = [...running, daemonLock(folder)?.pid].filter((pid) => pid && isAlive(pid));
  for (const pid of pids) process.kill(pid, "SIGTERM");
  await until("everything ends", () => !pids.some(isAlive));
  // macOS adds an app a moment after it starts.
  await sleep(2000);
  // An app that is not on the list is an error to it.
  for (const app of launched) spawnSync(LSREGISTER, ["-u", app]);
  assert.equal(recordsIn(root).length, 0, "LaunchServices still knows a copy");
}

export function isAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

const plist = (app, ...command) =>
  execFileSync("/usr/bin/plutil", [...command, path.join(app, "Contents/Info.plist")], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
  }).trim();

export const versionOf = (app) => plist(app, "-extract", "CFBundleShortVersionString", "raw");

/** Signs the bundle again after a change to one of its files. */
function sealApp(app) {
  execFileSync(
    "/usr/bin/codesign",
    ["--force", "--sign", "-", "--preserve-metadata=entitlements,flags", app],
    { stdio: "ignore" },
  );
}

/** A copy that takes no space on APFS, as another version when one is given. */
export async function copyApp(source, target, { version } = {}) {
  await mkdir(path.dirname(target), { recursive: true });
  execFileSync("/bin/cp", ["-cR", source, target]);
  if (plist(target, "-p").includes('"CFBundleURLTypes"')) {
    plist(target, "-remove", "CFBundleURLTypes");
  }
  for (const key of version ? ["CFBundleShortVersionString", "CFBundleVersion"] : []) {
    plist(target, "-replace", key, "-string", version);
  }
  sealApp(target);
  return target;
}

/** The files of the copies: the app's, its daemon's and those of the user who runs it. */
export function homes(root) {
  assert.match(root, /\.noindex(?:\/|$)/, "macOS would index the copies in this folder");
  const files = {
    user: path.join(root, "user"),
    paseo: path.join(root, "paseo"),
    data: path.join(root, "app-data"),
    captures: path.join(root, "captures"),
  };
  return {
    ...files,
    environment: {
      HOME: files.user,
      PASEO_HOME: files.paseo,
      RN_GPUI_APP_DATA_DIR: files.data,
      SHELL: "/bin/zsh",
      TMPDIR: process.env.TMPDIR,
      USER: process.env.USER,
      LOGNAME: process.env.USER,
      LANG: "en_US.UTF-8",
      // What Finder gives an app.
      PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
    },
  };
}

/** Keeps the daemon to a port of its own and starts no agent. */
export async function writeDaemonConfig(folder, port) {
  assert.ok(port > 1024 && ![6767, 6768, 6790].includes(port), "Pass --port with a free port");
  const providers = ["claude", "codex", "opencode", "copilot", "pi", "antigravity", "muse"];
  await mkdir(folder, { recursive: true });
  await writeFile(
    path.join(folder, "config.json"),
    JSON.stringify({
      version: 1,
      daemon: { listen: `127.0.0.1:${port}`, relay: { enabled: false } },
      features: { dictation: { enabled: false }, voiceMode: { enabled: false } },
      pluginsEnabled: true,
      agents: { providers: Object.fromEntries(providers.map((id) => [id, { enabled: false }])) },
    }),
  );
}

/** The lock of the daemon in a home, when its process runs. */
export function daemonLock(folder) {
  try {
    const value = JSON.parse(readFileSync(path.join(folder, "paseo.pid"), "utf8"));
    return isAlive(value.pid) ? value : null;
  } catch {
    return null;
  }
}

export const mainLog = (data) =>
  path.join(data, "logs", loadReleaseConfig(testRelease.config).identifier, "main.log");

const executableOf = (app) =>
  path.join(app, "Contents/MacOS", plist(app, "-extract", "CFBundleExecutable", "raw"));

/** Everything a test does with one running app. */
function drive(client, { pid, token, logFile, captures }) {
  const starts = portsIn(logFile).length;
  running.add(pid);
  const locate = (by, value, options = { exact: true }) => {
    let last;
    return until(`${by} ${options.name ?? value}`, async () => {
      const nodes = await client.query(by, value, options);
      const node = nodes.find((match) => match.visible && match.frame.width > 0);
      const still = node && last && node.frame.x === last.x && node.frame.y === last.y;
      last = node?.frame;
      return still ? node : undefined;
    });
  };
  const click = async (...query) => {
    await until(`a click on ${query[1]}`, async () => {
      const { tag } = await locate(...query);
      return client.click(tag).then(
        () => true,
        // The picture of the start fades out over the page.
        (error) => {
          if (!/is covered by/.test(error.message)) throw error;
        },
      );
    });
    await sleep(700);
  };
  return {
    client,
    pid,
    token,
    logFile,
    find: (testID) => locate("testID", testID),
    click: (testID) => click("testID", testID),
    clickText: (text) => click("text", text),
    clickButton: (name) => click("role", "button", { exact: true, name }),
    text: async () => (await client.query("text", "")).map((node) => node.text).join("\n"),
    /** Presses a button of the question on screen, and answers what it asked. */
    answer: async (label) => {
      const alert = await until(`the question with ${label}`, () => client.request("alertState"));
      const button = alert.buttons.indexOf(label);
      assert.ok(button >= 0, `No ${label} in ${JSON.stringify(alert)}`);
      await client.request("alertRespond", { button });
      await sleep(700);
      return alert;
    },
    capture: async (name) => {
      await mkdir(captures, { recursive: true });
      await writeFile(path.join(captures, `${name}.png`), await client.screenshot());
    },
    quit: async () => {
      process.kill(pid, "SIGTERM");
      client.disconnect();
      await until("the app ends", () => !isAlive(pid));
    },
    /** The process that started in this one's place, which writes to the same file. */
    successor: async () => {
      await until("the app ends", () => !isAlive(pid));
      client.disconnect();
      const port = await until("the app starts again", () => portsIn(logFile)[starts]);
      return connect({ port, token, logFile, captures });
    },
  };
}

const portsIn = (logFile) =>
  [...readFileSync(logFile, "utf8").matchAll(/RN_GPUI_TEST_DRIVER_PORT=(\d+)\n/g)].map((match) =>
    Number(match[1]),
  );

async function connect({ port, token, logFile, captures }) {
  const client = await connectGpuiDriver({ endpoint: `ws://127.0.0.1:${port}`, token });
  const listener = spawnSync("lsof", ["-nP", "-t", `-iTCP:${port}`, "-sTCP:LISTEN"], {
    encoding: "utf8",
  });
  return drive(client, { pid: Number(listener.stdout), token, logFile, captures });
}

export async function launchPackaged(app, files, { headless = true, env = {} } = {}) {
  launched.add(app);
  await mkdir(files.user, { recursive: true });
  const logFile = path.join(files.data, "output.log");
  await mkdir(files.data, { recursive: true });
  // The folder that Finder starts an app in. The driver passes on its own.
  process.chdir("/");
  // It also adds the caller's environment, of which the app may see nothing.
  const nothing = Object.fromEntries(Object.keys(process.env).map((name) => [name, undefined]));
  const client = await launchGpuiApp({
    executable: executableOf(app),
    offscreen: true,
    logFile,
    args: ["-NSRequiresAquaSystemAppearance", "YES"],
    idleOptions: { ignore: ["animations", "timers", "frames"] },
    env: {
      ...nothing,
      ...files.environment,
      // Without a window of the system, and with the app's own questions.
      ...(headless ? { RN_GPUI_TEST_HEADLESS: "1", RN_GPUI_ALERT_DIALOG: "1" } : {}),
      ...env,
    },
  });
  return drive(client, {
    pid: client.pid,
    token: client.token,
    logFile,
    captures: files.captures,
  });
}
