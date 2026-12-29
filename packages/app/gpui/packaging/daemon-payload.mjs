// Collects what a packaged app needs to run the daemon and the `paseo` command without Node or this
// repository: a Node binary, the server and CLI packages, and their production dependencies.
//
// The folders come from the lock file, not from what is installed, so a development dependency
// never travels along. They keep their places relative to each other, so Node resolves every
// import as it does here.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
} from "node:fs";
import path from "node:path";

const ENTRY_PACKAGES = ["packages/server", "packages/cli"];

/** The folders Node looks for packages in, from `location` up to the root of the repository. */
function* searchedFolders(location) {
  let folder = location;
  while (folder) {
    yield `${folder}/node_modules/`;
    const parent = folder.lastIndexOf("/node_modules/");
    folder = parent === -1 ? "" : folder.slice(0, parent);
  }
  yield "node_modules/";
}

function find(packages, location, name) {
  for (const folder of searchedFolders(location)) {
    const entry = packages[folder + name];
    if (entry) return entry.link ? entry.resolved : folder + name;
  }
  return null;
}

const runsOn = (allowed, value) => !allowed || allowed.includes(value);

/**
 * Where the server, the CLI and everything they need at run time are in the repository. Claude's
 * agent SDK has its program as an optional dependency of 200 MB; Paseo runs the user's own.
 */
export function productionPackages(lock, { platform, arch }) {
  const { packages } = lock;
  const found = new Set();
  const visit = (location) => {
    const entry = packages[location];
    if (found.has(location) || !runsOn(entry.os, platform) || !runsOn(entry.cpu, arch)) return;
    if (location.includes("/@anthropic-ai/claude-agent-sdk-")) return;
    found.add(location);
    const optionalPeers = entry.peerDependenciesMeta ?? {};
    const required = [
      ...Object.keys(entry.dependencies ?? {}),
      ...Object.keys(entry.peerDependencies ?? {}).filter((name) => !optionalPeers[name]?.optional),
    ];
    for (const name of required) {
      const dependency = find(packages, location, name);
      assert.ok(dependency, `${location} needs ${name}, which the lock file does not have`);
      visit(dependency);
    }
    for (const name of Object.keys(entry.optionalDependencies ?? {})) {
      const dependency = find(packages, location, name);
      if (dependency) visit(dependency);
    }
  };
  for (const location of ENTRY_PACKAGES) visit(location);
  return [...found].sort();
}

/** `packages/server/node_modules/ws` belongs in `node_modules/@getpaseo/server/node_modules/ws`. */
export function packagedLocation(lock, location) {
  const [, folder, rest] = /^(packages\/[^/]+)(.*)$/.exec(location) ?? [];
  return folder ? `node_modules/${lock.packages[folder].name}${rest}` : location;
}

const UNUSED_FOLDERS = new Set([
  "test",
  "tests",
  "__tests__",
  "powered-test",
  "example",
  "examples",
]);
const UNUSED_FILES = /^(?:readme|changelog)(?:\.md)?$|^\.(?:package-lock\.json|DS_Store)$/i;
/** Source maps, sources that are compiled already, and what a native module is built from. */
const UNUSED_KINDS = /\.(?:map|[cm]?tsx?|flow|cc|cpp|h|o|a|gyp|gypi|mk|pdb|tsbuildinfo)$/;
const TESTS = /\.(?:test|spec)\.[cm]?js$/;

/** Folders and files of single packages that a Mac with this processor does not use. */
function isForeign(name, inside, { platform, arch }) {
  const [top, second] = inside.split("/");
  switch (name) {
    case "node-pty":
      return (
        ["third_party", "deps", "scripts", "src"].includes(top) ||
        (top === "prebuilds" && second !== undefined && second !== `${platform}-${arch}`)
      );
    case "esbuild":
      // A second copy of the program in `@esbuild/<platform>`, for the command line.
      return top === "bin";
    default:
      return false;
  }
}

export function isShipped(name, inside, target) {
  const base = path.posix.basename(inside);
  if (inside.split("/").includes("node_modules")) return false;
  if (UNUSED_FOLDERS.has(inside.split("/")[0]) || UNUSED_FILES.test(base)) return false;
  if (UNUSED_KINDS.test(base) || TESTS.test(base)) return false;
  return !isForeign(name, inside, target);
}

function copyTree(from, to, keep) {
  cpSync(from, to, {
    recursive: true,
    dereference: true,
    filter: (source) => {
      const inside = path.relative(from, source).split(path.sep).join("/");
      return inside === "" || keep(inside);
    },
  });
}

/** What a package of this repository publishes, by the `files` of its manifest. */
function publishedEntries(folder) {
  const { files } = JSON.parse(readFileSync(path.join(folder, "package.json"), "utf8"));
  const listed = files.filter((entry) => !entry.startsWith("!") && !entry.includes("*"));
  return ["package.json", "LICENSE", ...listed].filter((entry) =>
    existsSync(path.join(folder, entry)),
  );
}

const BUILTIN_PLUGINS = "dist/server/builtin-plugins";
const WEB_UI = "dist/server/web-ui";

function copyOwnPackage(from, to, name, target) {
  for (const entry of publishedEntries(from)) {
    copyTree(path.join(from, entry), path.join(to, entry), (inside) => {
      const file = `${entry}/${inside}`;
      if (file === BUILTIN_PLUGINS || file === WEB_UI) return false;
      return isShipped(name, file, target);
    });
  }
}

/** Two names for one library would be two files of 35 MB, as npm knows no links. */
function linkEqualLibraries(folder) {
  const libraries = readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(".dylib"))
    .map(({ name }) => ({ name, bytes: readFileSync(path.join(folder, name)) }))
    .sort((a, b) => b.name.length - a.name.length);
  libraries.forEach(({ name, bytes }, index) => {
    const original = libraries.slice(0, index).find((other) => other.bytes.equals(bytes));
    if (!original) return;
    rmSync(path.join(folder, name));
    symlinkSync(original.name, path.join(folder, name));
  });
}

/** The browser app that the daemon serves when `features.webUi` is on. */
function webUi(repoRoot) {
  const candidates = [
    path.join(repoRoot, "packages/server", WEB_UI),
    path.join(repoRoot, "packages/app/dist"),
  ];
  const found = candidates.find((folder) => existsSync(path.join(folder, "index.html")));
  assert.ok(found, "The daemon's web app is not built; run npm run build:daemon-web-ui");
  return found;
}

export function stageDaemonPackages(repoRoot, out, target) {
  const lock = JSON.parse(readFileSync(path.join(repoRoot, "package-lock.json"), "utf8"));
  for (const location of productionPackages(lock, target)) {
    const from = path.join(repoRoot, location);
    const to = path.join(out, packagedLocation(lock, location));
    assert.ok(existsSync(from), `${location} is not installed; run npm ci`);
    const { name } = JSON.parse(readFileSync(path.join(from, "package.json"), "utf8"));
    if (location.startsWith("packages/") && !location.includes("/node_modules/")) {
      assert.ok(
        existsSync(path.join(from, "dist")),
        `${name} is not built; run npm run build:server`,
      );
      copyOwnPackage(from, to, name, target);
    } else {
      copyTree(from, to, (inside) => isShipped(name, inside, target));
    }
    linkEqualLibraries(to);
  }
  const server = path.join(out, "node_modules/@getpaseo/server");
  // The daemon compiles plugins from their sources, so these stay as they are.
  copyTree(
    path.join(repoRoot, "packages/server", BUILTIN_PLUGINS),
    path.join(server, BUILTIN_PLUGINS),
    () => true,
  );
  copyTree(webUi(repoRoot), path.join(server, WEB_UI), (inside) => !inside.endsWith(".map"));
}

/**
 * The official Node build of the version in the release configuration, checked by its signature. Its
 * local symbols, a fifth of the file, only name frames of Node's own crashes. The licence is where
 * Node's archive has it, two folders above the program.
 */
export function stageNode(node, { version, teamId }, out) {
  const requirement = `=anchor apple generic and certificate leaf[subject.OU] = "${teamId}"`;
  execFileSync("codesign", ["--verify", "--strict", "-R", requirement, node], { stdio: "inherit" });
  const found = execFileSync(node, ["--version"], { encoding: "utf8" }).trim();
  assert.equal(found, `v${version}`, `${node} is Node ${found}, not the version to release`);
  const packaged = path.join(out, "bin/node");
  mkdirSync(path.dirname(packaged), { recursive: true });
  copyFileSync(node, packaged);
  chmodSync(packaged, 0o755);
  execFileSync("strip", ["-x", packaged], { stdio: "ignore" });
  copyFileSync(path.resolve(realpathSync(node), "../../LICENSE"), path.join(out, "LICENSE"));
}
