// Starts a released package once, away from the data of the person at this Mac: a copy that claims no
// links, with its own HOME, PASEO_HOME, app data and port, in a window behind all others and beyond
// every display.
//
//   node tools/release-smoke.mjs [Paseo GPUI.app] [projects folder of a test daemon]
//
// The app is the output of `package.sh release` unless given. With a projects folder it also shows
// whether the daemon of the package leaves those records as they are.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const workspace = path.resolve(import.meta.dirname, "..");
const packaged = path.resolve(
  process.argv[2] ?? path.join(workspace, "build/package.noindex/Paseo GPUI.app"),
);
const projects = process.argv[3] && path.resolve(process.argv[3]);
const helpers = path.join(workspace, "app/packages/app/gpui/parity/packaged.mjs");
const { copyApp, homes, writeDaemonConfig, daemonLock, until, isAlive, sleep } = await import(
  pathToFileURL(helpers).href
);

const root = path.join(workspace, "build/smoke.noindex");
rmSync(root, { recursive: true, force: true });
mkdirSync(path.join(root, "user"), { recursive: true });
const files = homes(root);
await writeDaemonConfig(files.paseo, 6796);

const copied = path.join(files.paseo, "projects");
if (projects) cpSync(projects, copied, { recursive: true });
function describe(name) {
  const value = JSON.parse(readFileSync(path.join(copied, name), "utf8"));
  if (!Array.isArray(value)) return `${name}: moved elsewhere`;
  const ids = value.map((record) => record.workspaceId ?? record.projectId ?? record.id);
  return `${name}: ${value.length} records, ids ${ids}`;
}
const records = () =>
  existsSync(copied) ? readdirSync(copied).sort().map(describe).join(" | ") : "none";
console.log("records before:", records());

const app = await copyApp(packaged, path.join(root, "Paseo GPUI.app"));
const env = {
  ...files.environment,
  RN_GPUI_BACKGROUND: "1",
  RN_GPUI_TEST_OFF_DISPLAY: "1",
  RN_GPUI_DEV_MODE: "0",
};
for (const name of ["HOME", "PASEO_HOME", "RN_GPUI_APP_DATA_DIR"]) {
  if (!env[name]?.startsWith(root)) throw new Error(`${name} is not in ${root}`);
}
const cli = path.join(app, "Contents/Resources/bin/paseo");
console.log("command:", execFileSync(cli, ["--version"], { env, encoding: "utf8" }).trim());

const child = spawn(
  path.join(app, "Contents/MacOS/Paseo GPUI"),
  ["-NSRequiresAquaSystemAppearance", "YES"],
  { env, stdio: ["ignore", "pipe", "pipe"] },
);
let output = "";
child.stdout.on("data", (data) => (output += data));
child.stderr.on("data", (data) => (output += data));
child.on("exit", (code, signal) => console.log("app ended:", code ?? signal));
let passed = false;
try {
  const lock = await until(
    "the daemon listens",
    () => {
      const found = daemonLock(files.paseo);
      return found?.listen && found;
    },
    60_000,
  );
  console.log("daemon listens on", lock.listen);
  await sleep(8000);
  if (!isAlive(child.pid)) throw new Error("The app ended by itself");
  const sockets = ["-nP", "-a", "-iTCP", "-p", String(child.pid)];
  const open = spawnSync("lsof", sockets, { encoding: "utf8" }).stdout;
  console.log("connections of the app:", open.trim() || "none");
  child.kill("SIGTERM");
  await until("the app ends", () => !isAlive(child.pid), 30_000);
  await sleep(1500);
  console.log("records after:", records());
  console.log("daemon after quit:", isAlive(lock.pid) ? "still runs" : "ended");
  passed = true;
} finally {
  if (isAlive(child.pid)) child.kill("SIGKILL");
  const lock = daemonLock(files.paseo);
  if (lock) process.kill(lock.pid, "SIGTERM");
  if (!passed) {
    const log = path.join(files.data, "logs/sh.paseo.gpui/main.log");
    console.log(output.slice(-1500));
    console.log(existsSync(log) ? readFileSync(log, "utf8").slice(-2500) : "no log");
  }
  const services =
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
  execFileSync(services, ["-u", app], { stdio: "ignore" });
}
