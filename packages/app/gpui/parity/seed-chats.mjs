// Adds long chats to a parity daemon, for scenes that need more history than the
// default fixture has. The daemon keeps running; state.json gains the new agents.
//
//   PARITY_ROOT=<root> node packages/app/gpui/parity/seed-chats.mjs [chat ...]
import { randomUUID } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { parityRoot, readState, repoRoot } from "./paths.mjs";

// `ws` next to this file is React Native's 6.x; the client needs the current one.
const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
const { DaemonClient } = await import(
  pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
);

const FAST = "e2e-fast-stream";
const TOPICS = ["scroll anchor", "token parser", "retry policy", "파서 정리", "cache eviction"];
const prompt = (index) =>
  `Prompt ${index + 1}: look at the ${TOPICS[index % TOPICS.length]} and tell me what you find.`;

const CHATS = {
  // A few screens of history, and enough prompts for a full outline rail.
  long: { title: "Long conversation", model: FAST, turns: 24, prompt },
  // Several thousand timeline rows.
  huge: { title: "Thousands of rows", model: "ten-second-stream", turns: 90, prompt },
  // Many prompts, for the capped outline rail and its list.
  prompts: { title: "Many prompts", model: FAST, turns: 160, prompt },
};

const state = await readState();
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

// The chats are seeded at the same time, so each write waits for the one before.
let written = Promise.resolve();
function addToState(agent) {
  const before = written;
  const write = async () => {
    await before;
    const current = await readState();
    current.agents.push(agent);
    await writeFile(path.join(parityRoot, "state.json"), `${JSON.stringify(current, null, 2)}\n`);
  };
  written = write();
  return written;
}

async function seed({ title, model, turns, prompt: promptFor }) {
  const agent = await client.createAgent({
    provider: "mock",
    cwd: state.cwd,
    workspaceId: state.workspaceId,
    title,
    modeId: "load-test",
    model,
    initialPrompt: promptFor(0),
  });
  await addToState({ id: agent.id, title });
  await client.waitForFinish(agent.id, 60_000);
  for (let index = 1; index < turns; index += 1) {
    await client.sendAgentMessage(agent.id, promptFor(index));
    await client.waitForFinish(agent.id, 60_000);
  }
  console.log(`${title}: ${turns} turns`);
}

const names = process.argv.slice(2);
const chosen = names.length ? names : Object.keys(CHATS);
for (const name of chosen) if (!CHATS[name]) throw new Error(`No chat called ${name}`);
await Promise.all(chosen.map((name) => seed(CHATS[name])));
await client.close();
