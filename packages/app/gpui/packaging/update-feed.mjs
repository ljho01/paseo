// Makes the update feed: for each channel one file with the manifest of its newest release and a
// signature of it. `desktop/src/services/updates` reads it.
//
// The private key is an Ed25519 key in PEM that only the publisher has. To make one, and the public
// key for `publicKeys` in the release configuration:
//
//   openssl genpkey -algorithm ed25519 -out update-key.pem
//   openssl pkey -in update-key.pem -pubout -outform DER | tail -c 32 | base64
import assert from "node:assert/strict";
import { createHash, createPrivateKey, createPublicKey, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import path from "node:path";

/** The part of a public key that is not the same in all of them. */
export function rawPublicKey(privateKey) {
  const der = createPublicKey(privateKey).export({ type: "spki", format: "der" });
  return der.subarray(-32).toString("base64");
}

export function feedFileName(release, channel, arch) {
  return `${release.updates.channels[channel]}-macos-${arch}.json`;
}

/** The manifest of an archive, whose address is its name when it is next to the feed. */
export function updateManifest({
  release,
  channel,
  version,
  archive,
  url = encodeURIComponent(path.basename(archive)),
  notes,
  date = new Date().toISOString(),
  rolloutHours,
  minimumSystemVersion,
}) {
  const bytes = readFileSync(archive);
  return {
    identifier: release.identifier,
    channel,
    version,
    url,
    size: bytes.length,
    sha512: createHash("sha512").update(bytes).digest("base64"),
    releaseDate: date,
    ...(notes ? { releaseNotes: notes } : {}),
    ...(rolloutHours === undefined ? {} : { rolloutHours }),
    minimumSystemVersion,
  };
}

/** The text of the feed. The key has to be one that the released apps know. */
export function signFeed(manifest, privateKeyPem, release) {
  const key = createPrivateKey(privateKeyPem);
  assert.equal(key.asymmetricKeyType, "ed25519", "The update key is not an Ed25519 key");
  assert.ok(
    release.updates.publicKeys.includes(rawPublicKey(key)),
    "The update key is not one of updates.publicKeys, so no app would accept this release",
  );
  const text = JSON.stringify(manifest);
  const signature = sign(null, Buffer.from(text), key).toString("base64");
  return `${JSON.stringify({ manifest: text, signatures: [signature] }, null, 2)}\n`;
}
