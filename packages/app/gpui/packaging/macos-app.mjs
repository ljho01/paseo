// Puts the app bundle for macOS together and signs it.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  chmodSync,
  closeSync,
  copyFileSync,
  cpSync,
  mkdirSync,
  openSync,
  readdirSync,
  readSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";

const gpuiDir = path.resolve(import.meta.dirname, "..");
const desktopDir = path.join(gpuiDir, "desktop");

const CATEGORIES = { DeveloperTool: "public.app-category.developer-tools" };

/** The keys of the app's Info.plist. `desktop` is what the CLI loads from `desktop.json`. */
export function macosInfoPlist({ release, desktop, version }) {
  const { bundle, urlSchemes } = desktop;
  const category = CATEGORIES[bundle.category];
  assert.ok(category, `desktop.json bundle.category ${bundle.category} has no macOS category`);
  return {
    CFBundleDevelopmentRegion: "en",
    CFBundleDisplayName: release.productName,
    CFBundleExecutable: release.productName,
    CFBundleIconFile: "icon.icns",
    CFBundleIdentifier: release.identifier,
    CFBundleInfoDictionaryVersion: "6.0",
    CFBundleName: release.productName,
    CFBundlePackageType: "APPL",
    CFBundleShortVersionString: version,
    CFBundleVersion: version,
    CFBundleURLTypes: [
      {
        CFBundleTypeRole: "Editor",
        CFBundleURLName: release.identifier,
        CFBundleURLSchemes: urlSchemes,
      },
    ],
    // The app brings its own translations. This lets macOS use its own in the file dialogs.
    CFBundleAllowMixedLocalizations: true,
    LSApplicationCategoryType: category,
    LSMinimumSystemVersion: bundle.macos.minimumSystemVersion,
    NSHighResolutionCapable: true,
    NSHumanReadableCopyright: bundle.copyright,
    NSPrincipalClass: "NSApplication",
    NSSupportsAutomaticGraphicsSwitching: true,
    ...bundle.macos.infoPlist,
  };
}

const MACH_O_MAGICS = new Set([0xcffaedfe, 0xcafebabe]);

function isMachO(file) {
  const descriptor = openSync(file, "r");
  try {
    const start = Buffer.alloc(4);
    return readSync(descriptor, start, 0, 4, 0) === 4 && MACH_O_MAGICS.has(start.readUInt32BE());
  } finally {
    closeSync(descriptor);
  }
}

/** Every program and library in the app, without the links between them. */
export function machOFiles(app) {
  return readdirSync(app, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name))
    .filter(isMachO)
    .sort();
}

const isAdhoc = (identity) => identity === "-";

export function daemonNode(app) {
  return path.join(app, "Contents/Resources/daemon/bin/node");
}

/**
 * Signs what is in the app before the app, as its signature covers them. Only the two programs that
 * compile code get entitlements.
 */
export function signMacosApp(app, { signing, identifier }) {
  const sign = (file, extra) =>
    execFileSync(
      "codesign",
      [
        "--force",
        "--options",
        "runtime",
        "--sign",
        signing.identity,
        isAdhoc(signing.identity) ? "--timestamp=none" : "--timestamp",
        ...extra,
        file,
      ],
      { stdio: ["ignore", "ignore", "inherit"] },
    );
  const entitlements = (name) => ["--entitlements", path.join(desktopDir, name)];
  const executables = path.join(app, "Contents/MacOS");
  for (const file of machOFiles(app)) {
    if (path.dirname(file) === executables) continue;
    const isNode = file === daemonNode(app);
    sign(file, isNode ? entitlements("entitlements.mac.node.plist") : []);
  }
  // Libraries signed ad hoc have no team in common with the app, which then has to load any.
  const own = isAdhoc(signing.identity) ? "entitlements.mac.adhoc.plist" : "entitlements.mac.plist";
  sign(app, ["--identifier", identifier, ...entitlements(own)]);
}

/** Removes the symbols that only name the app's own functions. The dSYM keeps them. */
function strip(file) {
  execFileSync("strip", ["-S", "-x", file], { stdio: ["ignore", "ignore", "pipe"] });
}

export function writeInfoPlist(app, info) {
  const file = path.join(app, "Contents/Info.plist");
  writeFileSync(file, JSON.stringify(info));
  execFileSync("plutil", ["-convert", "xml1", file], { stdio: "inherit" });
}

/** Everything but the icon catalog and the signature. Returns the path of the app. */
export function assembleMacosApp({
  release,
  desktop,
  version,
  out,
  binary,
  libraries,
  bundle,
  assets,
  license,
  thirdPartyLicenses,
  stageDaemon,
}) {
  const app = path.join(out, `${release.productName}.app`);
  const contents = path.join(app, "Contents");
  const resources = path.join(contents, "Resources");
  const frameworks = path.join(contents, "Frameworks");
  rmSync(app, { recursive: true, force: true });
  for (const folder of [path.join(contents, "MacOS"), frameworks, path.join(resources, "bin")]) {
    mkdirSync(folder, { recursive: true });
  }

  const info = macosInfoPlist({ release, desktop, version });
  writeInfoPlist(app, info);

  const executable = path.join(contents, "MacOS", info.CFBundleExecutable);
  copyFileSync(binary, executable);
  strip(executable);
  for (const library of libraries) {
    const shipped = path.join(frameworks, path.basename(library));
    copyFileSync(library, shipped);
    chmodSync(shipped, 0o755);
    strip(shipped);
  }

  copyFileSync(bundle, path.join(resources, "index.bundle"));
  cpSync(assets, path.join(resources, "assets"), { recursive: true });
  copyFileSync(path.join(desktopDir, desktop.icon), path.join(resources, info.CFBundleIconFile));
  copyFileSync(path.join(desktopDir, "bin/paseo"), path.join(resources, "bin/paseo"));
  chmodSync(path.join(resources, "bin/paseo"), 0o755);
  copyFileSync(license, path.join(resources, "LICENSE"));
  writeFileSync(path.join(resources, "THIRD-PARTY-LICENSES.txt"), thirdPartyLicenses);
  stageDaemon(path.join(resources, "daemon"));
  return app;
}
