import { useBrowserStore } from "@/desktop/browser/store";

/** A page that names no icon is taken to have one at /favicon.ico, so not all of them load. */
export function onTabIconError(browserId: string, faviconUrl: string): (() => void) | undefined {
  return () => {
    const { browsersById, updateBrowser } = useBrowserStore.getState();
    if (browsersById[browserId]?.faviconUrl === faviconUrl) {
      updateBrowser(browserId, { faviconUrl: null });
    }
  };
}
