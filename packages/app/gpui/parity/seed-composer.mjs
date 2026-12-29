// Adds what the composer scenes need to a fixture: agents whose turn runs for half an hour, one of
// them with waiting messages, and files to drop on the composer. Run it again when a turn has ended.
//
//   node packages/app/gpui/parity/seed-composer.mjs
import { randomUUID } from "node:crypto";
import { mkdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import sharp from "sharp";
import { parityRoot, readState, repoRoot } from "./paths.mjs";
import { DROP_FOLDER, QUEUE_AGENT, RUNNING_AGENT } from "./scenes/composer.mjs";

const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
const { DaemonClient } = await import(
  pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
);
const { version } = createRequire(import.meta.url)("../../package.json");

const drop = path.join(parityRoot, DROP_FOLDER);
await mkdir(drop, { recursive: true });
await sharp({ create: { width: 320, height: 200, channels: 3, background: "#3b82f6" } })
  .png()
  .toFile(path.join(drop, "blue.png"));
await writeFile(path.join(drop, "notes.txt"), "Some notes.\n");

const state = await readState();
const client = new DaemonClient({
  url: `ws://${state.endpoint}/ws`,
  clientId: `parity-${randomUUID()}`,
  clientType: "cli",
  appVersion: version,
  webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
});
await client.connect();
// Tabs of earlier runs would push the new ones out of the strip, where the GPUI driver cannot click.
const seeded = new Set([RUNNING_AGENT, QUEUE_AGENT]);
const earlier = state.agents.filter(({ title }) => seeded.has(title));
await Promise.all(earlier.map(({ id }) => client.archiveAgent(id)));
const startTurn = (title) =>
  client.createAgent({
    provider: "mock",
    cwd: state.cwd,
    workspaceId: state.workspaceId,
    title,
    modeId: "load-test",
    model: "thirty-minute-stream",
    initialPrompt: "Keep working.",
  });
const running = await startTurn(RUNNING_AGENT);
const queueing = await startTurn(QUEUE_AGENT);
for (const message of [
  "Then run the tests",
  `And write a summary ${"that goes on and on, ".repeat(12)}until the end.`,
]) {
  await client.sendAgentMessage(queueing.id, message, { activeTurnBehavior: "queue" });
}
await client.close();
const agents = state.agents.filter(({ title }) => !seeded.has(title));
agents.push({ id: running.id, title: RUNNING_AGENT }, { id: queueing.id, title: QUEUE_AGENT });
await writeFile(
  path.join(parityRoot, "state.json"),
  `${JSON.stringify({ ...state, agents }, null, 2)}\n`,
);
