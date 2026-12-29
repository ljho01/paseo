// Drives a packaged app on a computer that has nothing but macOS: its own Node, daemon and CLI, a
// crash, an error that ends its JavaScript, and quitting. See `test-release.mjs` for the build.
//
//   node packages/app/gpui/parity/packaged-app.mjs --app "<folder>.noindex/Paseo GPUI.app" --port 6775
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { appendFileSync, readdirSync, readFileSync } from "node:fs";
import { cp, mkdir, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import {
  assertClaimsNoLinks,
  copyApp,
  daemonLock,
  endEverything,
  homes,
  isAlive,
  launchPackaged,
  mainLog,
  sleep,
  until,
  writeDaemonConfig,
} from "./packaged.mjs";
import { repoRoot } from "./paths.mjs";

const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
const { values } = parseArgs({
  options: {
    app: { type: "string" },
    port: { type: "string" },
    /** With AppKit, which needs a display that is awake. */
    window: { type: "boolean", default: false },
  },
});
const port = Number(values.port);
const root = path.join(repoRoot, ".artifacts/gpui/packaged-app.noindex");
const files = homes(root);
const log = () => readFileSync(mainLog(files.data), "utf8");
const daemon = () => daemonLock(files.paseo);

/** The files that a process and its children have open, except those of macOS. */
function openFiles(pid) {
  const table = execFileSync("ps", ["-axo", "pid=,ppid="], { encoding: "utf8" })
    .trim()
    .split("\n")
    .map((line) => line.trim().split(/\s+/).map(Number));
  const family = [pid];
  for (const parent of family) {
    for (const [child, parentPid] of table) if (parentPid === parent) family.push(child);
  }
  const { stdout } = spawnSync("lsof", ["-p", family.join(","), "-Fn"], {
    encoding: "utf8",
    maxBuffer: 1 << 26,
  });
  return stdout
    .split("\n")
    .filter((line) => line.startsWith("n/"))
    .map((line) => line.slice(1))
    .filter(
      (name) => !/^\/(?:System|usr|dev|Library|private\/var|var|private\/etc)(?:\/|$)/.test(name),
    );
}

const steps = [];
const step = (name, run) => steps.push({ name, run });

step("starts its daemon with its own Node", async (app) => {
  const ui = await launchPackaged(app, files, {
    headless: !values.window,
    env: { PASEO_GPUI_RECOVER: "1" },
  });
  const { pid, listen } = await until("the daemon listens", () => daemon()?.listen && daemon());
  assert.equal(listen, `127.0.0.1:${port}`);
  const node = path.join(app, "Contents/Resources/daemon/bin/node");
  assert.ok(openFiles(pid).includes(node), "the daemon runs with another Node");
  await ui.clickText("Skip setup");
  await until("the host", async () => (await ui.text()).includes("Add project"));
  await ui.capture("started");
  const outside = openFiles(ui.pid).filter((name) => name !== "/" && !name.startsWith(root));
  assert.deepEqual(outside, [], "the app or its daemon uses files that are not its own");
  return ui;
});

step("answers the CLI, runs terminals and loads the built-in plugins", async (app, ui) => {
  const launcher = path.join(app, "Contents/Resources/bin/paseo");
  const { environment } = files;
  const status = execFileSync(launcher, ["daemon", "status"], {
    encoding: "utf8",
    env: environment,
  });
  assert.match(status, new RegExp(`\\b${daemon().pid}\\b`));
  const { DaemonClient } = await import(
    pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
  );
  const client = new DaemonClient({
    url: `ws://127.0.0.1:${port}/ws`,
    clientId: "packaged-app-test",
    clientType: "cli",
    appVersion: JSON.parse(readFileSync(path.join(repoRoot, "package.json"), "utf8")).version,
    webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
  });
  await client.connect();
  const builtin = path.join(
    app,
    "Contents/Resources/daemon/node_modules/@getpaseo/server/dist/server/builtin-plugins",
  );
  const daemonLog = () => readFileSync(path.join(files.paseo, "daemon.log"), "utf8");
  const ids = readdirSync(builtin, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name);
  assert.ok(ids.length > 0, "no built-in plugins");
  await until("the built-in plugins", () => {
    const lines = daemonLog().split("\n");
    const ready = lines.filter((line) => line.includes("Plugin ready")).join("\n");
    return ids.every((id) => ready.includes(`"pluginId":"${id}"`));
  });
  // The built-in ones are compiled already. One of the user needs the compiler of the app.
  const own = path.join(files.user, "own-plugin");
  await cp(path.join(builtin, "worktree-include"), own, { recursive: true });
  await rm(path.join(own, "paseo-plugin.bundles.json"), { force: true });
  const manifest = { id: "own-plugin", requirements: { paseo: ">=0.14.0" } };
  await writeFile(path.join(own, "paseo-plugin.json"), JSON.stringify(manifest));
  await client.installDirectoryPlugin(own);
  await until("the user's plugin", async () => {
    const [plugin] = await client.listPlugins();
    assert.equal(plugin.error, undefined);
    return plugin.status === "running";
  });
  console.log(`  ${ids.length} built-in plugins and one of the user run`);
  const { workspace } = await client.createWorkspace({
    source: { kind: "directory", path: files.user },
  });
  const { terminal } = await client.createTerminal(files.user, "Test", undefined, {
    command: "/bin/sh",
    args: ["-c", "echo from-a-terminal; exec cat"],
    workspaceId: workspace.id,
  });
  await until("the terminal's text", async () =>
    JSON.stringify(await client.captureTerminal(terminal.id)).includes("from-a-terminal"),
  );
  await client.killTerminal(terminal.id);
  await client.close();
  return ui;
});

step("starts its JavaScript again after an error that ends it", async (app, ui) => {
  const { pid } = daemon();
  // Fails in the runtime that evaluates it now, and not in the one after that.
  const end = Date.now() + 3000;
  appendFileSync(
    path.join(app, "Contents/Resources/index.bundle"),
    `\n;if(Date.now()<${end}){while(Date.now()<${end});throw new Error("the test ends the JavaScript")}\n`,
  );
  await ui.client.request("reload");
  await until("the note in the log", () => log().includes("[recovery] JavaScript ended"));
  assert.match(log(), /the test ends the JavaScript.*starting it again \(restart 1/);
  await sleep(3000);
  await until("the page", async () => (await ui.text()).includes("New workspace"));
  assert.ok(isAlive(ui.pid));
  assert.equal(daemon()?.pid, pid);
  return ui;
});

step("starts again after a crash, with the daemon that still runs", async (_app, ui) => {
  const { pid } = daemon();
  process.kill(ui.pid, "SIGSEGV");
  const next = await ui.successor();
  assert.notEqual(next.pid, ui.pid);
  await until("the page", async () => (await next.text()).includes("New workspace"));
  assert.match(log(), /\[recovery\] The app crashed \(SIGSEGV\); started it again \(restart 1/);
  assert.equal(daemon()?.pid, pid);
  await next.capture("after-crash");
  return next;
});

step("quits", async (_app, ui) => {
  const { pid } = daemon();
  await ui.quit();
  console.log(`  the daemon ${isAlive(pid) ? "still runs" : "ended too"}`);
  if (isAlive(pid)) process.kill(pid, "SIGTERM");
  await until("the daemon ends", () => !isAlive(pid));
});

await rm(root, { recursive: true, force: true });
await mkdir(root, { recursive: true });
await writeDaemonConfig(files.paseo, port);
const app = await copyApp(path.resolve(values.app), path.join(root, "Paseo GPUI.app"));
let ui;
try {
  for (const { name, run } of steps) {
    console.log(name);
    ui = await run(app, ui);
    assertClaimsNoLinks(root);
  }
  console.log("PASS");
} finally {
  await endEverything(root, files.paseo);
}
