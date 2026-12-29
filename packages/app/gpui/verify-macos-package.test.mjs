import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createPublicKey, generateKeyPairSync, verify } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import {
  renderLinuxLauncher,
  resolveConfiguredAppIcon,
  stageLinuxDesktopAssets,
  verifyAsciiBundle,
  verifyLinuxDesktopAssets,
} from "../../../scripts/gpui.mjs";
import { isShipped, packagedLocation, productionPackages } from "./packaging/daemon-payload.mjs";
import { bundledPackageFolders, renderLicenses } from "./packaging/licenses.mjs";
import { macosInfoPlist, writeInfoPlist } from "./packaging/macos-app.mjs";
import {
  loadReleaseConfig,
  parseReleaseConfig,
  releaseConfigFile,
} from "./packaging/release-config.mjs";
import { feedFileName, rawPublicKey, signFeed, updateManifest } from "./packaging/update-feed.mjs";
import {
  DEFAULT_CANONICAL_ICNS_PATH,
  DEFAULT_CLI_ICON_PNG_PATH,
  findNeedlessFiles,
  findOutsideLinks,
  readBundleInfoPlist,
  verifyMacosAppIcon,
  verifyMacosMicrophoneAccess,
  verifyReleaseIdentity,
} from "./verify-macos-package.mjs";

const gpuiDir = fileURLToPath(new URL(".", import.meta.url));
const repoRoot = path.resolve(gpuiDir, "../../..");

function buildIcnsWithChunk(type, payload) {
  const chunk = Buffer.alloc(8 + payload.length);
  chunk.write(type, 0, "latin1");
  chunk.writeUInt32BE(chunk.length, 4);
  payload.copy(chunk, 8);

  const header = Buffer.alloc(8);
  header.write("icns", 0, "latin1");
  header.writeUInt32BE(8 + chunk.length, 4);
  return Buffer.concat([header, chunk]);
}

function createFakeMacosApp(
  parentDir,
  {
    bundleName = "Paseo GPUI.app",
    iconFileName = "icon@2x.icns",
    plistIconFile = iconFileName,
    icnsBytes = readFileSync(DEFAULT_CANONICAL_ICNS_PATH),
    iconName = null,
    assetsCarBytes = null,
  } = {},
) {
  const appPath = path.join(parentDir, bundleName);
  const contentsDir = path.join(appPath, "Contents");
  const resourcesDir = path.join(contentsDir, "Resources");
  mkdirSync(resourcesDir, { recursive: true });

  const info = {
    CFBundleExecutable: "react-native-gpui-paseo-gpui",
    CFBundleIdentifier: "sh.paseo.gpui",
    LSMinimumSystemVersion: "15.0",
    ...(plistIconFile !== null ? { CFBundleIconFile: plistIconFile } : {}),
    ...(iconName !== null ? { CFBundleIconName: iconName } : {}),
  };

  const plistEntries = [
    "  <key>CFBundleExecutable</key>",
    "  <string>react-native-gpui-paseo-gpui</string>",
    "  <key>CFBundleIdentifier</key>",
    "  <string>sh.paseo.gpui</string>",
    "  <key>LSMinimumSystemVersion</key>",
    "  <string>15.0</string>",
  ];
  if (plistIconFile !== null) {
    plistEntries.push(`  <key>CFBundleIconFile</key>`, `  <string>${plistIconFile}</string>`);
  }
  if (iconName !== null) {
    plistEntries.push(`  <key>CFBundleIconName</key>`, `  <string>${iconName}</string>`);
  }
  writeFileSync(
    path.join(contentsDir, "Info.plist"),
    [
      '<?xml version="1.0" encoding="UTF-8"?>',
      '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">',
      '<plist version="1.0">',
      "<dict>",
      ...plistEntries,
      "</dict>",
      "</plist>",
      "",
    ].join("\n"),
  );

  if (iconFileName !== null && icnsBytes !== null) {
    writeFileSync(path.join(resourcesDir, iconFileName), icnsBytes);
  }
  if (assetsCarBytes !== null) {
    writeFileSync(path.join(resourcesDir, "Assets.car"), assetsCarBytes);
  }
  return { appPath, info };
}

// The CLI's own loader, so these tests read desktop.json the way packaging does.
// Entitlement plists here are flat `<key>` / `<true/>` pairs; comments do not grant anything.
function parseBooleanEntitlements(xml) {
  const entitlements = {};
  const uncommented = xml.replace(/<!--[\s\S]*?-->/g, "");
  for (const [, key, value] of uncommented.matchAll(/<key>([^<]+)<\/key>\s*<(true|false)\s*\/>/g)) {
    entitlements[key] = value === "true";
  }
  return entitlements;
}

async function loadGpuiDesktopConfig(platform) {
  const cliConfigModule = path.join(
    gpuiDir,
    "node_modules/@react-native-gpui/cli/src/desktop-config.js",
  );
  assert.ok(
    existsSync(cliConfigModule),
    `Missing ${cliConfigModule}; run npm run gpui:install before running GPUI packaging tests`,
  );
  const { loadDesktopConfig } = await import(pathToFileURL(cliConfigModule).href);
  return loadDesktopConfig(gpuiDir, platform);
}

test("GPUI desktop config resolves canonical Paseo icons on macOS and Linux via CLI loader", async () => {
  const macConfig = await loadGpuiDesktopConfig("darwin");
  const linuxConfig = await loadGpuiDesktopConfig("linux");
  assert.equal(
    path.resolve(gpuiDir, "desktop", macConfig.icon),
    path.join(repoRoot, "packages/desktop/assets/icon.icns"),
  );
  assert.equal(
    path.resolve(gpuiDir, "desktop", linuxConfig.icon),
    path.join(repoRoot, "packages/desktop/assets/icon.png"),
  );

  assert.equal(
    await resolveConfiguredAppIcon(gpuiDir, "darwin"),
    path.join(repoRoot, "packages/desktop/assets/icon.icns"),
  );
  assert.equal(
    await resolveConfiguredAppIcon(gpuiDir, "linux"),
    path.join(repoRoot, "packages/desktop/assets/icon.png"),
  );

  // Missing configured icon files must surface an error rather than falling back silently.
  const brokenProject = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-bad-icon-"));
  try {
    mkdirSync(path.join(brokenProject, "desktop"), { recursive: true });
    symlinkSync(path.join(gpuiDir, "node_modules"), path.join(brokenProject, "node_modules"));
    writeFileSync(path.join(brokenProject, "app.json"), '{"name":"Paseo"}\n');
    writeFileSync(path.join(brokenProject, "package.json"), '{"name":"paseo-gpui"}\n');
    writeFileSync(
      path.join(brokenProject, "desktop/desktop.json"),
      JSON.stringify({ identifier: "sh.paseo.gpui", icon: "missing-icon.png" }),
    );
    await assert.rejects(() => resolveConfiguredAppIcon(brokenProject, "linux"), /does not exist/);
  } finally {
    rmSync(brokenProject, { recursive: true, force: true });
  }
});

test("GPUI macOS config declares microphone access for the packaged app", async () => {
  const macConfig = await loadGpuiDesktopConfig("darwin");
  assert.match(macConfig.bundle.macos.infoPlist.NSMicrophoneUsageDescription, /\S/);

  // Developer ID signing (nightly) uses the first plist; the ad-hoc DMG uses the second.
  for (const name of ["entitlements.mac.plist", "entitlements.mac.adhoc.plist"]) {
    const entitlements = parseBooleanEntitlements(
      readFileSync(path.join(gpuiDir, "desktop", name), "utf8"),
    );
    assert.equal(
      entitlements["com.apple.security.device.audio-input"],
      true,
      `${name} must grant the audio-input entitlement`,
    );
  }
});

test("verifyMacosMicrophoneAccess requires the usage description and the audio-input entitlement", () => {
  const entitlements = { "com.apple.security.device.audio-input": true };
  const info = { NSMicrophoneUsageDescription: "Paseo uses the microphone to dictate." };
  verifyMacosMicrophoneAccess(info, entitlements);

  assert.throws(
    () => verifyMacosMicrophoneAccess({}, entitlements),
    /NSMicrophoneUsageDescription/,
  );
  assert.throws(
    () => verifyMacosMicrophoneAccess({ NSMicrophoneUsageDescription: "  " }, entitlements),
    /NSMicrophoneUsageDescription/,
  );
  assert.throws(() => verifyMacosMicrophoneAccess(info, {}), /audio-input/);
  assert.throws(
    () => verifyMacosMicrophoneAccess(info, { "com.apple.security.device.audio-input": false }),
    /audio-input/,
  );
});

test("The Info.plist follows desktop.json and the release configuration", async () => {
  const release = { ...loadReleaseConfig(releaseConfigFile), productName: "Paseo Test" };
  const desktop = await loadGpuiDesktopConfig("darwin");
  const info = macosInfoPlist({ release, desktop, version: "1.2.3" });
  assert.equal(info.CFBundleName, "Paseo Test");
  assert.equal(info.CFBundleExecutable, "Paseo Test");
  assert.equal(info.CFBundleIdentifier, release.identifier);
  assert.equal(info.CFBundleShortVersionString, "1.2.3");
  assert.deepEqual(info.CFBundleURLTypes[0].CFBundleURLSchemes, ["paseo"]);
  assert.match(info.NSMicrophoneUsageDescription, /\S/);
  // Pages of the browser may use plain HTTP, which a dev server on a LAN does. The app may not.
  assert.deepEqual(info.NSAppTransportSecurity, { NSAllowsArbitraryLoadsInWebContent: true });

  verifyReleaseIdentity(info, release);
  assert.throws(
    () => verifyReleaseIdentity({ ...info, CFBundleIdentifier: "com.example" }, release),
    /another bundle ID/,
  );
  assert.throws(
    () => verifyReleaseIdentity({ ...info, CFBundleShortVersionString: undefined }, release),
    /no version/,
  );
});

test("writeInfoPlist writes a property list", { skip: process.platform !== "darwin" }, () => {
  const app = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-mac-info-plist-"));
  try {
    mkdirSync(path.join(app, "Contents"));
    const info = { CFBundleName: "Paseo & Co", NSHighResolutionCapable: true };
    writeInfoPlist(app, info);
    assert.match(readFileSync(path.join(app, "Contents/Info.plist"), "utf8"), /^<\?xml/);
    assert.deepEqual(readBundleInfoPlist(app), info);
  } finally {
    rmSync(app, { recursive: true, force: true });
  }
});

test("Node may compile code and load the daemon's native modules, and nothing else", () => {
  const file = path.join(gpuiDir, "desktop/entitlements.mac.node.plist");
  assert.deepEqual(parseBooleanEntitlements(readFileSync(file, "utf8")), {
    "com.apple.security.cs.allow-jit": true,
    "com.apple.security.cs.disable-library-validation": true,
  });
});

test("The release configuration in the repository signs ad hoc and checks no feed", () => {
  const release = loadReleaseConfig(releaseConfigFile);
  assert.equal(release.signing.identity, "-");
  assert.equal(release.updates.feedUrl, null);
  assert.deepEqual(release.updates.publicKeys, []);
});

test("parseReleaseConfig refuses a feed that anybody could answer", () => {
  const release = loadReleaseConfig(releaseConfigFile);
  const publicKeys = [Buffer.alloc(32).toString("base64")];
  const withUpdates = (updates) => () =>
    parseReleaseConfig({ ...release, updates: { ...release.updates, ...updates } });
  withUpdates({ feedUrl: "https://example.com/feed", publicKeys })();
  withUpdates({ feedUrl: "http://127.0.0.1:8080", publicKeys })();
  assert.throws(withUpdates({ feedUrl: "http://example.com", publicKeys }), /https/);
  assert.throws(withUpdates({ feedUrl: "https://example.com" }), /needs updates\.publicKeys/);
  assert.throws(withUpdates({ publicKeys: ["c2hvcnQ="] }), /Ed25519/);
  assert.throws(withUpdates({ channels: { stable: "a/b", nightly: "nightly" } }), /stable/);
});

test("signFeed signs the manifest that the app reads, with a key that it knows", () => {
  const folder = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-feed-"));
  try {
    const pem = () =>
      generateKeyPairSync("ed25519").privateKey.export({ type: "pkcs8", format: "pem" });
    const key = pem();
    const config = loadReleaseConfig(releaseConfigFile);
    const release = {
      ...config,
      updates: { ...config.updates, publicKeys: [rawPublicKey(key)] },
    };
    const archive = path.join(folder, "Paseo 1.2.3.zip");
    writeFileSync(archive, "archive");
    const manifest = updateManifest({
      release,
      channel: "nightly",
      version: "1.2.3",
      archive,
      minimumSystemVersion: "15.0",
    });
    assert.equal(manifest.url, "Paseo%201.2.3.zip");
    assert.equal(manifest.size, 7);
    assert.equal(feedFileName(release, "nightly", "arm64"), "nightly-macos-arm64.json");

    const feed = JSON.parse(signFeed(manifest, key, release));
    assert.deepEqual(JSON.parse(feed.manifest), manifest);
    const signature = Buffer.from(feed.signatures[0], "base64");
    assert.ok(verify(null, Buffer.from(feed.manifest), createPublicKey(key), signature));
    assert.throws(() => signFeed(manifest, pem(), release), /not one of updates\.publicKeys/);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});

test("The daemon ships with the packages it uses at run time on this kind of Mac", () => {
  const lock = {
    packages: {
      "packages/server": {
        name: "@getpaseo/server",
        dependencies: { ws: "1", "@getpaseo/protocol": "*" },
        devDependencies: { vitest: "1" },
        optionalDependencies: { "native-mac": "1", "native-linux": "1", "not-installed": "1" },
      },
      "packages/cli": { name: "@getpaseo/cli", dependencies: { ws: "2" } },
      "packages/protocol": { name: "@getpaseo/protocol", dependencies: { zod: "1" } },
      "node_modules/@getpaseo/protocol": { link: true, resolved: "packages/protocol" },
      "node_modules/@anthropic-ai/claude-agent-sdk-darwin-arm64": {},
      "node_modules/ws": { dependencies: { shared: "1" } },
      "packages/server/node_modules/ws": {
        dependencies: { shared: "1" },
        peerDependencies: { "optional-peer": "1", "needed-peer": "1" },
        peerDependenciesMeta: { "optional-peer": { optional: true } },
      },
      "node_modules/shared": {
        optionalDependencies: { "@anthropic-ai/claude-agent-sdk-darwin-arm64": "1" },
      },
      "node_modules/needed-peer": {},
      "node_modules/optional-peer": {},
      "node_modules/zod": {},
      "node_modules/vitest": {},
      "node_modules/native-mac": { os: ["darwin"], cpu: ["arm64"] },
      "node_modules/native-linux": { os: ["linux"] },
    },
  };
  const mac = { platform: "darwin", arch: "arm64" };
  assert.deepEqual(productionPackages(lock, mac), [
    "node_modules/native-mac",
    "node_modules/needed-peer",
    "node_modules/shared",
    "node_modules/ws",
    "node_modules/zod",
    "packages/cli",
    "packages/protocol",
    "packages/server",
    "packages/server/node_modules/ws",
  ]);
  assert.equal(
    packagedLocation(lock, "packages/server/node_modules/ws"),
    "node_modules/@getpaseo/server/node_modules/ws",
  );
  assert.equal(packagedLocation(lock, "node_modules/ws"), "node_modules/ws");

  delete lock.packages["node_modules/zod"];
  assert.throws(() => productionPackages(lock, mac), /packages\/protocol needs zod/);
});

test("isShipped leaves out what only a developer or another system uses", () => {
  const mac = { platform: "darwin", arch: "arm64" };
  const shipped = (name, file) => isShipped(name, file, mac);
  for (const file of ["package.json", "dist/index.js", "LICENSE", "dist/data/tests/list.json"]) {
    assert.ok(shipped("some-package", file), file);
  }
  for (const file of [
    "README.md",
    "dist/index.js.map",
    "dist/index.d.ts",
    "src/index.ts",
    "dist/index.test.js",
    "test/index.js",
    "node_modules/other/index.js",
  ]) {
    assert.ok(!shipped("some-package", file), file);
  }
  assert.ok(shipped("node-pty", "prebuilds/darwin-arm64/pty.node"));
  assert.ok(!shipped("node-pty", "prebuilds/win32-x64/pty.node"));
});

test("findNeedlessFiles finds files of developers and of other systems", () => {
  const needless = [
    "/a/dist/index.js.map",
    "/a/dist/index.d.mts",
    "/a/dist/index.spec.js",
    "/a/prebuilds/linux-x64/a.node",
    "/a/lib/a.so",
  ];
  const needed = [
    "/a/dist/index.js",
    "/a/prebuilds/darwin-arm64/a.node",
    "/server/builtin-plugins/a/types.d.ts",
  ];
  assert.deepEqual(findNeedlessFiles([...needed, ...needless]), needless);
});

test("findOutsideLinks finds libraries that only the computer of the build has", () => {
  const shipped = new Set(["libv8.dylib"]);
  const links = {
    libraries: [
      "@rpath/libv8.dylib",
      "/usr/lib/libc++.1.dylib",
      "/System/Library/Frameworks/AppKit.framework/AppKit",
    ],
    folders: ["@executable_path/../Frameworks"],
  };
  assert.deepEqual(findOutsideLinks(links, shipped), []);
  assert.deepEqual(
    findOutsideLinks(
      {
        libraries: ["@rpath/libhermesvm.dylib", "/opt/homebrew/lib/libssl.dylib"],
        folders: ["/Users/builder/target/release"],
      },
      shipped,
    ),
    ["@rpath/libhermesvm.dylib", "/opt/homebrew/lib/libssl.dylib", "/Users/builder/target/release"],
  );
});

test("The licences name each package of the bundle once", () => {
  assert.deepEqual(
    bundledPackageFolders([
      "/node_modules/react/index.js",
      "/node_modules/react/cjs/react.js",
      "/packages/app/node_modules/@scope/name/index.js",
      "/packages/app/src/index.ts",
    ]),
    ["/node_modules/react", "/packages/app/node_modules/@scope/name"],
  );
  const text = renderLicenses([
    { name: "b 1.0.0", license: "MIT", texts: ["The MIT text"] },
    { name: "a 1.0.0", license: "MIT", texts: ["The MIT text"] },
    { name: "c 1.0.0", license: "ISC", texts: [] },
  ]);
  assert.equal(text.split("The MIT text").length, 2);
  assert.match(text, /a 1\.0\.0 \(MIT\)\nb 1\.0\.0 \(MIT\)\n\nThe MIT text/);
  assert.match(text, /without its text:\n\nc 1\.0\.0 \(ISC\)/);
});

test("verifyMacosAppIcon accepts canonical Paseo .icns (with and without Assets.car)", () => {
  const tempDir = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-mac-icon-ok-"));
  try {
    const legacy = createFakeMacosApp(tempDir, { bundleName: "Legacy.app" });
    const legacyResult = verifyMacosAppIcon(legacy.appPath, { info: legacy.info });
    assert.equal(legacyResult.hasAssetsCar, false);

    // Standalone verification must still work from a clean checkout before gpui:install.
    verifyMacosAppIcon(legacy.appPath, {
      info: legacy.info,
      defaultIconPngPath: path.join(tempDir, "missing-cli-default-icon.png"),
    });

    const stemOnly = createFakeMacosApp(tempDir, {
      bundleName: "StemOnly.app",
      iconFileName: "icon@2x.icns",
      plistIconFile: "icon@2x",
    });
    verifyMacosAppIcon(stemOnly.appPath, { info: stemOnly.info });

    const glass = createFakeMacosApp(tempDir, {
      bundleName: "Glass.app",
      iconName: "Icon",
      assetsCarBytes: JSON.stringify([{ Name: "Icon", AssetType: "Icon Image" }]),
    });
    const glassResult = verifyMacosAppIcon(glass.appPath, {
      info: glass.info,
      requireAssetCatalog: true,
      inspectAssetCatalog: (carPath) => JSON.parse(readFileSync(carPath, "utf8")),
    });
    assert.equal(glassResult.hasAssetsCar, true);

    if (process.platform === "darwin") {
      const parsedFromPlutil = readBundleInfoPlist(glass.appPath);
      assert.equal(parsedFromPlutil.CFBundleIconName, "Icon");
      assert.equal(parsedFromPlutil.CFBundleIconFile, "icon@2x.icns");
    }
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
});

test("verifyMacosAppIcon rejects missing icons, mismatched icons, wrong catalog names, and default-icon fallback", () => {
  assert.ok(
    existsSync(DEFAULT_CLI_ICON_PNG_PATH),
    `Missing ${DEFAULT_CLI_ICON_PNG_PATH}; run npm run gpui:install before running GPUI packaging tests`,
  );
  const tempDir = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-mac-icon-bad-"));
  try {
    const missingKey = createFakeMacosApp(tempDir, {
      bundleName: "MissingKey.app",
      plistIconFile: null,
    });
    assert.throws(
      () => verifyMacosAppIcon(missingKey.appPath, { info: missingKey.info }),
      /CFBundleIconFile/,
    );

    const missingFile = createFakeMacosApp(tempDir, {
      bundleName: "MissingFile.app",
      icnsBytes: null,
    });
    assert.throws(
      () => verifyMacosAppIcon(missingFile.appPath, { info: missingFile.info }),
      /missing CFBundleIconFile/,
    );

    const defaultIcns = buildIcnsWithChunk("ic10", readFileSync(DEFAULT_CLI_ICON_PNG_PATH));
    const fallback = createFakeMacosApp(tempDir, {
      bundleName: "Fallback.app",
      icnsBytes: defaultIcns,
    });
    assert.throws(
      () => verifyMacosAppIcon(fallback.appPath, { info: fallback.info }),
      /default-icon\.png/,
    );

    const wrongIcns = createFakeMacosApp(tempDir, {
      bundleName: "WrongIcon.app",
      icnsBytes: buildIcnsWithChunk("ic10", Buffer.from("not-paseo-icon")),
    });
    assert.throws(
      () => verifyMacosAppIcon(wrongIcns.appPath, { info: wrongIcns.info }),
      /does not match canonical/,
    );

    const danglingCatalogName = createFakeMacosApp(tempDir, {
      bundleName: "DanglingName.app",
      iconName: "Icon",
    });
    assert.throws(
      () => verifyMacosAppIcon(danglingCatalogName.appPath, { info: danglingCatalogName.info }),
      /Assets\.car is missing/,
    );

    const missingCatalogName = createFakeMacosApp(tempDir, {
      bundleName: "MissingName.app",
      assetsCarBytes: JSON.stringify([{ Name: "Icon" }]),
    });
    assert.throws(
      () => verifyMacosAppIcon(missingCatalogName.appPath, { info: missingCatalogName.info }),
      /missing CFBundleIconName/,
    );

    const wrongCatalogName = createFakeMacosApp(tempDir, {
      bundleName: "WrongCatalogName.app",
      iconName: "WrongIcon",
      assetsCarBytes: JSON.stringify([{ Name: "Icon", AssetType: "Icon Image" }]),
    });
    assert.throws(
      () =>
        verifyMacosAppIcon(wrongCatalogName.appPath, {
          info: wrongCatalogName.info,
          requireAssetCatalog: true,
          inspectAssetCatalog: (carPath) => JSON.parse(readFileSync(carPath, "utf8")),
        }),
      /does not contain CFBundleIconName "WrongIcon"/,
    );

    const noCatalog = createFakeMacosApp(tempDir, { bundleName: "NoCatalog.app" });
    assert.throws(
      () =>
        verifyMacosAppIcon(noCatalog.appPath, {
          info: noCatalog.info,
          requireAssetCatalog: true,
        }),
      /Asset Catalog/,
    );
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
});

test("stageLinuxDesktopAssets, verifyLinuxDesktopAssets, and symlinked Linux launcher work as installed", () => {
  const tempDir = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-linux-icon-"));
  try {
    const pkgDir = path.join(tempDir, "paseo-gpui-linux-x64");
    const binaryName = "react-native-gpui-paseo-gpui";
    const binDir = path.join(pkgDir, "bin");
    const resourceDir = path.join(pkgDir, "lib", binaryName);
    mkdirSync(binDir, { recursive: true });
    mkdirSync(resourceDir, { recursive: true });

    stageLinuxDesktopAssets(pkgDir, resourceDir, repoRoot);
    verifyLinuxDesktopAssets(pkgDir, binaryName, repoRoot);

    // Simulate extracting the archive and symlinking ~/.local/bin/paseo-gpui -> <pkg>/paseo-gpui.
    writeFileSync(path.join(binDir, "paseo-gpui"), renderLinuxLauncher(binaryName), {
      mode: 0o755,
    });
    symlinkSync("bin/paseo-gpui", path.join(pkgDir, "paseo-gpui"));
    writeFileSync(path.join(binDir, binaryName), '#!/bin/sh\nprintf "launched:%s\\n" "$*"\n', {
      mode: 0o755,
    });

    const pathBinDir = path.join(tempDir, "local-bin");
    mkdirSync(pathBinDir, { recursive: true });
    symlinkSync(path.join(pkgDir, "paseo-gpui"), path.join(pathBinDir, "paseo-gpui"));

    const output = execFileSync("paseo-gpui", ["--probe-arg"], {
      encoding: "utf8",
      env: { ...process.env, PATH: `${pathBinDir}:${process.env.PATH}` },
    });
    assert.equal(output.trim(), "launched:--probe-arg");

    writeFileSync(
      path.join(pkgDir, "share/icons/hicolor/512x512/apps/sh.paseo.gpui.png"),
      Buffer.from("corrupted"),
    );
    assert.throws(() => verifyLinuxDesktopAssets(pkgDir, binaryName, repoRoot), /does not match/);
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
});

test("verifyAsciiBundle accepts pure-ASCII bundles and rejects non-ASCII bytes with offset and snippet", () => {
  const tempDir = mkdtempSync(path.join(os.tmpdir(), "paseo-gpui-ascii-bundle-"));
  try {
    const asciiBundle = path.join(tempDir, "ascii.bundle");
    writeFileSync(asciiBundle, "const re = /(?:\\uC785\\uB2C8\\uB2E4|\\uC774\\uB2E4)/;\n");
    verifyAsciiBundle(asciiBundle);

    const utf8Bundle = path.join(tempDir, "utf8.bundle");
    writeFileSync(utf8Bundle, "const re = /(?:입니다|이다)/;\n");
    const expectedOffset = Buffer.from("const re = /(?:").length;
    assert.throws(
      () => verifyAsciiBundle(utf8Bundle),
      (error) => {
        assert.match(error.message, /pure ASCII/);
        assert.match(error.message, new RegExp(`offset ${expectedOffset}\\b`));
        assert.match(error.message, /0xEC/);
        assert.match(error.message, /입니다/);
        return true;
      },
    );

    assert.throws(
      () => verifyAsciiBundle(path.join(tempDir, "missing.bundle")),
      /Missing GPUI JS bundle/,
    );
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
});
