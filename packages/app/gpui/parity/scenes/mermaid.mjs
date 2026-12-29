// Messages with a diagram of every type. Only a daemon started with --mermaid has them.
import { agentTab } from "../scenes.mjs";

const PREFIX = "Mermaid ";
const FAR = 10_000;
/** About as wide as a tab is. The strip does not hold every tab, and GPUI clicks only what shows. */
const tabWidth = ({ title }) => Math.min(47 + 6.4 * title.length, 164);
const TABS = "workspace-tabs-scroll";
const CHAT = "agent-chat-scroll";
const CANVAS = "mermaid-viewport-canvas";
const VIEWER = "mermaid-fullscreen-viewport-canvas";
const EXPLORER = "workspace-explorer-toggle";
/** `docs` in the file tree, under `.git`. Its only file has every diagram. */
const DOCS_ROW = 1;
/** Where in a diagram's box the pointer zooms. */
const POINT = { x: 200, y: 120 };

/** Drawing takes a moment, the first time also to load Mermaid. */
const DRAWN = 2_500;

export default (state) => {
  const titles = state.agents.map(({ title }) => title).filter((title) => title.startsWith(PREFIX));
  if (titles.length === 0) return [];

  const open = (topic) => async (ui) => {
    const title = PREFIX + topic;
    const index = state.agents.findIndex((agent) => agent.title === title);
    const before = state.agents.slice(0, index).reduce((sum, agent) => sum + tabWidth(agent), 0);
    await ui.scroll(TABS, -FAR, 0);
    await ui.scroll(TABS, Math.max(0, Math.round(before) - 200), 0);
    await ui.click(agentTab(state, title));
    await ui.wait(DRAWN);
    await ui.scroll(CHAT, 0, FAR);
  };
  const closeViewer = (ui) => ui.press("Escape");
  const inViewer = (topic) => ({
    name: `mermaid-fullscreen-${topic}`,
    run: async (ui) => {
      await open(topic)(ui);
      await ui.hover(CANVAS, POINT);
      await ui.click("mermaid-fullscreen");
      await ui.wait(DRAWN);
      await ui.hover(VIEWER, { x: 20, y: 400 });
    },
    keepsPointer: true,
    leave: closeViewer,
  });

  return [
    ...titles.map((title) => {
      const topic = title.slice(PREFIX.length);
      return { name: `mermaid-${topic}`, run: open(topic) };
    }),
    {
      name: "mermaid-toolbar",
      keepsPointer: true,
      run: async (ui) => {
        await open("class")(ui);
        await ui.hover(CANVAS, POINT);
      },
    },
    {
      name: "mermaid-zoomed",
      keepsPointer: true,
      run: async (ui) => {
        await open("class")(ui);
        await ui.hover(CANVAS, POINT);
        for (let step = 0; step < 4; step += 1) await ui.click("zoomable-viewport-zoom-in");
        await ui.drag(CANVAS, POINT, { x: POINT.x + 90, y: POINT.y + 40 });
        await ui.wait(500);
      },
      leave: async (ui) => {
        await ui.click("zoomable-viewport-reset");
      },
    },
    ...["flowchart", "gantt", "c4"].map(inViewer),
    {
      name: "mermaid-file",
      run: async (ui) => {
        await ui.click(EXPLORER);
        await ui.click("workspace-tab-files");
        await ui.click(`file-explorer-row-${DOCS_ROW}`);
        await ui.click(`file-explorer-row-${DOCS_ROW + 1}`);
        await ui.wait(4 * DRAWN);
      },
      leave: async (ui) => {
        await ui.click(`file-explorer-row-${DOCS_ROW}`);
        await ui.click(EXPLORER);
      },
    },
  ];
};
