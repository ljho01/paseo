import { openTerminalCard } from "../fixture-terminal.mjs";

const SURFACE = "terminal-surface";

/** Opens find, which takes the keyboard, and types into it. */
async function find(ui, query, steps) {
  await ui.press("Meta+f");
  for (const key of query) await ui.press(key);
  for (let step = 0; step < steps; step += 1) await ui.press("Enter");
}

/** A scene on a terminal of its own, which is gone afterwards. */
function terminalScene(state, name, card, run = async () => {}) {
  let terminal;
  return {
    name,
    run: async (ui) => {
      terminal = await openTerminalCard(state, card);
      await ui.click(terminal.tab);
      await ui.wait(1_500);
      // The keyboard goes to the terminal, so that its cursor is the focused one.
      await ui.click(SURFACE);
      await run(ui);
    },
    leave: () => terminal.close(),
  };
}

export default (state) => [
  terminalScene(state, "terminal", "card"),
  terminalScene(state, "terminal-find", "card", (ui) => find(ui, "needle", 1)),
  terminalScene(state, "terminal-find-scrollback", "scrollback", (ui) => find(ui, "needle", 3)),
  terminalScene(state, "terminal-scrolled", "scrollback", async (ui) => {
    for (let turn = 0; turn < 3; turn += 1) await ui.scroll(SURFACE, 0, -40);
    await ui.hover(SURFACE);
  }),
  terminalScene(state, "terminal-images", "images", async (ui) => {
    await ui.press("Enter");
    await ui.wait(1_500);
  }),
];
