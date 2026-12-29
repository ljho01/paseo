// Drives the GPUI app through the life of the daemon it starts itself. Every process gets a home
// of its own, so neither the user's daemon nor their files are involved.
//
// Needs a bundle without a configured daemon, because one with a daemon never starts its own:
//
//   EXPO_PUBLIC_LOCAL_DAEMON=" " tools/build.sh bundle
//   node packages/app/gpui/parity/managed-daemon.mjs --port 6784 --ssh-port 6783 [--headless]
//
// SSH is tested against an sshd of its own with keys made for the run. The `ssh` the app finds
// takes its configuration from the test alone, because `HOME` does not keep it out of ~/.ssh.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, rm, symlink, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { launchGpuiApp } from "@react-native-gpui/driver";
import { cleanEnvironment, repoRoot } from "./paths.mjs";

// `ws` next to this file is React Native's 6.x; the client needs the current one.
const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");

const { values } = parseArgs({
  options: {
    port: { type: "string" },
    "ssh-port": { type: "string" },
    // Without a display, such as on a locked Mac. The app has no AppKit then.
    headless: { type: "boolean", default: false },
  },
});
const port = Number(values.port);
const sshPort = Number(values["ssh-port"]);
for (const [name, value] of Object.entries({ port, "ssh-port": sshPort })) {
  assert(value > 1024 && ![6767, 6768, 6790].includes(value), `Pass --${name} with a free port`);
}

const root = path.join(repoRoot, ".artifacts/gpui/managed-daemon");
const home = path.join(root, "paseo");
const remoteHome = path.join(root, "remote");
const sshDir = path.join(root, "ssh");
const userHome = path.join(root, "user");
const captures = path.join(root, "captures");
const bundle = path.join(repoRoot, ".artifacts/gpui/paseo.bundle");
const executable =
  process.env.PARITY_GPUI_EXECUTABLE ??
  path.join(repoRoot, "../build/target/release/react-native-gpui-paseo-gpui");

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function until(what, check, timeout = 40_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const result = await check();
    if (result) return result;
    await sleep(100);
  }
  throw new Error(`Timed out: ${what}`);
}

function isAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/** The lock of the daemon in a home, when its process runs. */
function lock(folder = home) {
  try {
    const value = JSON.parse(readFileSync(path.join(folder, "paseo.pid"), "utf8"));
    return isAlive(value.pid) ? value : null;
  } catch {
    return null;
  }
}

async function launch(env = {}) {
  const startedAt = performance.now();
  const app = await launchGpuiApp({
    executable,
    bundle,
    offscreen: true,
    args: ["-NSRequiresAquaSystemAppearance", "YES"],
    idleOptions: { ignore: ["animations", "timers", "frames"] },
    env: cleanEnvironment({
      RN_GPUI_DEV_MODE: "0",
      RN_GPUI_APP_DATA_DIR: path.join(root, "app-data"),
      XDG_DATA_HOME: path.join(root, "app-data"),
      HOME: userHome,
      SHELL: "/bin/zsh",
      PASEO_HOME: home,
      // A question is a sheet of AppKit otherwise.
      ...(values.headless ? { RN_GPUI_TEST_HEADLESS: "1", RN_GPUI_ALERT_DIALOG: "1" } : {}),
      ...env,
    }),
  });
  console.log(`  window after ${Math.round(performance.now() - startedAt)} ms, pid ${app.pid}`);
  apps.add(app);
  /** The control on screen, once it stands still: a banner that comes or goes moves the page. */
  const locate = (by, value, options = { exact: true }) => {
    let last;
    return until(`${by} ${options.name ?? value}`, async () => {
      const nodes = await app.query(by, value, options);
      const node = nodes.find((match) => match.visible && match.frame.width > 0);
      const still = node && last && node.frame.x === last.x && node.frame.y === last.y;
      last = node?.frame;
      return still ? node : undefined;
    });
  };
  const click = async (...query) => {
    await app.click((await locate(...query)).tag);
    await sleep(700);
  };
  return {
    app,
    find: (testID) => locate("testID", testID),
    click: (testID) => click("testID", testID),
    clickText: (text) => click("text", text),
    toggle: (label) => click("role", "switch", { exact: true, name: label }),
    /** Presses a button of the question on screen. */
    answer: async (label) => {
      const alert = await until(`the question with ${label}`, () => app.request("alertState"));
      const button = alert.buttons.indexOf(label);
      assert(button >= 0, `No ${label} in ${JSON.stringify(alert)}`);
      await app.request("alertRespond", { button });
      await sleep(700);
      return alert.title;
    },
    text: async () => (await app.query("text", "")).map((node) => node.text).join("\n"),
    capture: async (name) => {
      await writeFile(path.join(captures, `${name}.png`), await app.screenshot());
    },
    /** Asks the app to quit. Answers how long it took. */
    quit: async (whileItWaits, ask = askToQuit) => {
      const from = performance.now();
      await ask(app);
      await whileItWaits?.();
      app.disconnect();
      await until("the app ends", () => !isAlive(app.pid));
      apps.delete(app);
      return Math.round(performance.now() - from);
    },
  };
}

const apps = new Set();

async function askToQuit(app) {
  if (values.headless) process.kill(app.pid, "SIGTERM");
  else await app.press("cmd-q").catch(() => {});
}

/** Sends the event that a logout and Quit in the Dock's menu send. */
async function askToQuitFromOutside(app) {
  const running = `$.NSRunningApplication.runningApplicationWithProcessIdentifier(${app.pid})`;
  const script = `ObjC.import("AppKit"); ${running}.terminate`;
  execFileSync("osascript", ["-l", "JavaScript", "-e", script]);
}

/** Runs what the Electron app would, as another app on this computer. */
async function startForeignDaemon(serverDir, folder = home) {
  const child = spawn(process.execPath, ["dist/scripts/supervisor-entrypoint.js"], {
    cwd: serverDir,
    env: cleanEnvironment({ HOME: userHome, PASEO_HOME: folder, PASEO_DESKTOP_MANAGED: "1" }),
    stdio: "ignore",
    detached: true,
  });
  child.unref();
  await until("the other daemon", () => lock(folder)?.pid === child.pid && lock(folder).listen);
}

async function stopDaemon(folder = home) {
  const daemon = lock(folder);
  if (!daemon) return;
  process.kill(daemon.pid, "SIGTERM");
  // A step that failed may have left it halted.
  process.kill(daemon.pid, "SIGCONT");
  await until("the daemon ends", () => !isAlive(daemon.pid));
}

/** The server of another version, on a copy that takes no space on APFS. */
async function otherServer(version) {
  const copy = path.join(root, "other-version");
  await mkdir(path.join(copy, "packages"), { recursive: true });
  const target = path.join(copy, "packages/server");
  execFileSync("cp", ["-cR", path.join(repoRoot, "packages/server"), target]);
  await symlink(path.join(repoRoot, "node_modules"), path.join(copy, "node_modules"));
  const manifest = JSON.parse(readFileSync(path.join(target, "package.json"), "utf8"));
  await writeFile(path.join(target, "package.json"), JSON.stringify({ ...manifest, version }));
  return target;
}

function withDescendants(pid) {
  const table = execFileSync("ps", ["-axo", "pid=,ppid="], { encoding: "utf8" });
  const processes = table
    .trim()
    .split("\n")
    .map((line) => line.trim().split(/\s+/).map(Number));
  const found = [pid];
  for (const parent of found) {
    for (const [child, parentPid] of processes) if (parentPid === parent) found.push(child);
  }
  return found;
}

/** The network sockets of a process and of those it started. */
function openSockets(pid) {
  const args = ["-nP", "-a", "-p", withDescendants(pid).join(","), "-i", "-Fn"];
  // `lsof` fails when there are none.
  return spawnSync("lsof", args, { encoding: "utf8" }).stdout;
}

/** The process that serves the port. */
function listener() {
  const args = ["-nP", "-t", `-iTCP:${port}`, "-sTCP:LISTEN"];
  return Number(spawnSync("lsof", args, { encoding: "utf8" }).stdout);
}

/** An sshd for this user, which admits a key made for the run. */
async function startSshd() {
  for (const name of ["host", "user"]) {
    const file = path.join(sshDir, name);
    execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f", file]);
  }
  const lines = (entries) => `${entries.join("\n")}\n`;
  await writeFile(
    path.join(sshDir, "sshd_config"),
    lines([
      "ListenAddress 127.0.0.1",
      `Port ${sshPort}`,
      `HostKey ${sshDir}/host`,
      `AuthorizedKeysFile ${sshDir}/user.pub`,
      `PidFile ${sshDir}/sshd.pid`,
      "StrictModes no",
      "UsePAM no",
      "PasswordAuthentication no",
      "KbdInteractiveAuthentication no",
    ]),
  );
  await writeFile(
    path.join(sshDir, "config"),
    lines([
      "Host lane-box",
      "  HostName 127.0.0.1",
      "Host *",
      `  Port ${sshPort}`,
      `  IdentityFile ${sshDir}/user`,
      "  IdentitiesOnly yes",
      "  IdentityAgent none",
      "  GlobalKnownHostsFile /dev/null",
      `  UserKnownHostsFile ${sshDir}/known_hosts`,
      "  StrictHostKeyChecking accept-new",
    ]),
  );
  const sshd = spawn("/usr/sbin/sshd", ["-D", "-e", "-f", path.join(sshDir, "sshd_config")], {
    stdio: "ignore",
  });
  await until("sshd", () => existsSync(path.join(sshDir, "sshd.pid")));
  return sshd;
}

/** The `ssh` programs that carry the app's connections, also those the app left behind. */
function sshProcesses() {
  const table = execFileSync("ps", ["-axo", "pid=,command="], { encoding: "utf8" });
  return table
    .split("\n")
    .filter((line) => line.includes(`${sshDir}/config`))
    .map((line) => Number.parseInt(line, 10));
}

async function addSshHost(ui, target) {
  await ui.app.typeText((await ui.find("remote-ssh-target-input")).tag, target);
  await ui.click("remote-ssh-submit");
}

async function openDaemonSettings(ui) {
  await ui.click("sidebar-settings");
  await ui.click("settings-host-section-daemon");
  await until("the status", async () => (await ui.text()).includes("PID"));
}

const config = (daemon) => ({
  version: 1,
  daemon: { listen: `127.0.0.1:${port}`, relay: { enabled: false }, ...daemon },
  features: { dictation: { enabled: false }, voiceMode: { enabled: false } },
  agents: {
    providers: Object.fromEntries(
      ["claude", "codex", "opencode", "copilot", "pi", "antigravity", "muse"].map((id) => [
        id,
        { enabled: false },
      ]),
    ),
  },
});
const writeConfig = (value) => writeFile(path.join(home, "config.json"), JSON.stringify(value));

const steps = [];
const step = (name, run) => steps.push({ name, run });

step("starts a daemon at launch, with the login shell's environment", async () => {
  const ui = await launch();
  await until("the splash", async () => (await ui.text()).length > 0);
  await ui.capture("starting");
  const daemon = await until("the daemon listens", () => lock()?.listen && lock());
  assert.equal(daemon.listen, `127.0.0.1:${port}`);
  assert.equal(daemon.desktopManaged, true);
  const environment = readFileSync(path.join(userHome, `node-${daemon.pid}`), "utf8");
  assert.match(environment, /^FROM_LOGIN_SHELL=yes$/m);
  assert.match(environment, new RegExp(`^PASEO_HOME=${home}$`, "m"));
  assert.match(environment, /^PASEO_CLI=.*\/packages\/cli\/bin\/paseo$/m);
  assert.doesNotMatch(environment, /^(RN_GPUI_|PASEO_LISTEN)/m);
  const files = execFileSync("lsof", ["-p", String(daemon.pid), "-Fn"], { encoding: "utf8" });
  assert.doesNotMatch(files, /app-data|paseo\.bundle/, "the daemon holds files of the app");
  await ui.clickText("Skip setup");
  await ui.capture("started");
  assert.match(openSockets(daemon.pid), new RegExp(`:${port}$`, "m"));
  assert.doesNotMatch(openSockets(ui.app.pid), new RegExp(`->.*:${port}$`, "m"));
  return ui;
});

step("shows the daemon's status and log", async (ui) => {
  await openDaemonSettings(ui);
  await ui.capture("settings-owned");
  const text = await ui.text();
  assert.match(text, new RegExp(`PID ${lock().pid}`));
  assert.match(text, /Launched by this Desktop session/);
  await ui.clickText("Open logs");
  await ui.capture("settings-logs");
  await ui.app.press("escape");
  await sleep(500);
  await ui.clickText("View status");
  await until("the CLI's answer", async () => (await ui.text()).includes("Daemon status"));
  await ui.capture("settings-full-status");
  await ui.app.press("escape");
  await until("the sheet closes", async () => !(await ui.text()).includes("ownerEndpoint"));
  return ui;
});

step("pastes the path of a file dropped on a terminal", async (ui) => {
  await ui.click("settings-back-to-workspace");
  const folder = path.join(userHome, "project");
  const typed = path.join(userHome, "typed");
  await mkdir(folder);
  const { DaemonClient } = await import(
    pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
  );
  const client = new DaemonClient({
    url: `ws://127.0.0.1:${port}/ws`,
    clientId: "managed-daemon-test",
    clientType: "cli",
    appVersion: JSON.parse(readFileSync(path.join(repoRoot, "package.json"), "utf8")).version,
    webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
  });
  await client.connect();
  const created = await client.createWorkspace({ source: { kind: "directory", path: folder } });
  const { terminal } = await client.createTerminal(folder, "Typed", undefined, {
    command: "/bin/sh",
    args: ["-c", `stty raw -echo; exec cat > "${typed}"`],
    workspaceId: created.workspace.id,
  });
  const serverId = readFileSync(path.join(home, "server-id"), "utf8").trim();
  await ui.click(`sidebar-workspace-row-${serverId}:${created.workspace.id}`);
  await ui.click(`workspace-tab-terminal_${terminal.id}`);
  const { frame } = await ui.find("terminal-surface");
  const at = { x: frame.x + frame.width / 2, y: frame.y + frame.height / 2 };
  const file = path.join(userHome, "a file.txt");
  await writeFile(file, "text");
  await ui.app.request("dragFiles", { ...at, paths: [file] });
  await sleep(300);
  await ui.capture("terminal-drag");
  await ui.app.request("dropFiles", at);
  const text = await until("the path", () => existsSync(typed) && readFileSync(typed, "utf8"));
  assert(text.includes(`'${file}'`), text);
  await client.killTerminal(terminal.id);
  await client.close();
  await openDaemonSettings(ui);
  return ui;
});

step("stops and starts its daemon when the user says so", async (ui) => {
  const { pid } = lock();
  await ui.clickText("Stop daemon");
  await ui.answer("Cancel");
  assert.equal(lock()?.pid, pid);
  await ui.clickText("Stop daemon");
  assert.match(await ui.answer("Stop daemon"), new RegExp(`Supervisor PID: ${pid}`));
  await until("the daemon ends", () => !isAlive(pid) && !lock());
  await until("the page says so", async () => (await ui.text()).includes("not running"));
  await until("the host is gone", async () => (await ui.text()).includes("Failed to connect"));
  await ui.capture("settings-stopped");
  await ui.toggle("Manage built-in daemon");
  await ui.answer("Pause management");
  await ui.toggle("Manage built-in daemon");
  await until("a new daemon", () => lock()?.listen);
  await until("the page shows it", async () => (await ui.text()).includes(`PID ${lock().pid}`));
  await ui.capture("settings-started-again");
  const next = lock().pid;
  await ui.toggle("Manage built-in daemon");
  await ui.answer("Pause and stop");
  await until("the daemon ends", () => !isAlive(next));
  await ui.toggle("Manage built-in daemon");
  await until("a new daemon", () => lock()?.listen);
  return ui;
});

step("restarts its daemon from the host page", async (ui) => {
  const supervisor = lock().pid;
  const worker = listener();
  await until("the host connects", async () => (await ui.text()).includes("Online"));
  const [button] = await ui.app.query("testID", "host-page-restart-button", { exact: true });
  const { tag } = await ui.find("host-page-daemon-lifecycle-card");
  await ui.app.scroll(tag, 0, 400 - button.frame.y);
  await sleep(700);
  await ui.click("host-page-restart-button");
  await ui.answer("Restart");
  await until("a new worker", () => listener() && listener() !== worker);
  await until("the host connects again", async () => (await ui.text()).includes("Online"));
  assert.equal(lock().pid, supervisor);
  return ui;
});

step("attaches to its daemon after a crash", async (ui) => {
  const { pid } = lock();
  process.kill(ui.app.pid, "SIGKILL");
  ui.app.disconnect();
  apps.delete(ui.app);
  await sleep(500);
  assert.equal(lock()?.pid, pid);
  const next = await launch();
  await openDaemonSettings(next);
  assert.match(await next.text(), /Attached to an existing daemon/);
  assert.equal(lock().pid, pid);
  await next.capture("settings-attached");
  await next.app.close();
  apps.delete(next.app);
  assert.equal(lock()?.pid, pid, "closing the app stopped a daemon of an earlier session");
  await stopDaemon();
});

step("asks before it replaces another app's daemon of another version", async () => {
  await startForeignDaemon(await otherServer("0.1.2"));
  const { pid } = lock();
  const ui = await launch();
  await ui.find("foreign-daemon-callout");
  await ui.capture("foreign-version");
  assert.match(await ui.text(), /It runs v0\.1\.2/);
  assert.equal(lock().pid, pid);
  return ui;
});

step("leaves the other daemon running when it quits", async (ui) => {
  const { pid } = lock();
  console.log(`  quit took ${await ui.quit()} ms`);
  await sleep(500);
  assert.equal(lock()?.pid, pid);
});

step("replaces it when the user says so, and stops its own on quit", async () => {
  const { pid } = lock();
  const ui = await launch();
  await ui.find("foreign-daemon-callout");
  await ui.clickText("Replace daemon");
  await ui.answer("Replace daemon");
  await until("the new daemon", () => lock()?.listen && lock().pid !== pid);
  await until("the callout leaves", async () => !(await ui.text()).includes("It runs v0.1.2"));
  await ui.capture("foreign-version-replaced");
  const own = lock().pid;
  // A daemon that does not answer keeps the app waiting for the picture.
  process.kill(own, "SIGSTOP");
  await ui.quit(async () => {
    await until("the overlay", async () => (await ui.text()).includes("Quitting Paseo..."));
    await sleep(300);
    await ui.capture("quitting");
    process.kill(own, "SIGCONT");
  });
  assert.equal(isAlive(own), false);
  assert.equal(existsSync(path.join(home, "paseo.pid")), false);
});

step("lets a logout wait for its daemon, whatever else asks it to quit", async () => {
  const ui = await launch();
  const { pid } = await until("the daemon listens", () => lock()?.listen && lock());
  process.kill(pid, "SIGSTOP");
  await ui.quit(
    async () => {
      await until("the overlay", async () => (await ui.text()).includes("Quitting Paseo..."));
      await askToQuit(ui.app);
      await sleep(500);
      assert.equal(isAlive(ui.app.pid), true, "the second time ended the app");
      process.kill(pid, "SIGCONT");
    },
    values.headless ? askToQuit : askToQuitFromOutside,
  );
  assert.equal(isAlive(pid), false);
});

step("ends when its daemon does not", async () => {
  const ui = await launch();
  const { pid } = await until("the daemon listens", () => lock()?.listen && lock());
  process.kill(pid, "SIGSTOP");
  console.log(`  quit took ${await ui.quit()} ms`);
  // The end of the app is what wakes the stopped daemon, which then has the signal to end.
  await until("the daemon ends", () => !isAlive(pid));
});

step("keeps its daemon running after quit when the user wants it", async () => {
  const ui = await launch();
  await until("the daemon listens", () => lock()?.listen);
  await openDaemonSettings(ui);
  await ui.toggle("Keep daemon running after quit");
  const { pid } = lock();
  await ui.quit();
  await sleep(500);
  assert.equal(lock()?.pid, pid);
  const next = await launch();
  await openDaemonSettings(next);
  assert.equal(lock().pid, pid);
  await next.toggle("Keep daemon running after quit");
  await next.quit();
  assert.equal(lock()?.pid, pid, "quitting stopped a daemon of an earlier session");
  await stopDaemon();
});

step("shows why a daemon does not start", async () => {
  await writeFile(path.join(home, "config.json"), "{ broken");
  const next = await launch();
  await until("the error", async () => (await next.text()).includes("Daemon failed to start"));
  await next.capture("start-failed");
  await writeConfig(config());
  const [text] = await next.app.query("text", "Something went wrong", { exact: true });
  await next.app.scroll(text.tag, 0, -100_000);
  await sleep(700);
  await next.capture("start-failed-end");
  await next.clickText("Retry");
  await until("the daemon listens", () => lock()?.listen);
  await sleep(2000);
  await next.capture("start-retried");
  return next;
});

step("connects over the owner's socket when TCP is off", async (previous) => {
  await previous.app.close();
  apps.delete(previous.app);
  await stopDaemon();
  await writeConfig(config({ listen: `unix://${path.join(root, "daemon.sock")}` }));
  const ui = await launch();
  const daemon = await until("the daemon listens", () => lock()?.listen && lock());
  assert.match(daemon.listen, /daemon\.sock$/);
  await openDaemonSettings(ui);
  await ui.capture("socket-only");
  // The daemon's endpoints for agents and for MCP have loopback ports of their own.
  assert.doesNotMatch(openSockets(daemon.pid), new RegExp(`:${port}$`, "m"));
  assert.doesNotMatch(openSockets(ui.app.pid), new RegExp(`->.*:${port}$`, "m"));
  return ui;
});

step("connects to another computer over SSH", async (ui) => {
  await mkdir(remoteHome);
  await writeFile(path.join(remoteHome, "config.json"), JSON.stringify(config()));
  await startForeignDaemon(path.join(repoRoot, "packages/server"), remoteHome);
  sshd = await startSshd();
  await ui.click("settings-section-hosts");
  await ui.click("client-hosts-add-row");
  await ui.capture("add-host");
  await ui.click("add-host-method-remote-ssh");
  await addSshHost(ui, "ssh://nobody@lane-box");
  await until("the refusal", async () => (await ui.text()).includes("Unable to connect over SSH"));
  await ui.capture("ssh-refused");
  assert.deepEqual(sshProcesses(), []);
  await ui.clickText("Cancel");
  await ui.click("add-host-method-remote-ssh");
  await addSshHost(ui, `ssh://lane-box?daemonPort=${port}`);
  await until("the form closes", async () => !(await ui.text()).includes("Connecting..."));
  await sleep(2000);
  await ui.capture("ssh-connected");
  assert.equal(sshProcesses().length, 1);
  return ui;
});

step("connects again after the SSH connection dropped", async (ui) => {
  const [pid] = sshProcesses();
  process.kill(pid, "SIGKILL");
  await until("a new connection", () => sshProcesses().some((other) => other !== pid));
  await sleep(2000);
  assert.equal(sshProcesses().length, 1);
  await ui.capture("ssh-reconnected");
  return ui;
});

step("leaves no ssh behind when it is killed", async (ui) => {
  process.kill(ui.app.pid, "SIGKILL");
  ui.app.disconnect();
  apps.delete(ui.app);
  await until("ssh ends", () => sshProcesses().length === 0, 5000);
  return launch();
});

step("leaves no ssh behind when it quits", async (ui) => {
  await until("ssh connects at launch", () => sshProcesses().length > 0);
  await ui.quit();
  assert.deepEqual(sshProcesses(), []);
});

await rm(root, { recursive: true, force: true });
for (const folder of [home, userHome, sshDir, captures]) await mkdir(folder, { recursive: true });
// The login shell alone knows this Node, which writes down what it was started with.
await mkdir(path.join(userHome, "bin"));
await writeFile(
  path.join(userHome, "bin/node"),
  `#!/bin/sh\nenv > "${userHome}/node-$$"\nexec "${process.execPath}" "$@"\n`,
  { mode: 0o755 },
);
await writeFile(
  path.join(userHome, "bin/ssh"),
  `#!/bin/sh\nexec /usr/bin/ssh -F "${sshDir}/config" "$@"\n`,
  { mode: 0o755 },
);
await writeFile(
  path.join(userHome, ".zshrc"),
  'export FROM_LOGIN_SHELL=yes PATH="$HOME/bin:$PATH"\n',
);
await writeConfig(config());

let ui;
let sshd;
try {
  for (const { name, run } of steps) {
    console.log(name);
    ui = await run(ui);
  }
  console.log("PASSED");
} catch (error) {
  for (const app of apps)
    await writeFile(path.join(captures, "failed.png"), await app.screenshot());
  throw error;
} finally {
  for (const app of apps) await app.close();
  sshd?.kill();
  await stopDaemon();
  await stopDaemon(remoteHome);
}
