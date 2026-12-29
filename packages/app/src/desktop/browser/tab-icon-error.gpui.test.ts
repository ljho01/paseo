import { expect, it } from "vitest";
import { createWorkspaceBrowser, useBrowserStore } from "@/desktop/browser/store";
import { onTabIconError } from "./tab-icon-error.gpui";

const iconOf = (browserId: string) =>
  useBrowserStore.getState().browsersById[browserId]?.faviconUrl;

it("falls back to the globe for an icon that does not load, unless the page has changed", () => {
  const { browserId } = createWorkspaceBrowser();
  const { updateBrowser } = useBrowserStore.getState();
  updateBrowser(browserId, { faviconUrl: "https://one.test/favicon.ico" });
  const failed = onTabIconError(browserId, "https://one.test/favicon.ico");

  updateBrowser(browserId, { faviconUrl: "https://two.test/favicon.ico" });
  failed?.();
  expect(iconOf(browserId)).toBe("https://two.test/favicon.ico");

  onTabIconError(browserId, "https://two.test/favicon.ico")?.();
  expect(iconOf(browserId)).toBeNull();
});
