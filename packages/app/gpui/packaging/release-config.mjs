// Reads `desktop/release.json`: every name, address, identity and key a release carries. The build
// script of the native app reads the same file, and `PASEO_GPUI_RELEASE_CONFIG` names another one
// for both.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";

export const releaseConfigFile = path.resolve(import.meta.dirname, "../desktop/release.json");

const isText = (value) => typeof value === "string" && value.trim() !== "";

/** An address the app may fetch updates from. Plain HTTP is for a feed on this computer only. */
function isFeedUrl(value) {
  if (!isText(value) || !URL.canParse(value)) return false;
  const { protocol, hostname } = new URL(value);
  return protocol === "https:" || (protocol === "http:" && hostname === "127.0.0.1");
}

/** A raw Ed25519 public key. */
const isPublicKey = (value) => isText(value) && Buffer.from(value, "base64").length === 32;

export function parseReleaseConfig(config) {
  const { signing, node, updates } = config;
  assert.match(config.identifier, /^[A-Za-z0-9][A-Za-z0-9.-]*$/, "identifier is not a bundle ID");
  assert.ok(isText(config.productName), "productName is empty");
  assert.match(config.artifactName, /^[\w.-]+$/, "artifactName is not a file name");
  assert.ok(isText(signing.identity), 'signing.identity is empty; "-" signs ad hoc');
  assert.ok(signing.teamId === null || isText(signing.teamId), "signing.teamId is empty");
  assert.match(node.version, /^\d+\.\d+\.\d+$/, "node.version is not a version");
  assert.ok(isText(node.teamId), "node.teamId is empty");
  for (const channel of ["stable", "nightly"]) {
    assert.match(updates.channels[channel], /^[\w-]+$/, `updates.channels.${channel} is no name`);
  }
  assert.ok(updates.publicKeys.every(isPublicKey), "updates.publicKeys are not Ed25519 keys");
  if (updates.feedUrl !== null) {
    assert.ok(isFeedUrl(updates.feedUrl), "updates.feedUrl is not an https address");
    assert.ok(updates.publicKeys.length > 0, "updates.feedUrl needs updates.publicKeys");
  }
  return config;
}

export function releaseConfigPath() {
  return path.resolve(process.env.PASEO_GPUI_RELEASE_CONFIG || releaseConfigFile);
}

export function loadReleaseConfig(file = releaseConfigPath()) {
  return parseReleaseConfig(JSON.parse(readFileSync(file, "utf8")));
}
