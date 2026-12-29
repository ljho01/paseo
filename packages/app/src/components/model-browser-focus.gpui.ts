import { isFocusFromKeyboard, isPressableFocused } from "@/keyboard/native-focus";

/** The renderer presses the focused row or button for Enter itself. */
export function focusedModelBrowserControlOwnsEnter(): boolean {
  return isPressableFocused();
}

/** A click also focuses the row it lands on, which must not scroll it before the release. */
export function focusCameFromKeyboard(_target: unknown): boolean {
  return isFocusFromKeyboard();
}
