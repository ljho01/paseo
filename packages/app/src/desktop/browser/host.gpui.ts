import AsyncStorage from "@react-native-async-storage/async-storage";
import { Platform } from "react-native";
import type { DesktopBrowserBridge } from "@/desktop/host";
import { NativePaseoBrowser } from "../../../../paseo-browser/src";
import { createPageAutomation } from "./automation/pages";
import { createBrowserProfileCatalog } from "./profile-catalog";
import { DEFAULT_BROWSER_PROFILE_SLUG, getBrowserProfilePartition } from "./profiles";
import { hostProxies, onHostProxyStatus } from "./proxy/internal/host-proxy.gpui";
import { createHostPartitions } from "./proxy/internal/host-partitions";
import { useBrowserStore } from "./store";

const PROFILES_STORAGE_KEY = "browser-profiles";
const HOST_PARTITIONS_STORAGE_KEY = "browser-host-partitions";

const profiles = createBrowserProfileCatalog({
  read: () => AsyncStorage.getItem(PROFILES_STORAGE_KEY),
  write: (value) => AsyncStorage.setItem(PROFILES_STORAGE_KEY, value),
});

/** The focused browser tab of each workspace that has one, the last one focused at the end. */
const activeBrowsers = new Map<string, string>();

const hostPartitions = createHostPartitions({
  read: () => AsyncStorage.getItem(HOST_PARTITIONS_STORAGE_KEY),
  write: (value) => AsyncStorage.setItem(HOST_PARTITIONS_STORAGE_KEY, value),
});

/** Agents act on the pages through this. Whoever opens a page registers it. */
export const pageAutomation = createPageAutomation(NativePaseoBrowser);

const browser: DesktopBrowserBridge = {
  get profilePartition() {
    return getBrowserProfilePartition(DEFAULT_BROWSER_PROFILE_SLUG);
  },
  listProfiles: profiles.list,
  createProfile: profiles.create,
  renameProfile: profiles.rename,
  removeProfile: async ({ slug }) => {
    const result = await profiles.remove({ slug });
    if (result.ok) {
      const partitions = [getBrowserProfilePartition(slug), ...(await hostPartitions.of(slug))];
      hostProxies.releaseProfile(slug);
      await NativePaseoBrowser.removePartitions(partitions);
      await hostPartitions.forget(partitions);
    }
    return result;
  },
  clearProfile: async (input) => {
    const slug = input?.slug ?? DEFAULT_BROWSER_PROFILE_SLUG;
    await NativePaseoBrowser.clearPartitions([
      getBrowserProfilePartition(slug),
      ...(await hostPartitions.of(slug)),
    ]);
  },
  ensureHostProxy: async (input) => {
    await hostPartitions.remember(input.serverId, input.profileSlug);
    return await hostProxies.ensureHostProxy(input);
  },
  updateHostProxyTarget: async (input) => hostProxies.updateHostProxyTarget(input),
  getHostProxyStatus: async (serverId) => hostProxies.getHostProxyStatus(serverId),
  releaseHostProxy: (serverId) => hostProxies.releaseHostProxy(serverId),
  setShortcutPolicy: async (policy) => {
    NativePaseoBrowser.setShortcutPrefixes(JSON.stringify(policy.prefixes));
  },
  setWorkspaceActiveBrowser: async ({ browserId, ...scope }) => {
    const workspace = JSON.stringify([scope.serverId, scope.workspaceId]);
    activeBrowsers.delete(workspace);
    if (browserId) activeBrowsers.set(workspace, browserId);
    pageAutomation.setActiveBrowser(scope, browserId);
  },
  unregisterWorkspaceBrowser: async (browserId) => {
    for (const [workspace, active] of activeBrowsers) {
      if (active === browserId) activeBrowsers.delete(workspace);
    }
    pageAutomation.unregister(browserId);
    NativePaseoBrowser.closePage(browserId);
  },
  executeAutomationCommand: pageAutomation.execute,
  focus: (browserId) => NativePaseoBrowser.focusPage(browserId),
  openDevTools: (browserId) => NativePaseoBrowser.openInspector(browserId),
  captureElement: (browserId, rect) => NativePaseoBrowser.capture(browserId, rect),
  copyElement: (content) => NativePaseoBrowser.copyToClipboard(content),
};

/**
 * What Reload in the menu does while a browser tab is focused: like the button of the browser's own
 * toolbar, it stops a page that loads. Answers whether there is such a tab.
 */
export function reloadActiveBrowser({ ignoreCache }: { ignoreCache: boolean }): boolean {
  const browserId = [...activeBrowsers.values()].at(-1);
  if (!browserId) return false;
  const { browsersById, updateBrowser } = useBrowserStore.getState();
  if (!ignoreCache && browsersById[browserId]?.isLoading) {
    NativePaseoBrowser.stop(browserId);
    updateBrowser(browserId, { isLoading: false });
  } else {
    NativePaseoBrowser.reload(browserId, ignoreCache);
  }
  return true;
}

/** The pages are WebKit's. */
export function hasBrowserTabs(): boolean {
  return Platform.OS === "macos";
}

export function canBrowseThroughHosts(): boolean {
  return hasBrowserTabs();
}

export function getBrowserHost(): DesktopBrowserBridge | null {
  return hasBrowserTabs() ? browser : null;
}

export function onBrowserProxyStatus(handler: (payload: unknown) => void): () => void {
  return onHostProxyStatus(handler);
}

export function onBrowserNewTabRequest(handler: (payload: unknown) => void): () => void {
  const subscription = NativePaseoBrowser.onNewTabRequest(({ browserId, url }) =>
    handler({ sourceBrowserId: browserId, url }),
  );
  return () => subscription.remove();
}
