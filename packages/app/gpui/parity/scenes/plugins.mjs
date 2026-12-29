import { agentTab } from "../scenes.mjs";

/**
 * What plugins add to the app. Only for a fixture that `seed-plugins.mjs` has seen, which has the
 * plugin in `../plugins/everywhere` and the examples.
 */
export default (state) => {
  if (!state.plugins) return [];
  const escape = (ui) => ui.press("Escape");
  const closeTab = (ui) => ui.press("Meta+w");
  // By position: the page of a plugin covers the page before it, which has the same button.
  const backToWorkspace = (ui) => ui.click("settings-back-to-workspace", { x: 40, y: 14 });
  const run = async (ui, title) => {
    await ui.press("Meta+k");
    await ui.insert(title);
    await ui.wait(500);
    await ui.press("Enter");
    await ui.wait(1_000);
  };
  const kit = (name, work = () => {}, leave) => ({
    name,
    run: async (ui) => {
      await ui.press("Meta+Shift+Y");
      await ui.wait(1_000);
      await work(ui);
    },
    leave,
  });
  const actions = (ui) => ui.scroll("everywhere-kit", 0, 3_000);
  const settings = (name, work = () => {}) => ({
    name,
    run: async (ui) => {
      await ui.click("sidebar-settings");
      await ui.click("settings-host-section-plugins");
      await ui.wait(1_000);
      await work(ui);
    },
    leave: backToWorkspace,
  });
  const page = async (ui) => {
    await ui.type("plugin-search", "everywhere");
    await ui.click("plugin-row-everywhere");
    await ui.wait(1_000);
  };
  return [
    { name: "plugins-workspace", run: () => {} },
    { name: "plugins-card", run: (ui) => ui.click(agentTab(state, "Two code blocks")) },
    kit("plugins-kit"),
    kit("plugins-kit-input", (ui) => ui.type("everywhere-lines", "One\nTwo")),
    kit("plugins-kit-actions", actions),
    kit(
      "plugins-dialog",
      async (ui) => {
        await actions(ui);
        await ui.click("everywhere-modal");
      },
      escape,
    ),
    { name: "plugins-board", run: (ui) => run(ui, "Open the board"), leave: closeTab },
    { name: "plugins-broken", run: (ui) => run(ui, "Open the broken screen") },
    settings("plugins-installed"),
    settings("plugins-page", page),
    settings("plugins-page-secret", async (ui) => {
      await page(ui);
      await ui.scroll("everywhere-settings", 0, 2_000);
    }),
  ];
};
