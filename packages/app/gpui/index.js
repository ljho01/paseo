/* oxlint-disable import/no-unassigned-import -- Install globals before app modules evaluate. */
import "./bootstrap";
import "./adapters/console-log";
import "../src/styles/unistyles";
import React from "react";
import { AppRegistry } from "react-native";
import { DesktopWindow, MAIN_WINDOW_ID, Menu, Network } from "@react-native-gpui/core/desktop";
import { NativePaseoBrowser } from "../../paseo-browser/src";
import { UnistylesProvider } from "./adapters/unistyles";
import {
  captureGpuiKeys,
  subscribeGpuiKeyClaims,
} from "../src/keyboard/internal/sources/hardware.gpui";
import { useKeyboardShortcutsStore } from "../src/stores/keyboard-shortcuts-store";
import { installApplicationMenu, MENU_KEYS } from "./application-menu";
import { reload, saveOnQuit, shareDrafts } from "./leaving";
import { ReducedMotionSync } from "./reduced-motion";
import { RootApp } from "../src/root-app";
import { startAppRuntime } from "../src/bootstrap-app-runtime";

// As in a browser, so that a plugin cannot fetch or upload the user's files.
void Network.blockLocalFiles();

const mainWindow = new DesktopWindow(MAIN_WINDOW_ID);

void installApplicationMenu(Menu, {
  dev: __DEV__,
  window: mainWindow,
  commandPopup: (command) => NativePaseoBrowser.commandPopup(command),
  reload,
  subscribeKeyClaims: subscribeGpuiKeyClaims,
});
// Pages zoom with the window.
const zoomPages = (factor) => NativePaseoBrowser.setZoomFactor(factor);
void mainWindow.getZoomFactor().then(zoomPages);
mainWindow.addListener("stateChange", ({ zoomFactor }) => {
  if (zoomFactor !== undefined) zoomPages(zoomFactor);
});
let releaseMenuKeys = null;
useKeyboardShortcutsStore.subscribe(({ capturingShortcut }) => {
  if (capturingShortcut === (releaseMenuKeys !== null)) return;
  releaseMenuKeys?.();
  releaseMenuKeys = capturingShortcut ? captureGpuiKeys(() => false, MENU_KEYS) : null;
});

saveOnQuit();
shareDrafts();
startAppRuntime();

function GpuiRoot() {
  return React.createElement(
    UnistylesProvider,
    null,
    React.createElement(ReducedMotionSync),
    React.createElement(RootApp),
  );
}

// GPUI owns the native surface. Keep Paseo's full router and providers, while
// leaving Expo's mobile registration and WebView-based dev overlay out.
AppRegistry.registerComponent("Paseo", () => GpuiRoot);
