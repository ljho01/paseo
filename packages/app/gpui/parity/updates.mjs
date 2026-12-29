// Drives a packaged app through its updates, against a feed on this computer that a key made for
// the test signs. See `test-release.mjs` for the build.
//
//   node packages/app/gpui/parity/updates.mjs --app "<folder>.noindex/Paseo GPUI.app" --port 6775
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, createReadStream, existsSync, readFileSync, statSync } from "node:fs";
import { mkdir, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import path from "node:path";
import { parseArgs } from "node:util";
import { loadReleaseConfig } from "../packaging/release-config.mjs";
import { feedFileName, signFeed, updateManifest } from "../packaging/update-feed.mjs";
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
  versionOf,
  writeDaemonConfig,
} from "./packaged.mjs";
import { repoRoot } from "./paths.mjs";
import { testRelease } from "./test-release.mjs";

const { values } = parseArgs({ options: { app: { type: "string" }, port: { type: "string" } } });
const root = path.join(repoRoot, ".artifacts/gpui/updates.noindex");
const files = homes(root);
const feed = path.join(root, "feed");
const app = path.join(root, "apps/Paseo GPUI.app");
const archive = path.join(feed, "Paseo GPUI.zip");
const source = path.resolve(values.app);
const release = loadReleaseConfig(testRelease.config);
const data = path.join(files.data, release.identifier);
const staged = path.join(files.data, "cache", release.identifier, "updates.noindex");
const OLD = "1.0.0";
const NEW = "1.1.0";
const NIGHTLY = "1.2.0-nightly.1";
const daemon = () => daemonLock(files.paseo);
const log = () => readFileSync(mainLog(files.data), "utf8");

/** What the app asked the feed for. */
let requests = [];
/** Bytes a second, so that a download can be seen. */
let speed = Infinity;
const server = createServer((request, response) => {
  const name = decodeURIComponent(path.basename(request.url));
  requests.push(name);
  const file = path.join(feed, name);
  if (!existsSync(file)) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "content-length": statSync(file).size });
  if (!name.endsWith(".zip")) {
    response.end(readFileSync(file));
    return;
  }
  const chunk = 1 << 22;
  const stream = createReadStream(file, { highWaterMark: chunk });
  stream.on("data", (bytes) => {
    response.write(bytes);
    if (speed === Infinity) return;
    stream.pause();
    setTimeout(() => stream.resume(), (chunk / speed) * 1000);
  });
  stream.on("end", () => response.end());
  response.on("close", () => stream.destroy());
});

async function publish(channel, version, change = (manifest) => manifest) {
  const manifest = change(updateManifest({ release, channel, version, archive, notes: "Notes" }));
  await writeFile(
    path.join(feed, feedFileName(release, channel, "arm64")),
    signFeed(manifest, readFileSync(testRelease.key), release),
  );
}

/** Puts an app of a version into the archive of the feed. `change` edits it once it is signed. */
async function pack(version, change) {
  const folder = path.join(root, "pack");
  const packed = await copyApp(source, path.join(folder, "Paseo GPUI.app"), { version });
  await change?.(packed);
  await rm(archive, { force: true });
  // Without compression, which would take most of the time of this test.
  execFileSync("/usr/bin/ditto", [
    "-c",
    "-k",
    "--keepParent",
    "--sequesterRsrc",
    "--zlibCompressionLevel",
    "0",
    packed,
    archive,
  ]);
  await rm(folder, { recursive: true });
}

/** A fresh computer with the old version and the user's choice. */
async function install(settings) {
  await rm(path.dirname(app), { recursive: true, force: true });
  await rm(files.data, { recursive: true, force: true });
  await copyApp(source, app, { version: OLD });
  await mkdir(data, { recursive: true });
  await writeFile(
    path.join(data, "desktop-settings.json"),
    JSON.stringify({ version: 1, settings }),
  );
  requests = [];
}

async function launch() {
  const ui = await launchPackaged(app, files, { headless: true });
  await until("the daemon listens", () => daemon()?.listen);
  // The question of a first start, which comes a moment after the host.
  await ui.clickText("Skip setup");
  return ui;
}

async function openAbout(ui) {
  await ui.click("sidebar-settings");
  await ui.click("settings-section-about");
  await until("the rows", async () => (await ui.text()).includes("App updates"));
}

const shows = (ui, text) => until(text, async () => (await ui.text()).includes(text));

const steps = [];
const step = (name, run) => steps.push({ name, run });

step("notify: shows the update, and downloads it when the user says so", async () => {
  await install({ updates: { mode: "notify" } });
  await publish("stable", NEW);
  let ui = await launch();
  await shows(ui, `v${NEW} is available`);
  await ui.capture("notify-callout");
  await openAbout(ui);
  await shows(ui, `Update available: v${NEW}`);
  await ui.capture("notify-about");
  assert.ok(!requests.some((name) => name.endsWith(".zip")), "it downloaded without being asked");
  assert.ok(existsSync(path.join(data, ".updaterId")));

  const { pid } = daemon();
  speed = 150e6;
  await ui.clickText(`Download v${NEW}`);
  const question = await ui.answer("Download & install");
  assert.match(question.title, /^This downloads and installs the Paseo update/);
  await until("the progress", async () => /Downloading.*\d+%/.test(await ui.text()));
  await ui.capture("notify-downloading");
  const next = await ui.successor();
  speed = Infinity;
  ui = next;
  assert.equal(versionOf(app), NEW);
  assert.ok(!isAlive(pid), "the old daemon still runs");
  await until("the new daemon", () => daemon()?.listen && daemon().pid !== pid);
  await until("the old app is gone", () => !existsSync(staged));
  assert.equal(requests.filter((name) => name.endsWith(".zip")).length, 1);
  await openAbout(ui);
  await sleep(1500);
  await ui.capture("notify-installed");
  assert.match(await ui.text(), /App is up to date|Up to date\./);
  await ui.quit();
  assert.equal(versionOf(app), NEW);
});

step("automatic: downloads by itself and installs on quit, without a restart", async () => {
  await install({ updates: { mode: "automatic" } });
  const ui = await launch();
  await until("the download", () => log().includes("update downloaded"));
  await sleep(1000);
  await openAbout(ui);
  await shows(ui, `Ready to install: v${NEW}`);
  await ui.capture("automatic-ready");
  assert.equal(versionOf(app), OLD);
  await ui.quit();
  await until("the new version", () => versionOf(app) === NEW);
  await sleep(1500);
  assert.equal(daemon(), null);
  assert.ok(!existsSync(staged), "the old app is still in the cache");
});

step("off: asks the feed only when the user does", async () => {
  await install({ updates: { mode: "off" } });
  const ui = await launch();
  await openAbout(ui);
  await sleep(2000);
  await ui.capture("off");
  assert.deepEqual(requests, []);
  await ui.clickText("Check");
  await shows(ui, `Update available: v${NEW}`);
  assert.ok(requests.length > 0 && !requests.some((name) => name.endsWith(".zip")));
  await ui.quit();
  assert.equal(versionOf(app), OLD);
});

step("nightly: follows the channel the user chooses", async () => {
  await install({ updates: { mode: "notify" } });
  await publish("nightly", NIGHTLY);
  const ui = await launch();
  await openAbout(ui);
  await ui.clickText("Nightly");
  await ui.answer("Use Nightly");
  await until("the nightly feed", () => requests.some((name) => name.startsWith("nightly-")));
  await shows(ui, NIGHTLY);
  await ui.capture("nightly");
  await ui.quit();
});

/** An update that must not be installed: what is wrong with it, and the error the user reads. */
async function refuses(error, name) {
  await install({ updates: { mode: "notify" } });
  const ui = await launch();
  await openAbout(ui);
  await shows(ui, `Update available: v${NEW}`);
  await ui.clickText(`Download v${NEW}`);
  await ui.answer("Download & install");
  await shows(ui, error);
  await ui.capture(name);
  assert.ok(isAlive(ui.pid));
  await until("the daemon runs", () => daemon()?.listen);
  assert.equal(versionOf(app), OLD);
  execFileSync("/usr/bin/codesign", ["--verify", "--deep", "--strict", app]);
  return ui;
}

step("refuses a feed that another key signed", async () => {
  await install({ updates: { mode: "notify" } });
  const file = path.join(feed, feedFileName(release, "stable", "arm64"));
  const signed = JSON.parse(readFileSync(file, "utf8"));
  const manifest = JSON.stringify({ ...JSON.parse(signed.manifest), version: "9.0.0" });
  await writeFile(file, JSON.stringify({ ...signed, manifest }));
  const ui = await launch();
  await openAbout(ui);
  await ui.clickText("Check");
  await shows(ui, "signature");
  await ui.capture("bad-signature");
  assert.doesNotMatch(await ui.text(), /9\.0\.0/);
  await ui.quit();
});

step("refuses an archive that is not the one of the feed", async () => {
  await publish("stable", NEW, (manifest) => ({
    ...manifest,
    sha512: Buffer.alloc(64).toString("base64"),
  }));
  const ui = await refuses("checksum", "bad-checksum");
  assert.ok(!existsSync(staged), "the refused archive is still there");
  await ui.quit();
});

step("keeps the old app when its folder cannot be changed", async () => {
  await publish("stable", NEW);
  await install({ updates: { mode: "notify" } });
  const folder = path.dirname(app);
  const ui = await launch();
  const { pid } = daemon();
  await openAbout(ui);
  await shows(ui, `Update available: v${NEW}`);
  chmodSync(folder, 0o555);
  try {
    await ui.clickText(`Download v${NEW}`);
    await ui.answer("Download & install");
    await shows(ui, "The app cannot be replaced in");
    await ui.capture("no-permission");
    assert.ok(!requests.some((name) => name.endsWith(".zip")), "it downloaded for nothing");
    assert.equal(versionOf(app), OLD);
    assert.equal(daemon()?.pid, pid, "the daemon stopped for an update that cannot be installed");
  } finally {
    chmodSync(folder, 0o755);
  }
  await ui.quit();
});

step("refuses an app whose files were changed after it was signed", async () => {
  await pack(NEW, (packed) => writeFile(path.join(packed, "Contents/Resources/added"), ""));
  await publish("stable", NEW);
  const ui = await refuses("signature", "changed-app");
  await ui.quit();
});

await rm(root, { recursive: true, force: true });
await mkdir(feed, { recursive: true });
await writeDaemonConfig(files.paseo, Number(values.port));
await new Promise((resolve) => server.listen(testRelease.feedPort, "127.0.0.1", resolve));
try {
  await pack(NEW);
  for (const { name, run } of steps) {
    console.log(name);
    await run();
    assertClaimsNoLinks(root);
  }
  console.log("PASS");
} finally {
  server.close();
  server.closeAllConnections();
  await endEverything(root, files.paseo);
}
