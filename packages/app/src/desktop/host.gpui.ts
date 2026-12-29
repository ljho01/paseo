import { Alert, Linking } from "react-native";
import type * as DesktopHost from "@/desktop/host";
import { createGpuiDesktopBridge, type GpuiComputer, type GpuiDesktopModule } from "@/gpui-desktop";

export type * from "@/desktop/host";

// Belongs to `packages/app/gpui`, whose dependencies the app's own type check does not load.
const native: GpuiDesktopModule = require("../../gpui/desktop/src/NativePaseoDesktop").default;

const links = require("../../gpui/adapters/paseo-links") as {
  getLaunchUrl(): Promise<string | null>;
  onUrl(listener: (url: string) => void): void;
};

/** The part of `@react-native-gpui/core/desktop`, which only GPUI installs, used here. */
const { DesktopWindow, MAIN_WINDOW_ID } = require("@react-native-gpui/core/desktop") as {
  DesktopWindow: new (id: number) => {
    getState(): Promise<{ isVisible: boolean; isMinimized: boolean }>;
    show(): Promise<void>;
    focus(): Promise<void>;
  };
  MAIN_WINDOW_ID: number;
};

async function showWindow(): Promise<void> {
  const window = new DesktopWindow(MAIN_WINDOW_ID);
  const { isVisible, isMinimized } = await window.getState();
  if (!isVisible || isMinimized) await window.show();
  await window.focus();
}

function createBridge(): DesktopHost.DesktopHostBridge | null {
  const computer = native.host();
  if (computer === null) {
    return null;
  }
  return createGpuiDesktopBridge(JSON.parse(computer) as GpuiComputer, {
    desktop: native,
    alert: Alert.alert,
    openUrl: (url) => Linking.openURL(url),
    getInitialUrl: links.getLaunchUrl,
    onUrl: links.onUrl,
    showWindow,
  });
}

// Made while the app loads, before the runtime sends the links that waited for it.
const bridge = createBridge();

export const getDesktopHost: typeof DesktopHost.getDesktopHost = () => {
  return bridge;
};

export const isElectronRuntime: typeof DesktopHost.isElectronRuntime = () => false;

export const isElectronRuntimeMac: typeof DesktopHost.isElectronRuntimeMac = () => false;

// `window-chrome-host.gpui.ts` knows how the window is drawn.
export const getDesktopWindowChromeMode: typeof DesktopHost.getDesktopWindowChromeMode = () => null;
