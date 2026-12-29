import type { View } from "react-native";
import {
  blurView,
  focusView,
  getFocusedView,
  isFocusFromKeyboard,
  isPressableFocused,
} from "./focused-view.gpui";

export type { FocusChange } from "./focused-view.gpui";
export {
  getInputCount,
  isFocusFromKeyboard,
  isFocusKeptByPress,
  isLastPressOn,
  isPressableFocused,
  keepFocusOnPress,
  leaveFocusOnPress,
  subscribeFocusedView,
} from "./focused-view.gpui";

export function hasFocusedView(): boolean {
  return getFocusedView() !== null;
}

function containsFocus(view: View | null): boolean {
  const focused = getFocusedView();
  return focused !== null && view !== null && view.contains(focused);
}

export function containsKeyboardFocus(view: View | null): boolean {
  return isFocusFromKeyboard() && containsFocus(view);
}

export function blurFocusedControl(): void {
  const view = getFocusedView();
  if (!view || !isPressableFocused()) return;
  // A terminal, an editor or a web page is a native view of its own kind.
  if ((view as unknown as HTMLElement).tagName === "RN:View") blurView(view);
}

export function returnFocus(from: View | null, to: View | null): void {
  if (to && containsFocus(from)) focusView(to);
}
