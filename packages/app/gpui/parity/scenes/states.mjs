import { agentTab, workspaceRow } from "../scenes.mjs";

/** How the controls of the shell and of the settings look hovered, pressed, focused and selected. */
export default (state) => {
  const chat = (ui) => ui.click(agentTab(state, "Refactor the parser"));
  const settings = (section) => async (ui) => {
    await ui.click("sidebar-settings");
    await ui.click(section);
  };
  const close = (ui) => ui.press("Escape");
  const hovered = (name, open, testID, leave) => ({
    name: `${name}-hovered`,
    run: async (ui) => {
      await open(ui);
      await ui.hover(testID);
    },
    keepsPointer: true,
    leave,
  });
  const pressed = (name, open, testID, leave) => ({
    name: `${name}-pressed`,
    run: async (ui) => {
      await open(ui);
      await ui.hold(testID);
    },
    keepsPointer: true,
    leave: async (ui) => {
      await ui.release();
      await leave?.(ui);
    },
  });
  /** What Tab reaches in `count` steps after a click on `testID`. */
  const focused = (name, open, testID, count, leave) => ({
    name: `${name}-focused`,
    run: async (ui) => {
      await open(ui);
      if (testID) await ui.click(testID);
      for (let step = 0; step < count; step += 1) await ui.press("Tab");
    },
    leave,
  });
  const general = settings("settings-section-general");
  const notifications = settings("settings-section-notifications");
  const providers = settings("settings-host-section-providers");
  const devices = settings("settings-host-section-devices");
  return [
    hovered("new-workspace", chat, "sidebar-global-new-workspace"),
    hovered("footer-button", chat, "sidebar-archived"),
    hovered("usage-row", chat, "sidebar-usage"),
    hovered("header-menu", chat, "workspace-header-menu-trigger"),
    hovered("commit-button", chat, "changes-primary-cta"),
    hovered("new-tab", chat, "workspace-new-tab-button"),
    hovered("attach-button", chat, "message-input-attach-button"),
    hovered("mode-control", chat, "mode-control"),
    hovered("settings-section", general, "settings-section-hosts", close),
    hovered("switch", notifications, "notifications-master-switch", close),
    hovered("settings-row", providers, "provider-row-mock", close),
    hovered("settings-button", devices, "devices-pair-button", close),
    pressed("search-button", chat, "sidebar-search"),
    pressed("usage-row", chat, "sidebar-usage"),
    pressed("header-menu", chat, "workspace-header-menu-trigger"),
    pressed("commit-button", chat, "changes-primary-cta"),
    pressed("model-selector", chat, "combined-model-selector"),
    pressed("attach-button", chat, "message-input-attach-button"),
    pressed("settings-section", general, "settings-section-hosts", close),
    pressed("settings-row", providers, "provider-row-mock", close),
    pressed("settings-button", devices, "devices-pair-button", close),
    focused("settings-section", general, "settings-section-hosts", 1, close),
    focused("switch", notifications, "page-title", 1, close),
    focused("settings-button", devices, "page-title", 1, close),
    {
      name: "command-center-selected",
      run: async (ui) => {
        await chat(ui);
        await ui.press("Meta+k");
        await ui.press("ArrowDown");
        await ui.press("ArrowDown");
      },
      leave: close,
    },
    {
      name: "menu-item-selected",
      run: async (ui) => {
        await chat(ui);
        await ui.rightClick(workspaceRow(state));
        await ui.press("ArrowDown");
        await ui.press("ArrowDown");
      },
      leave: close,
    },
  ];
};
