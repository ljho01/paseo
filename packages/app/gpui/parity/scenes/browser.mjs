import { PAGES_URL, servePages } from "../page-server.mjs";

const escape = (ui) => ui.press("Escape");
const closeTab = async (ui) => {
  await ui.press("Meta+w");
  await ui.wait(500);
};

/** Opens `address` in a new browser tab. */
async function openPage(ui, address) {
  await servePages();
  await ui.press("Meta+t");
  await ui.click("workspace-new-tab-browser");
  await ui.type("browser-url-input", address);
  await ui.press("Enter");
  await ui.wait(2_000);
}

/**
 * `composited` marks what shows a page. The page is a view of the system, so the
 * GPUI client is captured with the system's compositing instead of its own.
 */
export default () => {
  const page = (name, run = () => {}, leave = () => {}) => ({
    name,
    composited: true,
    run: async (ui) => {
      await openPage(ui, `${PAGES_URL}/article.html`);
      await run(ui);
    },
    leave: async (ui) => {
      await leave(ui);
      await closeTab(ui);
    },
  });
  const open = (name, address) => ({
    name,
    composited: true,
    run: (ui) => openPage(ui, address),
    leave: closeTab,
  });
  return [
    {
      name: "browser-launcher",
      run: (ui) => ui.press("Meta+t"),
      leave: closeTab,
    },
    page("browser-page"),
    page("browser-profile-menu", (ui) => ui.click("browser-profile-picker"), escape),
    page("browser-device-menu", (ui) => ui.click("browser-device-size-trigger"), escape),
    page(
      "browser-explorer",
      (ui) => ui.click("workspace-explorer-toggle"),
      (ui) => ui.click("workspace-explorer-toggle"),
    ),
    open("browser-no-icon", `${PAGES_URL}/plain.html`),
    open("browser-error", "http://localhost:18799/"),
  ];
};
