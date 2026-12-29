import { workspaceRow } from "../scenes.mjs";

/** The dialogs of the settings, and those the sidebar and the shell open. */
export default (state) => {
  const steps = async (ui, list) => {
    for (const step of list) {
      if (typeof step === "function") await step(ui);
      else await ui.click(step);
    }
  };
  const close = (ui) => ui.press("Escape");
  const settings = (name, section, ...list) => ({
    name,
    run: async (ui) => {
      await ui.click("sidebar-settings");
      await ui.click(section);
      await steps(ui, list);
    },
    // The first Escape closes the sheet or the menu, the second one the settings.
    leave: async (ui) => {
      await close(ui);
      await close(ui);
    },
  });
  const shell = (name, ...list) => ({ name, run: (ui) => steps(ui, list), leave: close });
  return [
    settings(
      "sheet-direct",
      "settings-section-hosts",
      "client-hosts-add-row",
      "add-host-method-direct",
    ),
    settings(
      "sheet-direct-uri",
      "settings-section-hosts",
      "client-hosts-add-row",
      "add-host-method-direct",
      "direct-mode-uri",
    ),
    settings(
      "sheet-pair-link",
      "settings-section-hosts",
      "client-hosts-add-row",
      "add-host-method-pair-link",
    ),
    settings("page-client-host", "settings-section-hosts", `client-host-row-${state.serverId}`),
    settings(
      "sheet-browser-profile",
      "settings-section-chat",
      (ui) => ui.scroll("settings-detail-scroll-body", 0, 2000),
      "settings-browser-profile-add",
    ),
    settings("sheet-provider", "settings-host-section-providers", "provider-row-claude"),
    settings("sheet-provider-add", "settings-host-section-providers", "provider-list-add"),
    settings(
      "sheet-agent-profile",
      "settings-host-section-agent-profiles",
      "agent-profiles-add-button",
    ),
    settings(
      "sheet-system-prompt",
      "settings-host-section-tools",
      "host-page-append-system-prompt-edit",
    ),
    settings("page-mcp-tools", "settings-host-section-tools", "host-page-tools-row-toggle"),
    settings(
      "sheet-metadata-instructions",
      "settings-host-section-workspaces",
      "metadata-generation-instructions-row",
    ),
    settings("menu-metadata-mode", "settings-host-section-workspaces", "metadata-generation-mode"),
    settings("sheet-voice-provider", "settings-host-section-voice", "voice-site-dictation.stt"),
    settings("menu-usage-options", "settings-host-section-usage", "usage-options-menu"),
    settings(
      "sheet-terminal-profile",
      "settings-host-section-terminals",
      "terminal-profiles-add-button",
    ),
    settings(
      "sheet-terminal-profile-edit",
      "settings-host-section-terminals",
      "terminal-profile-edit-claude",
    ),
    settings("menu-plugin-gallery", "settings-host-section-plugins", "plugin-gallery-menu"),
    settings("sheet-pair-device", "settings-host-section-devices", "devices-pair-button"),
    settings("sheet-daemon-password", "settings-host-section-devices", "devices-password-row"),
    settings("sheet-access-control", "settings-host-section-devices", "devices-access-control-row"),
    settings("sheet-mcp-token", "settings-host-section-mcp-server", "mcp-server-create-token"),
    settings(
      "sheet-mcp-public-url",
      "settings-host-section-mcp-server",
      "mcp-server-public-url-add",
    ),
    settings("menu-host-picker", "settings-section-general", "settings-host-picker"),
    shell("menu-help", "sidebar-help"),
    shell("sheet-shortcuts", "sidebar-help", "sidebar-help-shortcuts"),
    shell("sheet-diagnostics", "sidebar-help", "sidebar-help-diagnostics"),
    shell("sheet-usage", "sidebar-usage"),
    shell("menu-hosts", "sidebar-hosts-trigger"),
    shell("sheet-add-project", "sidebar-add-project"),
    shell(
      "sheet-rename-workspace",
      (ui) => ui.rightClick(workspaceRow(state)),
      `sidebar-workspace-menu-rename-${state.serverId}:${state.workspaceId}`,
    ),
    shell("menu-attach", "message-input-attach-button"),
    shell("command-center-files", (ui) => ui.press("Meta+p")),
    shell("page-schedules", "sidebar-schedules"),
    shell("sheet-schedule", "sidebar-schedules", "schedules-empty-new"),
    shell("page-archived", "sidebar-archived"),
  ];
};
