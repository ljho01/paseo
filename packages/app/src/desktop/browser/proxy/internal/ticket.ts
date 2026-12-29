import { i18n } from "@/i18n/i18next";
import { getHostRuntimeStore } from "@/runtime/host-runtime";

/** Asks a host for leave to open one network tunnel to it. */
export async function createHostTunnelTicket(serverId: string): Promise<string> {
  const snapshot = getHostRuntimeStore().getSnapshot(serverId);
  const client = snapshot?.client ?? null;
  if (!client || snapshot?.connectionStatus !== "online") {
    throw new Error(i18n.t("workspace.terminal.hostDisconnected"));
  }
  return (await client.createNetworkTunnelTicket()).ticket;
}
