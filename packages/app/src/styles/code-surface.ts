import type { ViewStyle } from "react-native";
import { isNative } from "@/constants/platform";
import { usesDesktopPresentation } from "@/constants/presentation";
import type { Theme } from "@/styles/theme";

// Marker for code / diff / monospace surfaces. On web, the app-wide interface-font
// rule (see screens/settings/appearance/apply-root-font.web.ts) targets
// app and overlay roots while excluding `[data-pmono]` subtrees, so tagging a code
// container with this dataSet keeps its monospace font. On native it renders nothing
// and is harmless. Use a shared stable reference so it doesn't trip the react-perf
// "new object as prop" rule.
export const CODE_SURFACE_DATASET = { pmono: "" } as const;

/** The font of text styled as monospace without the marker, which the rule above turns into the interface font. */
export function unmarkedMonoFont(theme: Theme): string {
  return usesDesktopPresentation ? theme.fontFamily.ui : theme.fontFamily.mono;
}

/**
 * For the view around text that has `white-space: pre` on the web, which React Native
 * lacks. A row that scrolls gives its text all the width it needs.
 */
export const UNWRAPPED_TEXT_STYLE: ViewStyle | undefined =
  isNative && usesDesktopPresentation ? { flexDirection: "row", overflow: "scroll" } : undefined;
