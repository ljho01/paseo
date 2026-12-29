// What perf.mjs opens: ten workspaces with two chats of some length each, one with a
// chat of thousands of rows, and the files of seed-editor.mjs. Written once to
// `perf.json`; the daemon keeps it. Takes about 20 minutes, because the chats are
// streamed. Run it against your own daemon, not the shared one.
//
//   PARITY_ROOT=<dir> node packages/app/gpui/parity/perf-fixture.mjs
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { parityRoot, readState, repoRoot } from "./paths.mjs";

// `ws` next to this file is React Native's 6.x; the client needs the current one.
const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
const fixturePath = path.join(parityRoot, "perf.json");

const WORKSPACES = 10;
const TOPICS = ["scroll anchor", "parser cache", "tab strip", "retry policy"];

export async function connect(state) {
  const { DaemonClient } = await import(
    pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
  );
  const { version } = JSON.parse(
    await readFile(path.join(repoRoot, "packages/app/package.json"), "utf8"),
  );
  const client = new DaemonClient({
    url: `ws://${state.endpoint}/ws`,
    clientId: `perf-${randomUUID()}`,
    clientType: "cli",
    appVersion: version,
    webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
  });
  await client.connect();
  return client;
}

/** `{ workspaces, long }`: each of them, and `long`, is `{ workspaceId, agentIds }`. */
export async function readPerfFixture() {
  if (!existsSync(fixturePath)) {
    throw new Error("Run perf-fixture.mjs against this PARITY_ROOT first");
  }
  return JSON.parse(await readFile(fixturePath, "utf8"));
}

async function seedChat(client, { cwd, workspaceId, title, model, turns, prompt }) {
  const agent = await client.createAgent({
    provider: "mock",
    cwd,
    workspaceId,
    title,
    modeId: "load-test",
    model,
    initialPrompt: prompt(1),
  });
  await client.waitForFinish(agent.id, 60_000);
  for (let turn = 2; turn <= turns; turn += 1) {
    await client.sendAgentMessage(agent.id, prompt(turn));
    await client.waitForFinish(agent.id, 60_000);
  }
  return agent.id;
}

async function seedWorkspace(client, cwd, title, chats) {
  const created = await client.createWorkspace({
    source: { kind: "directory", path: cwd },
    title,
  });
  if (!created.workspace) throw new Error(created.error ?? "Workspace was not created");
  const workspaceId = created.workspace.id;
  const agentIds = await Promise.all(
    chats.map((chat) => seedChat(client, { cwd, workspaceId, ...chat })),
  );
  return { workspaceId, agentIds };
}

const chatOf = (deck, letter) => ({
  title: `${deck} chat ${letter}`,
  model: "e2e-fast-stream",
  turns: 40,
  prompt: (turn) => `Prompt ${turn} of ${letter} in ${deck}: look at the ${TOPICS[turn % 4]}.`,
});

const LONG_CHAT = {
  title: "Thousands of rows",
  model: "ten-second-stream",
  turns: 90,
  prompt: (turn) => `Prompt ${turn}: look at the ${TOPICS[turn % 4]} and say what you find.`,
};

async function seed() {
  if (!process.env.PARITY_ROOT)
    throw new Error("Set PARITY_ROOT to your own fixture daemon's root");
  if (existsSync(fixturePath)) throw new Error(`${fixturePath} exists`);
  await import("./seed-editor.mjs");
  const state = await readState();
  const client = await connect(state);
  try {
    const [long, ...workspaces] = await Promise.all([
      seedWorkspace(client, state.cwd, "Long", [LONG_CHAT, chatOf("Long", "B")]),
      ...Array.from({ length: WORKSPACES }, (_, index) => {
        const deck = `Deck ${index + 1}`;
        return seedWorkspace(client, state.cwd, deck, [chatOf(deck, "A"), chatOf(deck, "B")]);
      }),
    ]);
    await writeFile(fixturePath, `${JSON.stringify({ workspaces, long }, null, 2)}\n`);
  } finally {
    await client.close();
  }
}

if (process.argv[1] === import.meta.filename) {
  await seed();
  console.log(`Wrote ${fixturePath}`);
}
