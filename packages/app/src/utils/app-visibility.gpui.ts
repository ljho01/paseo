import { AppState } from "react-native";
import type * as AppVisibility from "./app-visibility";

// The renderer reports "active" while the window has the focus, "inactive" while another window
// has it, and "background" while the window is hidden or minimised.

export const getIsAppVisible: typeof AppVisibility.getIsAppVisible = (
  appState = AppState.currentState,
) => appState === "active" || appState === "inactive";

export const getIsAppActivelyVisible: typeof AppVisibility.getIsAppActivelyVisible = (
  appState = AppState.currentState,
) => appState === "active";
