import { getIsElectron } from "@/constants/platform";
import { getDesktopHost, type DesktopBrowserBridge } from "@/desktop/host";

/**
 * The built-in browser of this build. It is apart from `getDesktopHost()`: a build can have
 * browser tabs whatever else its host offers.
 */

/** Whether a workspace can have browser tabs. */
export function hasBrowserTabs(): boolean {
  return getIsElectron();
}

/** Whether pages can reach the network of a remote host. If not, they all use this machine's. */
export function canBrowseThroughHosts(): boolean {
  return true;
}

/** What the browser offers beyond its tabs. A missing member is a feature it does not have. */
export function getBrowserHost(): DesktopBrowserBridge | null {
  return getDesktopHost()?.browser ?? null;
}

/** How the ways to remote hosts are. Null when nothing can report them. */
export function onBrowserProxyStatus(
  handler: (payload: unknown) => void,
): (() => void) | Promise<() => void> | null {
  return getDesktopHost()?.events?.on?.("browser-proxy-status", handler) ?? null;
}

/** Pages that ask for a tab of their own. Null when nothing can report them. */
export function onBrowserNewTabRequest(
  handler: (payload: unknown) => void,
): (() => void) | Promise<() => void> | null {
  return getDesktopHost()?.events?.on?.("browser-new-tab-request", handler) ?? null;
}
