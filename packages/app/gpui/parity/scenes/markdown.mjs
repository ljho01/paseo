// Messages with every kind of Markdown block. Only a daemon started with
// --markdown has them.
import { readdirSync } from "node:fs";
import path from "node:path";
import { agentTab } from "../scenes.mjs";

const PREFIX = "Markdown ";
const FAR = 10_000;
/** A tab and its gap. The strip does not hold every tab, and GPUI clicks only what shows. */
const TAB_WIDTH = 164;
const TABS = "workspace-tabs-scroll";
const CHAT = "agent-chat-scroll";

/** What the pointer brings up over a message, and where in the chat it has to be for that. */
const HOVERS = {
  text: { name: "link-tooltip", at: { x: 625, y: 210 } },
  code: { name: "code-control", at: { x: 200, y: 208 } },
  quotes: { name: "quote-control", at: { x: 200, y: 228 } },
};

const EXPLORER = "workspace-explorer-toggle";
/** The folder with the messages that are files too. Under `.git`. */
const DOCS_ROW = 1;

/** The rows of the Markdown files in the open `docs` folder, by topic. Folders come first. */
function findFileRows(cwd) {
  const entries = readdirSync(path.join(cwd, "docs"), { withFileTypes: true });
  const folders = entries.filter((entry) => entry.isDirectory()).length;
  return entries
    .filter((entry) => !entry.isDirectory())
    .map(({ name }) => name)
    .sort((a, b) => a.localeCompare(b))
    .map((name, index) => ({ name, row: DOCS_ROW + 1 + folders + index }))
    .flatMap(({ name, row }) => {
      const topic = name.match(/^markdown-(.+)\.md$/)?.[1];
      return topic ? [{ topic, row }] : [];
    });
}

const files = (cwd) =>
  findFileRows(cwd).map(({ topic, row }) => ({
    name: `markdown-file-${topic}`,
    run: async (ui) => {
      await ui.click(EXPLORER);
      await ui.click("workspace-tab-files");
      await ui.click(`file-explorer-row-${DOCS_ROW}`);
      await ui.click(`file-explorer-row-${row}`);
      await ui.wait(1_000);
    },
    leave: async (ui) => {
      await ui.click(`file-explorer-row-${DOCS_ROW}`);
      await ui.click(EXPLORER);
    },
  }));

const messages = (state) =>
  state.agents
    .filter(({ title }) => title.startsWith(PREFIX))
    .flatMap(({ title }) => {
      const topic = title.slice(PREFIX.length);
      const name = `markdown-${topic}`;
      const hover = HOVERS[topic];
      const open = async (ui) => {
        const index = state.agents.findIndex((agent) => agent.title === title);
        await ui.scroll(TABS, -FAR, 0);
        await ui.scroll(TABS, Math.max(0, index - 1) * TAB_WIDTH, 0);
        await ui.click(agentTab(state, title));
      };
      const openAtTop = async (ui) => {
        await open(ui);
        await ui.wait(1_000);
        await ui.scroll(CHAT, 0, -FAR);
      };
      const scenes = [
        { name: `${name}-top`, run: openAtTop },
        {
          name: `${name}-end`,
          run: async (ui) => {
            await open(ui);
            await ui.wait(1_000);
            await ui.scroll(CHAT, 0, FAR);
          },
        },
      ];
      if (hover) {
        scenes.push({
          name: `markdown-${hover.name}`,
          keepsPointer: true,
          run: async (ui) => {
            await openAtTop(ui);
            await ui.hover(CHAT, hover.at);
          },
        });
      }
      return scenes;
    });

export default (state) => {
  const scenes = messages(state);
  return scenes.length > 0 ? [...scenes, ...files(state.cwd)] : scenes;
};
