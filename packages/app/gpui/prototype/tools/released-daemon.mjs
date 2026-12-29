// Puts the daemon and the CLI of an installed Paseo into a packaged GPUI app, in place of the ones of
// this repository, and signs the app again.
//
//   node tools/released-daemon.mjs <Paseo GPUI.app> <Paseo.app> <folder for the unpacked files>
//
// This repository's daemon moves the agents and workspaces of ~/.paseo from JSON files into a
// database, after which the installed Paseo 0.22.4 no longer starts. With its own daemon in both
// apps a person can go back and forth between them.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const [app, installed, scratch] = process.argv.slice(2).map((value) => path.resolve(value));
const repository = path.resolve(import.meta.dirname, "../app");
const load = (file) => import(pathToFileURL(path.join(repository, file)).href);
const { signMacosApp } = await load("packages/app/gpui/packaging/macos-app.mjs");
const { loadReleaseConfig } = await load("packages/app/gpui/packaging/release-config.mjs");
const { isShipped } = await load("packages/app/gpui/packaging/daemon-payload.mjs");
const { default: asar } = await load("node_modules/@electron/asar/lib/asar.js");

const resources = path.join(installed, "Contents/Resources");
const version = (bundle) =>
  execFileSync(
    "plutil",
    ["-extract", "CFBundleShortVersionString", "raw", path.join(bundle, "Contents/Info.plist")],
    { encoding: "utf8" },
  ).trim();
assert.equal(version(installed), version(app), "The two apps have different versions");

rmSync(scratch, { recursive: true, force: true });
mkdirSync(scratch, { recursive: true });
try {
  asar.extractAll(path.join(resources, "app.asar"), scratch);
} catch (error) {
  // The installed app leaves out what other systems need, and Claude's own program.
  const missing = [...error.message.matchAll(/app\.asar\.unpacked\/([^']+)'/g)].map(
    ([, file]) => file,
  );
  const foreign = /node-pty\/prebuilds\/(?!darwin-arm64)|claude-agent-sdk-darwin/;
  assert.ok(missing.length > 0 && missing.every((file) => foreign.test(file)), error.message);
}

// Unpacking drops the executable bit of the files beside the archive, such as esbuild's program.
cpSync(path.join(resources, "app.asar.unpacked"), scratch, {
  recursive: true,
  verbatimSymlinks: true,
});

// What the server and the CLI reach, by the way Node looks for packages.
const manifest = (folder) => JSON.parse(readFileSync(path.join(folder, "package.json"), "utf8"));
const find = (from, name) => {
  for (let folder = from; folder.startsWith(scratch); folder = path.dirname(folder)) {
    const candidate = path.join(folder, "node_modules", name);
    if (existsSync(path.join(candidate, "package.json"))) return candidate;
  }
  return null;
};
const found = new Set();
const visit = (folder) => {
  if (found.has(folder)) return;
  found.add(folder);
  const {
    dependencies = {},
    optionalDependencies = {},
    peerDependencies = {},
    peerDependenciesMeta = {},
  } = manifest(folder);
  for (const name of Object.keys({
    ...dependencies,
    ...optionalDependencies,
    ...peerDependencies,
  })) {
    if (name.startsWith("@anthropic-ai/claude-agent-sdk-")) continue;
    const next = find(folder, name);
    const optional = name in optionalDependencies || peerDependenciesMeta[name]?.optional;
    // What the installed app does without, its daemon does not load.
    if (!next && !optional) console.log(`${path.relative(scratch, folder)} comes without ${name}`);
    if (next) visit(next);
  }
};
for (const name of ["server", "cli"]) visit(path.join(scratch, "node_modules/@getpaseo", name));

const target = { platform: "darwin", arch: "arm64" };
const daemon = path.join(app, "Contents/Resources/daemon");
rmSync(path.join(daemon, "node_modules"), { recursive: true });
for (const folder of [...found].sort()) {
  const { name } = manifest(folder);
  cpSync(folder, path.join(daemon, path.relative(scratch, folder)), {
    recursive: true,
    // Otherwise a link inside a package comes to point at the scratch folder.
    verbatimSymlinks: true,
    filter: (source) => {
      const inside = path.relative(folder, source).split(path.sep).join("/");
      return inside === "" || isShipped(name, inside, target);
    },
  });
}
const server = path.join(daemon, "node_modules/@getpaseo/server/dist/server");
cpSync(path.join(resources, "builtin-plugins"), path.join(server, "builtin-plugins"), {
  recursive: true,
});
cpSync(path.join(resources, "app-dist"), path.join(server, "web-ui"), { recursive: true });
for (const folder of readdirSync(path.join(daemon, "node_modules/node-pty/prebuilds")))
  assert.equal(folder, "darwin-arm64");
signMacosApp(app, loadReleaseConfig());
execFileSync("codesign", ["--verify", "--deep", "--strict", app], { stdio: "inherit" });
console.log(`${found.size} packages of Paseo ${version(installed)} in ${app}`);
