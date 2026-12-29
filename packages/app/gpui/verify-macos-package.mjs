import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { verifyAsciiBundle } from "../../../scripts/gpui.mjs";
import { daemonNode, machOFiles } from "./packaging/macos-app.mjs";
import { loadReleaseConfig } from "./packaging/release-config.mjs";

const gpuiDir = fileURLToPath(new URL(".", import.meta.url));
export const DEFAULT_CANONICAL_ICNS_PATH = path.resolve(gpuiDir, "../../desktop/assets/icon.icns");
export const DEFAULT_CLI_ICON_PNG_PATH = path.join(
  gpuiDir,
  "node_modules/@react-native-gpui/cli/assets/default-icon.png",
);

export function readBundleInfoPlist(appPath) {
  const plistPath = path.join(appPath, "Contents", "Info.plist");
  assert.ok(existsSync(plistPath), `Missing Info.plist in bundle: ${plistPath}`);
  return JSON.parse(execFileSync("plutil", ["-convert", "json", "-o", "-", plistPath]));
}

export function readAssetCatalogEntries(assetsCarPath) {
  const output = execFileSync("assetutil", ["--info", assetsCarPath], { encoding: "utf8" });
  const parsed = JSON.parse(output);
  return Array.isArray(parsed) ? parsed : [];
}

export function parseIcnsChunks(buffer) {
  assert.ok(buffer.length >= 8, "Invalid .icns file: shorter than 8-byte header");
  assert.equal(
    buffer.subarray(0, 4).toString("latin1"),
    "icns",
    "Invalid .icns file: missing icns magic header",
  );
  const declaredLength = buffer.readUInt32BE(4);
  assert.equal(
    declaredLength,
    buffer.length,
    `Invalid .icns file: header declares ${declaredLength} bytes, got ${buffer.length}`,
  );
  const chunks = [];
  let offset = 8;
  while (offset < buffer.length) {
    assert.ok(offset + 8 <= buffer.length, `Truncated .icns chunk header at offset ${offset}`);
    const type = buffer.subarray(offset, offset + 4).toString("latin1");
    const length = buffer.readUInt32BE(offset + 4);
    assert.ok(
      length >= 8 && offset + length <= buffer.length,
      `Invalid .icns chunk length for ${type}`,
    );
    chunks.push({ type, data: buffer.subarray(offset + 8, offset + length) });
    offset += length;
  }
  return chunks;
}

function resolveBundleIcnsPath(resourcesDir, iconFileName) {
  const direct = path.join(resourcesDir, iconFileName);
  if (existsSync(direct)) return direct;
  if (!iconFileName.endsWith(".icns")) {
    const withExtension = path.join(resourcesDir, `${iconFileName}.icns`);
    if (existsSync(withExtension)) return withExtension;
  }
  return null;
}

export function verifyMacosAppIcon(
  appPath,
  {
    info = readBundleInfoPlist(appPath),
    canonicalIcnsPath = DEFAULT_CANONICAL_ICNS_PATH,
    defaultIconPngPath = DEFAULT_CLI_ICON_PNG_PATH,
    requireAssetCatalog = false,
    inspectAssetCatalog = readAssetCatalogEntries,
  } = {},
) {
  const resourcesDir = path.join(appPath, "Contents", "Resources");
  assert.ok(
    typeof info.CFBundleIconFile === "string" && info.CFBundleIconFile.trim().length > 0,
    "Info.plist must declare a non-empty CFBundleIconFile",
  );
  const bundledIconPath = resolveBundleIcnsPath(resourcesDir, info.CFBundleIconFile.trim());
  assert.ok(
    bundledIconPath,
    `Packaged macOS app is missing CFBundleIconFile (${info.CFBundleIconFile}) in ${resourcesDir}`,
  );

  const actualIcns = readFileSync(bundledIconPath);
  if (existsSync(defaultIconPngPath)) {
    const chunks = parseIcnsChunks(actualIcns);
    const defaultIconPng = readFileSync(defaultIconPngPath);
    assert.ok(
      !chunks.some((chunk) => chunk.data.equals(defaultIconPng)),
      `Packaged macOS app icon fell back to @react-native-gpui/cli default-icon.png (${bundledIconPath})`,
    );
  }

  assert.ok(existsSync(canonicalIcnsPath), `Missing canonical Paseo .icns: ${canonicalIcnsPath}`);
  const canonicalIcns = readFileSync(canonicalIcnsPath);
  assert.ok(
    actualIcns.equals(canonicalIcns),
    `Packaged macOS app icon (${bundledIconPath}) does not match canonical ${canonicalIcnsPath}`,
  );

  const assetsCarPath = path.join(resourcesDir, "Assets.car");
  const hasAssetsCar = existsSync(assetsCarPath);
  const iconName = typeof info.CFBundleIconName === "string" ? info.CFBundleIconName.trim() : "";
  const hasIconName = iconName.length > 0;
  if (hasIconName) {
    assert.ok(
      hasAssetsCar,
      `Info.plist sets CFBundleIconName=${iconName} but ${assetsCarPath} is missing`,
    );
  }
  if (hasAssetsCar) {
    assert.ok(hasIconName, `${assetsCarPath} exists but Info.plist is missing CFBundleIconName`);
    assert.ok(statSync(assetsCarPath).size > 0, `${assetsCarPath} must not be empty`);
    const catalogEntries = inspectAssetCatalog(assetsCarPath);
    assert.ok(
      catalogEntries.some((entry) => entry && typeof entry === "object" && entry.Name === iconName),
      `Compiled ${assetsCarPath} does not contain CFBundleIconName "${iconName}"`,
    );
  }
  if (requireAssetCatalog) {
    assert.ok(
      hasAssetsCar && hasIconName,
      `Expected compiled Asset Catalog icon (Assets.car + CFBundleIconName) in ${appPath}`,
    );
  }
  return { bundledIconPath, hasAssetsCar };
}

function readExecutableEntitlements(executable) {
  const xml = execFileSync("codesign", ["-d", "--entitlements", "-", "--xml", executable]);
  if (xml.length === 0) return {};
  return JSON.parse(
    execFileSync("plutil", ["-convert", "json", "-o", "-", "--", "-"], { input: xml }),
  );
}

/**
 * Dictation records from the microphone. Without the usage string the system refuses the
 * microphone without asking, and a hardened-runtime app also needs the audio-input entitlement.
 */
export function verifyMacosMicrophoneAccess(info, entitlements) {
  assert.ok(
    typeof info.NSMicrophoneUsageDescription === "string" &&
      info.NSMicrophoneUsageDescription.trim().length > 0,
    "Info.plist must declare a non-empty NSMicrophoneUsageDescription",
  );
  assert.equal(
    entitlements["com.apple.security.device.audio-input"],
    true,
    "The app must be signed with the com.apple.security.device.audio-input entitlement",
  );
}

/** Only the renderer's test driver, which hands the app to any local program, reads this. */
const TEST_DRIVER_MARK = "RN_GPUI_TEST_DRIVER_TOKEN";

export function verifyReleaseIdentity(info, release) {
  assert.equal(info.CFBundleIdentifier, release.identifier, "The app has another bundle ID");
  assert.equal(info.CFBundleName, release.productName, "The app has another name");
  assert.match(
    info.CFBundleShortVersionString ?? "",
    /^\d+\.\d+\.\d+/,
    "The app has no version, which updates compare",
  );
}

/** The libraries that a program or a library loads, and where it looks for them. */
function linkage(file) {
  const output = execFileSync("otool", ["-l", file], { encoding: "utf8", maxBuffer: 1 << 26 });
  const of = (command, field) =>
    [...output.matchAll(new RegExp(`cmd ${command}\\n.*\\n\\s+${field} (.+) \\(offset`, "g"))].map(
      (match) => match[1],
    );
  return { libraries: of("LC_LOAD_DYLIB", "name"), folders: of("LC_RPATH", "path") };
}

/** What the linker finds only on the computer that built the app would be missing on every other. */
export function findOutsideLinks({ libraries, folders }, shipped) {
  const isOfTheSystem = (library) => /^\/(?:System\/Library|usr\/lib)\//.test(library);
  const isShipped = (library) =>
    /^@(?:rpath|loader_path)\//.test(library) && shipped.has(path.basename(library));
  return [
    ...libraries.filter((library) => !isOfTheSystem(library) && !isShipped(library)),
    ...folders.filter((folder) => folder.startsWith("/")),
  ];
}

function verifyBinaries(app) {
  const files = machOFiles(app);
  const shipped = new Set(files.map((file) => path.basename(file)));
  for (const file of files) {
    const name = path.relative(app, file);
    const architectures = execFileSync("lipo", ["-archs", file], { encoding: "utf8" }).trim();
    assert.equal(architectures, "arm64", `${name} is built for ${architectures}`);
    const { libraries, folders } = linkage(file);
    // Libraries of other projects name the folders of their build servers, which exist nowhere else.
    const own = name.startsWith("Contents/MacOS/") || name.startsWith("Contents/Frameworks/");
    const links = { libraries, folders: own ? folders : [] };
    assert.deepEqual(findOutsideLinks(links, shipped), [], `${name} is not self-contained`);
    const signature = spawnSync("codesign", ["-dv", file], { encoding: "utf8" });
    assert.match(
      signature.stderr,
      /flags=[^\n]*\bruntime\b/,
      `${name} has no hardened runtime, which notarization requires`,
    );
  }
  return files;
}

/** Files that only a developer or another system uses, in an app of thousands. */
export function findNeedlessFiles(files) {
  const outside = files.filter((file) => !file.includes("/builtin-plugins/"));
  return outside.filter((file) =>
    /\.(?:map|d\.[cm]?ts|exe|dll|so)$|\.(?:test|spec)\.[cm]?js$|\/prebuilds\/(?!darwin-arm64)[^/]+\/|\/claude-agent-sdk-/.test(
      file,
    ),
  );
}

/** The daemon and the CLI run with nothing but what is in the app. */
function verifyDaemon(app, release) {
  const resources = path.join(app, "Contents/Resources");
  const packages = path.join(resources, "daemon/node_modules/@getpaseo");
  for (const required of [
    path.join(packages, "server/dist/scripts/supervisor-entrypoint.js"),
    path.join(packages, "server/dist/server/web-ui/index.html"),
    path.join(packages, "cli/dist/index.js"),
    path.join(resources, "LICENSE"),
    path.join(resources, "THIRD-PARTY-LICENSES.txt"),
    path.join(resources, "daemon/LICENSE"),
  ]) {
    assert.ok(existsSync(required), `Missing ${path.relative(app, required)}`);
  }
  const plugins = readdirSync(path.join(packages, "server/dist/server/builtin-plugins"));
  assert.ok(plugins.length > 0, "The app has no built-in plugins");

  const entries = readdirSync(resources, { recursive: true, withFileTypes: true });
  const files = entries.map((entry) => path.join(entry.parentPath, entry.name));
  assert.deepEqual(findNeedlessFiles(files), [], "The app carries files that no Mac uses");
  const root = realpathSync(app);
  for (const entry of entries.filter((candidate) => candidate.isSymbolicLink())) {
    const target = realpathSync(path.join(entry.parentPath, entry.name));
    assert.ok(target.startsWith(root), `${entry.name} links out of the app`);
  }

  const node = daemonNode(app);
  const entitlements = readExecutableEntitlements(node);
  for (const name of ["allow-jit", "disable-library-validation"]) {
    assert.equal(entitlements[`com.apple.security.cs.${name}`], true, `Node needs ${name}`);
  }
  const home = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-verify-"));
  try {
    const env = { HOME: home, PASEO_HOME: path.join(home, "paseo"), PATH: "/usr/bin:/bin" };
    const run = (program, ...args) => execFileSync(program, args, { encoding: "utf8", env }).trim();
    assert.equal(run(node, "--version"), `v${release.node.version}`);
    const { version: expected } = JSON.parse(
      readFileSync(path.join(packages, "cli/package.json"), "utf8"),
    );
    assert.equal(run(path.join(resources, "bin/paseo"), "--version"), expected);
    // What the daemon loads from native code, and the compiler of plugins.
    for (const name of ["node-pty", "sherpa-onnx-darwin-arm64", "esbuild", "typescript"]) {
      const load = `require("node:module").createRequire(process.argv[1])(process.argv[2])`;
      run(node, "-e", load, path.join(packages, "server/package.json"), name);
    }
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
}

function version(value) {
  const parts = value.split(".").map(Number);
  return (parts[0] * 256 + (parts[1] ?? 0)) * 256 + (parts[2] ?? 0);
}

export function verifyMacosPackage(appPath, options = {}) {
  assert.equal(process.platform, "darwin", "Run package verification on macOS");
  const release = loadReleaseConfig();
  const app = path.resolve(appPath);
  const contents = path.join(app, "Contents");
  const info = readBundleInfoPlist(app);
  const executable = path.join(contents, "MacOS", info.CFBundleExecutable);
  const libraries = verifyBinaries(app).filter((file) => file !== executable);

  verifyReleaseIdentity(info, release);
  assert.ok(
    !readFileSync(executable).includes(TEST_DRIVER_MARK),
    "The app was built with the test driver",
  );
  verifyDaemon(app, release);
  verifyMacosAppIcon(app, { info, ...options });
  verifyAsciiBundle(path.join(contents, "Resources", "index.bundle"));

  execFileSync("codesign", ["--verify", "--deep", "--strict", app], { stdio: "inherit" });
  const signature = spawnSync("codesign", ["-dvvv", executable], { encoding: "utf8" });
  assert.equal(signature.status, 0, signature.stderr);
  const entitlements = readExecutableEntitlements(executable);
  if (
    signature.stderr.includes("Signature=adhoc") &&
    /flags=[^\n]*\bruntime\b/.test(signature.stderr) &&
    libraries.length > 0
  ) {
    assert.equal(
      entitlements["com.apple.security.cs.disable-library-validation"],
      true,
      "Ad-hoc app cannot satisfy Team ID library validation on a Mac with SIP enabled",
    );
  }

  verifyMacosMicrophoneAccess(info, entitlements);

  assert.ok(info.LSMinimumSystemVersion, "The app must declare its minimum macOS version");
  for (const binary of [executable, ...libraries]) {
    const build = execFileSync("xcrun", ["vtool", "-show-build", binary], { encoding: "utf8" });
    const minima = [...build.matchAll(/\bminos\s+(\d+(?:\.\d+)*)/g)].map((match) => match[1]);
    assert.ok(minima.length > 0, `No macOS deployment target found in ${binary}`);
    for (const minimum of minima) {
      assert.ok(
        version(minimum) <= version(info.LSMinimumSystemVersion),
        `${path.basename(binary)} requires macOS ${minimum}, above the app's ${info.LSMinimumSystemVersion}`,
      );
    }
  }

  console.log(
    `PASS: identity, bundle icon, pure-ASCII JS bundle, daemon and CLI, linked libraries, signatures, ad-hoc library loading policy, microphone access, and macOS deployment targets: ${app}`,
  );
}

const isCli =
  Boolean(process.argv[1]) && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isCli) {
  const args = process.argv.slice(2);
  const requireAssetCatalog = args.includes("--require-asset-catalog");
  const target = args.find((arg) => !arg.startsWith("-"));
  assert.ok(target, "Pass the packaged .app path");
  verifyMacosPackage(target, { requireAssetCatalog });
}
