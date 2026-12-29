import type { View } from "react-native";

/**
 * Focus as a renderer without a document reports it. Phones report none, and the web asks the
 * document, so all of this answers only on the GPUI desktop.
 */
export interface FocusChange {
  /** The control that took focus, or null when none has it. */
  view: View | null;
  /** The keyboard moved focus, or was used last when the app did: CSS's `:focus-visible`. */
  fromKeyboard: boolean;
}

/** Whether Enter presses what has focus itself, whatever an overlay does with the key. */
export function isPressableFocused(): boolean {
  return false;
}

/** Whether any control has focus. */
export function hasFocusedView(): boolean {
  return false;
}

export function isFocusFromKeyboard(): boolean {
  return false;
}

/** Tells that the button going down on a control already opened a screen. The control keeps focus. */
export function keepFocusOnPress(): void {}

/** Whether the screen that opens now was opened that way, and so must not focus itself. */
export function isFocusKeptByPress(): boolean {
  return false;
}

/** Called as the button goes down on `control`. It does not take focus from what has it. */
export function leaveFocusOnPress(_control: unknown): void {}

/** Whether focus is on or inside `view` and shows, as `:focus-visible` does. */
export function containsKeyboardFocus(_view: View | null): boolean {
  return false;
}

/** How many keys and presses there were, to tell whether one came between two moments. */
export function getInputCount(): number {
  return 0;
}

/** Whether the pointer went down inside `view` the last time it did. */
export function isLastPressOn(_view: View | null): boolean {
  return false;
}

/** Takes focus from a control that is pressed. A text input or a terminal keeps it. */
export function blurFocusedControl(): void {}

/** Moves focus from inside `from` to `to`. */
export function returnFocus(_from: View | null, _to: View | null): void {}

export function subscribeFocusedView(_listener: (change: FocusChange) => void): () => void {
  return () => {};
}
