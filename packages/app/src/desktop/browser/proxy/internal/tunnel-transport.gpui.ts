import type { DaemonTransport } from "@getpaseo/client/internal/daemon-client-transport-types";
import { createRelayE2eeTransportFactory } from "@getpaseo/client/internal/daemon-client-relay-e2ee-transport";
import { createWebSocketTransportFactory } from "@getpaseo/client/internal/daemon-client-websocket-transport";
import { createHostChannelTransport } from "@getpaseo/client/internal/hosts";
import { parseHostTarget, type HostTransportSpec } from "@getpaseo/protocol/host-target";
import {
  buildDesktopDaemonTransportUrl,
  createDesktopDaemonTransportFactory,
} from "@/desktop/daemon/desktop-daemon-transport";
import type { DesktopDaemonTransportTarget } from "@/desktop/daemon/desktop-daemon";
import { getHostRuntimeStore } from "@/runtime/host-runtime";
import { createAppWebSocketFactory } from "@/runtime/websocket-factory";
import {
  openTunnelOnTransport,
  type TunnelWireConnection,
} from "../../../../../../desktop/src/features/browser-proxy/internal/tunnel-handshake";

const CONNECT_TIMEOUT_MS = 15_000;

/**
 * Dials the host as the app does. Electron's main process has a client of its own for this, which
 * needs Node.
 */
function openTransport(target: HostTransportSpec): DaemonTransport {
  if (typeof target !== "string") return openRoutedTransport(target);
  const host = parseHostTarget(target);
  if (host.kind === "ssh") {
    return openDesktopTransport({ transportType: "ssh", ...host.ssh });
  }
  if (host.socketPath) {
    return openDesktopTransport({
      transportType: host.description.startsWith("pipe://") ? "pipe" : "socket",
      transportPath: host.socketPath,
    });
  }
  const openWebSocket = createWebSocketTransportFactory(createAppWebSocketFactory());
  if (!host.offer) return openWebSocket({ url: host.url });
  const { daemonPublicKeyB64, minimumSecurityMode } = host.offer;
  return createRelayE2eeTransportFactory({
    baseFactory: openWebSocket,
    daemonPublicKeyB64,
    ...(minimumSecurityMode ? { minimumMode: minimumSecurityMode } : {}),
    logger: { warn() {} },
  })({ url: host.url });
}

function openDesktopTransport(target: DesktopDaemonTransportTarget): DaemonTransport {
  const open = createDesktopDaemonTransportFactory();
  if (!open) throw new Error("This build cannot dial the host");
  return open({ url: buildDesktopDaemonTransportUrl(target) });
}

/** The host has no address of its own. The app is connected to the one that it is behind. */
function openRoutedTransport(target: Exclude<HostTransportSpec, string>): DaemonTransport {
  const { originServerId, serverId } = target;
  const origin = originServerId
    ? getHostRuntimeStore().getSnapshot(originServerId)?.client
    : undefined;
  if (!origin?.isConnected) {
    throw new Error(`Origin host ${originServerId ?? serverId} is unavailable`);
  }
  return createHostChannelTransport(
    origin,
    serverId,
    globalThis.crypto.randomUUID(),
    null,
  )({ url: "ws://routed-host/ws" });
}

export async function openTunnelWire(input: {
  target: HostTransportSpec;
  ticket: string;
}): Promise<TunnelWireConnection> {
  return await openTunnelOnTransport(openTransport(input.target), {
    ticket: input.ticket,
    timeoutMs: CONNECT_TIMEOUT_MS,
  });
}
