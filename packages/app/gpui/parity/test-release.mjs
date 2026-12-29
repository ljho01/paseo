// Writes a release configuration for the tests of a packaged app: an identity of its own, a feed
// on this computer, and a key pair made for the run. Prints the path of the configuration.
//
//   export PASEO_GPUI_RELEASE_CONFIG=$(node packages/app/gpui/parity/test-release.mjs)
//   node scripts/gpui.mjs package-macos --features test-driver,visual-capture --out <folder>.noindex
//
// `packaged-app.mjs` and `updates.mjs` then drive the app in that folder.
import { generateKeyPairSync } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { isMainModule } from "../../../../scripts/is-main-module.mjs";
import { releaseConfigFile } from "../packaging/release-config.mjs";
import { rawPublicKey } from "../packaging/update-feed.mjs";
import { repoRoot } from "./paths.mjs";

const folder = path.join(repoRoot, ".artifacts/gpui/test-release");
export const testRelease = {
  config: path.join(folder, "release.json"),
  key: path.join(folder, "update-key.pem"),
  feedPort: 46775,
};

function write() {
  mkdirSync(folder, { recursive: true });
  if (!existsSync(testRelease.key)) {
    const { privateKey } = generateKeyPairSync("ed25519");
    writeFileSync(testRelease.key, privateKey.export({ type: "pkcs8", format: "pem" }), {
      mode: 0o600,
    });
  }
  const release = JSON.parse(readFileSync(releaseConfigFile, "utf8"));
  const config = {
    ...release,
    identifier: `${release.identifier}.test`,
    updates: {
      ...release.updates,
      feedUrl: `http://127.0.0.1:${testRelease.feedPort}/feed/`,
      publicKeys: [rawPublicKey(readFileSync(testRelease.key))],
    },
  };
  writeFileSync(testRelease.config, `${JSON.stringify(config, null, 2)}\n`);
}

if (isMainModule(import.meta.url)) {
  write();
  process.stdout.write(`${testRelease.config}\n`);
}
