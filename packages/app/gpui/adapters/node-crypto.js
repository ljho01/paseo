import { Buffer } from "buffer";
import Desktop from "../desktop/src/NativePaseoDesktop";
export function randomBytes(length) {
  return Buffer.from(Desktop.randomBytes(length));
}
/** Hashes one text with SHA-256, which is all that the desktop code asks for. */
export function createHash(algorithm) {
  if (algorithm !== "sha256") throw new Error(`Unsupported hash: ${algorithm}`);
  let text = "";
  const hash = {
    update(part) {
      text += part;
      return hash;
    },
    digest: (encoding) => {
      const hex = Desktop.sha256(text);
      return encoding === "hex" ? hex : Buffer.from(hex, "hex").toString(encoding);
    },
  };
  return hash;
}
