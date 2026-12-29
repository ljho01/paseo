const escape = (ui) => ui.press("Escape");

/** The screens to add a host with, from the settings' list of hosts. */
export default () => {
  const addHost = (name, run) => ({
    name,
    run: async (ui) => {
      await ui.click("sidebar-settings");
      await ui.click("settings-section-hosts");
      await ui.click("client-hosts-add-row");
      await run?.(ui);
    },
    leave: async (ui) => {
      await escape(ui);
      await ui.click("settings-back-to-workspace");
    },
  });
  const ssh = (target) => async (ui) => {
    await ui.click("add-host-method-remote-ssh");
    if (target) {
      await ui.type("remote-ssh-target-input", target);
      await ui.click("remote-ssh-submit");
    }
  };
  return [
    addHost("add-host-methods"),
    addHost("add-host-ssh", ssh()),
    addHost("add-host-ssh-invalid", ssh("not a host")),
  ];
};
