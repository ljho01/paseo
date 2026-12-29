import type { GestureResponderEvent } from "react-native";
import { isWeb } from "@/constants/platform";

/** Whether a press on an option should leave the answer alone. */
export type IgnoresPress = (event: GestureResponderEvent) => boolean;

// Links are independent actions. Ignore repeat clicks so double-click text selection
// toggles an option only once.
function ignoresPress(event: GestureResponderEvent): boolean {
  if (!isWeb) return false;
  const click = event.nativeEvent as unknown as MouseEvent;
  if (click.detail > 1) return true;
  const target = click.target as Element | null;
  return Boolean(target?.closest("a"));
}

export function useIgnoresPress(): IgnoresPress {
  return ignoresPress;
}
