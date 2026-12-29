// Terminals the scenes open. They are created through the daemon, because a shell
// started from the app would show a prompt with the time and the path in it.
import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { repoRoot } from "./paths.mjs";

// `ws` next to this file is React Native's 6.x; the client needs the current one.
const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
const CARD = fileURLToPath(new URL("./terminal-card.mjs", import.meta.url));

async function withDaemon(state, work) {
  const { DaemonClient } = await import(
    pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
  );
  const { version } = JSON.parse(
    await readFile(path.join(repoRoot, "packages/app/package.json"), "utf8"),
  );
  const client = new DaemonClient({
    url: `ws://${state.endpoint}/ws`,
    clientId: `parity-${randomUUID()}`,
    clientType: "cli",
    appVersion: version,
    webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
  });
  await client.connect();
  try {
    return await work(client);
  } finally {
    await client.close();
  }
}

/** Starts a terminal that prints `card` of terminal-card.mjs, and returns its tab's testID. */
export async function openTerminalCard(state, card) {
  const created = await withDaemon(state, (client) =>
    client.createTerminal(state.cwd, `Card ${card}`, undefined, {
      command: process.execPath,
      args: [CARD, card],
      workspaceId: state.workspaceId,
    }),
  );
  if (!created.terminal) throw new Error(created.error ?? "Terminal was not created");
  const { id } = created.terminal;
  return {
    tab: `workspace-tab-terminal_${id}`,
    close: () => withDaemon(state, (client) => client.killTerminal(id)),
  };
}
