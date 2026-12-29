import { NativePaseoBrowser } from "../../../../paseo-browser/src";
import { pageAutomation } from "./host.gpui";
import { getBrowserProfilePartition } from "./profiles";
import { getBrowserRecord } from "./store";

/**
 * The pages belong to the native module, which keeps the ones that no pane shows. So a page is
 * resident once it is open, and this has none of the elements that Electron's webviews need.
 */

const VIEWPORT_TIMEOUT_MS = 5_000;
const VIEWPORT_POLL_MS = 16;

export function ensureResidentBrowserWebview(input: {
  browserId: string;
  serverId: string;
  workspaceId: string;
  url: string;
  partition?: string;
}): null {
  const { browserId, serverId, workspaceId, url } = input;
  const profile = getBrowserRecord(browserId)?.profileSlug;
  const partition = input.partition ?? getBrowserProfilePartition(profile ?? "default");
  NativePaseoBrowser.openPage(browserId, partition, url);
  pageAutomation.register(browserId, { serverId, workspaceId });
  return null;
}

export function resizeResidentBrowserWebview(input: {
  browserId: string;
  width: number;
  height: number;
}): { width: number; height: number } | null {
  const width = Math.round(input.width);
  const height = Math.round(input.height);
  if (!(width > 0 && height > 0)) return null;
  NativePaseoBrowser.resizePage(input.browserId, width, height);
  return { width, height };
}

/** Resolves with whether the page got the size before a page of Electron's would have to. */
export async function waitForGuestViewport(
  browserId: string,
  dimensions: { width: number; height: number },
): Promise<boolean> {
  const { width, height } = dimensions;
  const matches = `innerWidth === ${width} && innerHeight === ${height}`;
  const deadline = Date.now() + VIEWPORT_TIMEOUT_MS;
  const timeout = new Promise<string>((resolve) => {
    setTimeout(() => resolve("false"), VIEWPORT_TIMEOUT_MS);
  });
  while (Date.now() < deadline) {
    const matched = NativePaseoBrowser.evaluateExpression(browserId, matches).catch(() => "false");
    if ((await Promise.race([matched, timeout])) === "true") return true;
    await new Promise((resolve) => setTimeout(resolve, VIEWPORT_POLL_MS));
  }
  return false;
}

/** The page is not an element to take out. `unregisterWorkspaceBrowser` closes it. */
export function removeResidentBrowserWebview(_browserId: string): void {}

/** Only the focus guard of Electron's webviews asks. */
export function getResidentBrowserWebview(_browserId: string): null {
  return null;
}
