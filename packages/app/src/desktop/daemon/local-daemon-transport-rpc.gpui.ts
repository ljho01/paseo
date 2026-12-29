import type * as TransportRpc from "@/desktop/daemon/local-daemon-transport-rpc";
import { createGpuiTransportRpc, type GpuiTransportModule } from "@/gpui-desktop/transport";

export type * from "@/desktop/daemon/local-daemon-transport-rpc";

// Belongs to `packages/app/gpui`, whose dependencies the app's own type check does not load.
const native: GpuiTransportModule = require("../../../gpui/desktop/src/NativePaseoDesktop").default;

export const defaultLocalDaemonTransportRpc: typeof TransportRpc.defaultLocalDaemonTransportRpc =
  createGpuiTransportRpc(native);
