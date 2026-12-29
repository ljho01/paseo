import type { DesktopBrowserProxyStatusSnapshot } from "@/desktop/host";
import {
  createBrowserProxyManager,
  type BrowserProxySessionLike,
} from "../../../../../../desktop/src/features/browser-proxy/internal/proxy-manager";
import { NativePaseoBrowser } from "../../../../../../paseo-browser/src";
import { createHostTunnelTicket } from "./ticket";
import { openTunnelWire } from "./tunnel-transport.gpui";

const TICKET_REQUEST_TIMEOUT_MS = 10_000;

const statusListeners = new Set<(status: DesktopBrowserProxyStatusSnapshot) => void>();

export function onHostProxyStatus(
  listener: (status: DesktopBrowserProxyStatusSnapshot) => void,
): () => void {
  statusListeners.add(listener);
  return () => {
    statusListeners.delete(listener);
  };
}

async function requestTicket(serverId: string): Promise<string> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(
      () => reject(new Error("Timed out requesting network tunnel ticket")),
      TICKET_REQUEST_TIMEOUT_MS,
    );
  });
  try {
    return await Promise.race([createHostTunnelTicket(serverId), timeout]);
  } finally {
    clearTimeout(timer);
  }
}

/** A partition's data store, as the part of Electron's session that the manager uses. */
function getSessionForPartition(partition: string): BrowserProxySessionLike {
  let port = 0;
  return {
    // The native side sends all there is through the port, or fails. It has nothing to bypass.
    setProxy: async ({ proxyRules }) => {
      port = Number(new URL(proxyRules).port);
      await NativePaseoBrowser.bindPartition(partition, port);
    },
    // No page of the partition can be open before it is bound.
    closeAllConnections: async () => {},
    resolveProxy: async () => `SOCKS5 127.0.0.1:${port}`,
  };
}

/**
 * The tunnels to remote hosts, and the ports through which their pages use them. This is Electron's
 * manager over the native sockets.
 */
export const hostProxies = createBrowserProxyManager({
  requestTicket,
  getSessionForPartition,
  // The native side asks each connection for a password that only the pages have.
  verifySocketOwner: async () => true,
  openTunnelWire,
  onStatusChange: (status) => {
    for (const listener of statusListeners) listener(status);
  },
  log: {
    info: (message, details) => console.info(message, details),
    warn: (message, details) => console.warn(message, details),
  },
});
