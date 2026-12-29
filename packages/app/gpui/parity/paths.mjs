import { readFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const repoRoot = fileURLToPath(new URL("../../../..", import.meta.url));
/** Captures and fixture state. Set PARITY_ROOT to work with a second fixture daemon. */
export const parityRoot = process.env.PARITY_ROOT ?? path.join(repoRoot, ".artifacts/gpui/parity");

/** What daemon.mjs seeded. Refuses a home that is not a parity folder's. */
export async function readState() {
  const state = JSON.parse(await readFile(path.join(parityRoot, "state.json"), "utf8"));
  if (!state.paseoHome.includes("/.artifacts/gpui/parity")) {
    throw new Error(`Unexpected home ${state.paseoHome}`);
  }
  return state;
}

/** The caller's environment without its Paseo settings, plus `extra`. */
export function cleanEnvironment(extra) {
  const entries = Object.entries(process.env).filter(
    ([key]) => !key.startsWith("PASEO_") && key !== "ELECTRON_RUN_AS_NODE",
  );
  return { ...Object.fromEntries(entries), ...extra };
}
