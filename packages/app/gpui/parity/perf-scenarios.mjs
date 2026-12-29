// What perf.mjs measures, on a daemon with perf-fixture.mjs.
import { readdir } from "node:fs/promises";
import path from "node:path";
import { PNG } from "pngjs";
import { sleep, WINDOW_WIDTH } from "./perf-clients.mjs";
import { connect, readPerfFixture } from "./perf-fixture.mjs";
import { readState } from "./paths.mjs";
import { workspaceRow } from "./scenes.mjs";

const state = await readState();
const fixture = await readPerfFixture();
export const daemon = await connect(state);

const chatTab = (id) => `workspace-tab-agent_${id}`;
const deckRow = (deck) => `sidebar-workspace-row-${state.serverId}:${deck.workspaceId}`;

/**
 * Agents that live as long as `work`, which gets their tabs. They are in a workspace with
 * few chats, because a tab outside of the strip cannot be clicked.
 */
async function withAgents(
  { count = 1, model = "e2e-fast-stream", prompt, workspace: { workspaceId } },
  work,
) {
  const agents = await Promise.all(
    Array.from({ length: count }, (_, index) =>
      daemon.createAgent({
        provider: "mock",
        cwd: state.cwd,
        workspaceId,
        title: `Measured ${index + 1}`,
        modeId: "load-test",
        model,
        initialPrompt: prompt,
      }),
    ),
  );
  try {
    return await work(agents.map(({ id }) => chatTab(id)));
  } finally {
    await Promise.all(agents.map(({ id }) => daemon.archiveAgent(id)));
  }
}

async function open(client, testID, settleMs = 2_500) {
  await client.click(testID);
  await sleep(settleMs);
}

/** Over the chat, away from the tabs and rows, which show a card under the pointer. */
const rest = (client) => client.moveTo({ x: 700, y: 400 });

/** The first workspace. The sidebar folds away all rows after the first few, so it unfolds them. */
async function openWorkspace(client, settleMs) {
  const more = await client.find("sidebar-project-show-more-", { exact: false });
  await open(client, more.id, 500);
  await open(client, workspaceRow(state), settleMs);
}

/** Opens a file of `code`. The tree shows the folders first, `.git` too, each list by name. */
async function openFile(client, name, settleMs = 4_000) {
  const byName = (a, b) => a.localeCompare(b);
  const entries = await readdir(state.cwd, { withFileTypes: true });
  const folders = entries.filter((entry) => entry.isDirectory()).map((entry) => entry.name);
  const folder = folders.toSorted(byName).indexOf("code");
  const files = (await readdir(path.join(state.cwd, "code"))).toSorted(byName);
  if (!(await client.boxes("workspace-tab-files")).length) {
    await open(client, "workspace-explorer-toggle", 500);
  }
  await open(client, "workspace-tab-files", 500);
  if (!(await client.hasText(name))) await open(client, `file-explorer-row-${folder}`, 700);
  await open(client, `file-explorer-row-${folder + 1 + files.indexOf(name)}`, settleMs);
}

/** Only while a file is in front: closing the tab of a chat archives its agent. */
async function closeFiles(client) {
  while ((await client.boxes("file-source-editor")).length) {
    await client.press("Meta+w");
    await sleep(700);
  }
}

/** How many points of the editor's lower half have a colour that is no grey. */
async function colouredPoints(client) {
  const { x, y, width, height } = await client.find("file-source-editor");
  const image = PNG.sync.read(await client.screenshot());
  const scale = image.width / WINDOW_WIDTH;
  let points = 0;
  for (let row = (y + height / 2) * scale; row < (y + height) * scale; row += 2) {
    for (let column = x * scale; column < (x + width) * scale; column += 1) {
      const at = (Math.floor(row) * image.width + Math.floor(column)) * 4;
      const [red, green, blue] = image.data.subarray(at, at + 3);
      if (Math.max(red, green, blue) - Math.min(red, green, blue) > 60) points += 1;
    }
  }
  return points;
}

/** What the client costs a second while `ms` pass. */
async function perSecond(client, ms) {
  const cost = await client.measure(() => sleep(ms));
  return {
    unit: "a second",
    mega: cost.mega / cost.seconds,
    cpuMs: cost.cpuMs / cost.seconds,
    energyMj: cost.energyMj / cost.seconds,
    wakeups: cost.wakeups / cost.seconds,
  };
}

/** What each of `steps` costs, without what the client does anyway in that time. */
async function perStep(client, steps, gapMs, step) {
  const idle = await perSecond(client, 3_000);
  const cost = await client.measure(async () => {
    for (let index = 0; index < steps; index += 1) {
      await step(index);
      await sleep(gapMs);
    }
  });
  return {
    unit: "each",
    mega: (cost.mega - idle.mega * cost.seconds) / steps,
    cpuMs: (cost.cpuMs - idle.cpuMs * cost.seconds) / steps,
  };
}

async function memory(client) {
  const { bytes } = await client.usage();
  return { unit: "in all", megabytes: bytes / 1024 / 1024 };
}

const TERMINAL_OUTPUT = `
  let line = 0;
  setInterval(() => {
    let output = "";
    for (const end = line + 40; line < end; line += 1) {
      output += "\\x1b[3" + (line % 8) + "m" + line + "\\x1b[0m src/file-" + (line % 97) + ".ts ok\\r\\n";
    }
    process.stdout.write(output);
  }, 20);
`;

/** Each gets a client that was just started, and says what its rows cost. */
export const SCENARIOS = {
  /** Between two workspaces that are both loaded. */
  switch: async (client) => {
    await openWorkspace(client);
    const decks = fixture.workspaces.slice(0, 2).map(deckRow);
    for (const deck of [...decks, ...decks]) await open(client, deck);
    const points = await Promise.all(decks.map(client.pointOf));
    const cost = await perStep(client, 20, 700, (i) => client.clickAt(points[i % 2]));
    // A press beside the row costs next to nothing, and would count as a fast switch.
    for (const [index, deck] of fixture.workspaces.slice(0, 2).entries()) {
      await client.clickAt(points[index]);
      await client.find(`workspace-deck-entry-${state.serverId}:${deck.workspaceId}`);
    }
    return { switch: cost };
  },

  /** The first look at a workspace: eight of them, one after the other. */
  visit: async (client) => {
    await openWorkspace(client);
    const decks = fixture.workspaces.slice(0, 8);
    const points = await Promise.all(decks.map((deck) => client.pointOf(deckRow(deck))));
    const cost = await perStep(client, decks.length, 2_000, (i) => client.clickAt(points[i]));
    await client.find(chatTab(decks.at(-1).agentIds[0]));
    return { "first visit": cost };
  },

  /** A reply that arrives in bursts, in the open chat. */
  stream: async (client) => {
    const [workspace] = fixture.workspaces;
    await openWorkspace(client);
    await open(client, deckRow(workspace));
    return withAgents({ workspace, model: "bursty-stream", prompt: "Go" }, async ([tab]) => {
      await open(client, tab, 2_000);
      await rest(client);
      await sleep(2_000);
      return { stream: await perSecond(client, 20_000) };
    });
  },

  /** Two such replies in chats that were open before, behind one where nothing happens. */
  hidden: async (client) => {
    const [workspace] = fixture.workspaces;
    const quiet = chatTab(workspace.agentIds[0]);
    await openWorkspace(client);
    await open(client, deckRow(workspace));
    const agents = { workspace, count: 2, model: "bursty-stream", prompt: "Go" };
    return withAgents(agents, async (tabs) => {
      for (const tab of [...tabs, quiet]) await open(client, tab, 3_000);
      await rest(client);
      await sleep(1_000);
      return { "stream, two hidden": await perSecond(client, 20_000) };
    });
  },

  /** A chat with thousands of rows, from the tab next to it. */
  reopen: async (client) => {
    await openWorkspace(client);
    await open(client, deckRow(fixture.long));
    const tabs = fixture.long.agentIds.map(chatTab);
    for (const tab of [...tabs, ...tabs]) await open(client, tab);
    const points = await Promise.all(tabs.map(client.pointOf));
    return { reopen: await perStep(client, 20, 700, (i) => client.clickAt(points[i % 2])) };
  },

  /** The wheel over that chat, in which rows come and go. */
  scroll: async (client) => {
    await openWorkspace(client);
    await open(client, deckRow(fixture.long));
    await open(client, chatTab(fixture.long.agentIds[0]), 3_000);
    const scroll = await client.scroller("agent-chat-scroll");
    const up = await perStep(client, 80, 50, () => scroll(-240));
    await sleep(800);
    return { "scroll up": up, "scroll down": await perStep(client, 60, 50, () => scroll(240)) };
  },

  /** A key in the prompt below that chat. */
  prompt: async (client) => {
    await openWorkspace(client);
    await open(client, deckRow(fixture.long));
    await open(client, chatTab(fixture.long.agentIds[0]));
    const { x, y } = await client.find("message-input-root");
    await client.clickAt({ x: x + 60, y: y + 22 });
    await sleep(400);
    const cost = await perStep(client, 60, 60, () => client.press("x"));
    await client.press("Meta+a");
    await client.press("Backspace");
    return { "type a prompt": cost };
  },

  /** 2,000 coloured lines a second, in front and then behind a chat. */
  terminal: async (client) => {
    const [workspace] = fixture.workspaces;
    await openWorkspace(client);
    await open(client, deckRow(workspace));
    const { terminal } = await daemon.createTerminal(state.cwd, "Measured", undefined, {
      command: process.execPath,
      args: ["-e", TERMINAL_OUTPUT],
      workspaceId: workspace.workspaceId,
    });
    try {
      await open(client, `workspace-tab-terminal_${terminal.id}`, 3_000);
      await rest(client);
      const shown = await perSecond(client, 10_000);
      await open(client, chatTab(workspace.agentIds[0]));
      await rest(client);
      await sleep(1_000);
      return { terminal: shown, "terminal, hidden": await perSecond(client, 10_000) };
    } finally {
      await daemon.killTerminal(terminal.id);
    }
  },

  /** From the jump to the end of a long file until its last lines have their colours. */
  colours: async (client) => {
    await openWorkspace(client);
    await openFile(client, "app.tsx");
    await openFile(client, "hundred-thousand.ts", 1_500);
    const { x, y } = await client.find("file-source-editor");
    await client.clickAt({ x: x + 200, y: y + 26 });
    const start = performance.now();
    await client.press("Meta+ArrowDown");
    do {
      await sleep(40);
      if (performance.now() - start > 20_000) throw new Error("The end has no colours");
    } while ((await colouredPoints(client)) < 50);
    const milliseconds = performance.now() - start;
    await closeFiles(client);
    return { "colours at the end": { unit: "in all", milliseconds } };
  },

  /** A key in the file editor. What is typed is not saved. */
  type: async (client) => {
    const rows = {};
    await openWorkspace(client);
    for (const name of ["app.tsx", "ten-thousand.ts", "hundred-thousand.ts"]) {
      await openFile(client, name);
      const { x, y } = await client.find("file-source-editor");
      await client.clickAt({ x: x + 200, y: y + 26 });
      await sleep(3_000);
      rows[`type in ${name}`] = await perStep(client, 60, 60, () => client.press("x"));
      await client.press("Meta+z");
      await sleep(500);
      await closeFiles(client);
    }
    return rows;
  },

  /** Nothing to do, and then an agent at work in another workspace. */
  idle: async (client) => {
    await openWorkspace(client);
    const [opened, other] = fixture.workspaces;
    await open(client, deckRow(opened), 1_000);
    await rest(client);
    // Electron tidies up once in its first half minute, which is more work than all of the rest.
    await sleep(45_000);
    const idle = await perSecond(client, 20_000);
    const prompt = "Hold a running shell tool call for 60000ms";
    return withAgents({ prompt, workspace: other }, async () => {
      await sleep(5_000);
      return { idle, "idle, agent at work": await perSecond(client, 20_000) };
    });
  },

  /** After a start, with one workspace, and with twelve of them and the chats of eleven. */
  memory: async (client) => {
    await openWorkspace(client, 8_000);
    const one = await memory(client);
    for (const deck of [fixture.long, ...fixture.workspaces]) {
      await open(client, deckRow(deck));
      for (const id of deck.agentIds) await open(client, chatTab(id), 1_500);
    }
    await sleep(10_000);
    return { "memory, one workspace": one, "memory, twelve workspaces": await memory(client) };
  },

  /** The settings, and the command center as a dialog that is opened a lot. */
  settings: async (client) => {
    await openWorkspace(client);
    const toggle = async (enter, leave) => {
      await enter();
      await sleep(700);
      await leave();
    };
    const settings = () =>
      toggle(
        () => client.click("sidebar-settings"),
        () => client.click("settings-back-to-workspace"),
      );
    const palette = () =>
      toggle(
        () => client.press("Meta+k"),
        () => client.press("Escape"),
      );
    for (const each of [settings, settings, palette, palette]) {
      await each();
      await sleep(1_000);
    }
    return {
      "settings, there and back": await perStep(client, 8, 700, settings),
      "command center": await perStep(client, 8, 700, palette),
    };
  },

  /** From the start of the process until the workspace is there and quiet. */
  start: async (client) => {
    await client.find("sidebar-workspace-row-", { exact: false });
    await sleep(3_000);
    const { instructions, cpuMs } = await client.usage();
    return { start: { unit: "in all", mega: instructions / 1e6, cpuMs } };
  },
};
