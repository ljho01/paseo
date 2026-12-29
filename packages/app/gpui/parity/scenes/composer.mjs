import path from "node:path";
import { parityRoot } from "../paths.mjs";
import { agentTab } from "../scenes.mjs";

/** What seed-composer.mjs adds to the fixture. */
export const RUNNING_AGENT = "Long running turn";
export const QUEUE_AGENT = "Waiting messages";
export const DROP_FOLDER = "drop";

const ROOT = "message-input-root";
/** On the first line of the editor. */
const FIRST_LINE = { x: 60, y: 24 };
const PARAGRAPH =
  "Read the parser and the tokenizer, then explain in a few sentences how an unknown character travels from the source string to the error list, and which of the two should own the message. ";

export default (state) => {
  const has = (title) => state.agents.some((agent) => agent.title === title);
  const drop = (name) => path.join(parityRoot, DROP_FOLDER, name);
  const clear = async (ui) => {
    await ui.click(ROOT, FIRST_LINE);
    await ui.press("Meta+a");
    await ui.press("Backspace");
  };
  const composer = (name, act, { title = "Two code blocks", leave = clear } = {}) => ({
    name: `composer-${name}`,
    run: async (ui) => {
      await ui.click(agentTab(state, title));
      await ui.wait(500);
      await act(ui);
    },
    leave,
  });
  const write = async (ui, text) => {
    await ui.click(ROOT, FIRST_LINE);
    await ui.insert(text);
  };
  const newLine = (ui) => ui.press("Shift+Enter");
  const lines = async (ui, count) => {
    await write(ui, "Line 1");
    for (let line = 2; line <= count; line += 1) {
      await newLine(ui);
      await ui.insert(`Line ${line}`);
    }
  };
  // The explorer takes the width; its last tab is saved, so leave it on the first one.
  const narrow = async (ui) => {
    await ui.click("workspace-explorer-toggle");
    await write(ui, PARAGRAPH.trim());
  };
  const scenes = [
    composer("empty", (ui) => ui.click(ROOT, FIRST_LINE)),
    composer("one-line", (ui) => write(ui, "한글과 English가 섞인 한 줄")),
    composer("wrapped", (ui) => write(ui, PARAGRAPH.repeat(2).trim())),
    composer("three-lines", (ui) => lines(ui, 3)),
    composer("empty-last-line", async (ui) => {
      await lines(ui, 3);
      await newLine(ui);
    }),
    composer("many-lines", (ui) => lines(ui, 30)),
    composer("pills", (ui) =>
      write(ui, 'Look at @"src/parser.ts" and @"README.md" then 한글 옆 @"src/lib.rs" done'),
    ),
    composer("selected-pills", async (ui) => {
      await write(ui, 'Look at @"src/parser.ts" and @"README.md" now');
      await ui.press("Meta+a");
    }),
    composer("commands", async (ui) => {
      await ui.click(ROOT, FIRST_LINE);
      await ui.insert("/");
      await ui.wait(1_000);
    }),
    composer("files", async (ui) => {
      await ui.click(ROOT, FIRST_LINE);
      await ui.insert("Read @src");
      await ui.wait(1_500);
    }),
    composer("attach-menu", (ui) => ui.click("message-input-attach-button"), {
      leave: (ui) => ui.press("Escape"),
    }),
    composer("narrow", narrow, {
      leave: async (ui) => {
        await clear(ui);
        await ui.click("workspace-explorer-toggle");
      },
    }),
    {
      name: "composer-new-workspace",
      run: async (ui) => {
        await ui.click("sidebar-global-new-workspace");
        await ui.wait(1_000);
      },
    },
  ];
  if (!has(RUNNING_AGENT) || !has(QUEUE_AGENT)) {
    console.warn("No composer attachment, queue or running scenes: run seed-composer.mjs first.");
    return scenes;
  }
  const running = { title: RUNNING_AGENT };
  // The close glyph at the end of each pill.
  const removeAttachments = async (ui) => {
    await ui.press("Meta+a");
    await ui.press("Backspace");
    await ui.click("composer-file-attachment-pill", { x: 128, y: 14 });
    await ui.click("composer-image-attachment-pill", { x: 130, y: 14 });
  };
  return [
    ...scenes,
    composer(
      "attachments",
      async (ui) => {
        await ui.dropFiles(ROOT, [drop("blue.png"), drop("notes.txt")]);
        await ui.insert("What is in these?");
      },
      { leave: removeAttachments },
    ),
    composer("running", (ui) => ui.click(ROOT, FIRST_LINE), running),
    composer("running-text", (ui) => write(ui, "And one more thing"), running),
    composer("queue", (ui) => ui.click(ROOT, FIRST_LINE), { title: QUEUE_AGENT }),
  ];
};
