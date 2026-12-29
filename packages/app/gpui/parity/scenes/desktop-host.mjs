import { workspaceRow } from "../scenes.mjs";

const escape = (ui) => ui.press("Escape");
const SECTIONS = [
  "general",
  "hosts",
  "appearance",
  "sidebar",
  "chat",
  "shortcuts",
  "notifications",
  "about",
];
const HOST_SECTIONS = [
  "providers",
  "agent-profiles",
  "tools",
  "projects",
  "workspaces",
  "voice",
  "usage",
  "terminals",
  "plugins",
  "devices",
  "mcp-server",
  "daemon",
];

export default (state) => {
  const page = (name, testID, dy = 0) => ({
    name,
    run: async (ui) => {
      await ui.click("sidebar-settings");
      await ui.click(testID);
      if (dy) await ui.scroll("settings-detail-scroll-body", 0, dy);
    },
    leave: (ui) => ui.click("settings-back-to-workspace"),
  });
  const workspaceMenu = {
    name: "sidebar-workspace-context-menu",
    run: (ui) => ui.rightClick(workspaceRow(state)),
    leave: escape,
  };
  return [
    ...SECTIONS.map((id) => page(`settings-${id}`, `settings-section-${id}`)),
    page("settings-general-end", "settings-section-general", 5000),
    page("settings-chat-end", "settings-section-chat", 5000),
    page("settings-about-end", "settings-section-about", 5000),
    ...HOST_SECTIONS.map((id) => page(`settings-host-${id}`, `settings-host-section-${id}`)),
    {
      name: "open-in-editor-menu",
      run: (ui) => ui.click("workspace-open-in-editor-caret"),
      leave: escape,
    },
    workspaceMenu,
    {
      name: "file-context-menu",
      run: async (ui) => {
        await ui.click("workspace-explorer-toggle");
        await ui.click("workspace-tab-files");
        await ui.rightClick("file-explorer-row-0");
      },
      leave: async (ui) => {
        await escape(ui);
        // The explorer opens on its last tab, also in the scenes that follow.
        await ui.click("workspace-tab-changes_tree");
        await ui.click("workspace-explorer-toggle");
      },
    },
  ];
};
