import { agentTab } from "../scenes.mjs";

const escape = (ui) => ui.press("Escape");

export default (state) => {
  const chat = (ui) => ui.click(agentTab(state, "Refactor the parser"));
  const show = (name, title) => ({ name, run: (ui) => ui.click(agentTab(state, title)) });
  return [
    { name: "chat", run: chat },
    show("chat-korean", "한국어 제목이 있는 작업"),
    show("code-blocks", "Two code blocks"),
    show("questions", "Waiting for answers"),
    show("plan", "Plan to approve"),
    show("failed", "Failed turn"),
    {
      name: "model-menu",
      run: async (ui) => {
        await chat(ui);
        await ui.click("combined-model-selector");
      },
      leave: escape,
    },
    {
      name: "mode-menu",
      run: async (ui) => {
        await chat(ui);
        await ui.click("mode-control");
      },
      leave: escape,
    },
    {
      name: "workspace-menu",
      run: (ui) => ui.click("workspace-header-menu-trigger"),
      leave: escape,
    },
    {
      name: "display-menu",
      run: (ui) => ui.click("sidebar-display-preferences-menu"),
      leave: escape,
    },
    { name: "command-center", run: (ui) => ui.click("sidebar-search"), leave: escape },
    {
      name: "explorer",
      run: async (ui) => {
        await chat(ui);
        await ui.click("workspace-explorer-toggle");
      },
      leave: (ui) => ui.click("workspace-explorer-toggle"),
    },
    { name: "new-workspace", run: (ui) => ui.click("sidebar-global-new-workspace") },
    { name: "settings", run: (ui) => ui.click("sidebar-settings"), leave: escape },
  ];
};
