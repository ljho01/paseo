import type { View } from "react-native";
import { getFocusedView, isPressableFocused } from "@/keyboard/focused-view.gpui";

let resultRows: View | null = null;

/** The view around the result rows. */
export function resultRowsRef(view: View | null): void {
  resultRows = view;
}

/** Whether Enter presses the focused control. On a result row it runs the primary action. */
export function focusedControlOwnsEnter(): boolean {
  const focused = getFocusedView();
  return isPressableFocused() && !(focused && resultRows?.contains(focused));
}
