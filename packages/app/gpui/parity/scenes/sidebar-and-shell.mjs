import { agentTab, workspaceRow } from "../scenes.mjs";

export default (state) => {
  const chat = (ui) => ui.click(agentTab(state, "Refactor the parser"));
  const hovered = (name, testID) => ({
    name,
    run: async (ui) => {
      await chat(ui);
      await ui.hover(testID);
    },
    keepsPointer: true,
  });
  return [
    hovered("sidebar-row-hover", workspaceRow(state)),
    hovered("sidebar-button-hover", "sidebar-search"),
    hovered("tab-hover", agentTab(state, "Two code blocks")),
    hovered("toolbar-hover", "combined-model-selector"),
    {
      name: "focus-ring",
      run: async (ui) => {
        await ui.click("sidebar-display-preferences-menu");
        await ui.press("Escape");
        await ui.press("Tab");
      },
    },
    {
      name: "explorer-files",
      run: async (ui) => {
        await chat(ui);
        await ui.click("workspace-explorer-toggle");
        await ui.click("workspace-tab-files");
      },
      leave: (ui) => ui.click("workspace-explorer-toggle"),
    },
  ];
};
