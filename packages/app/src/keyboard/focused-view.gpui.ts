import type { View } from "react-native";
import { hasFocusedTextInput } from "./internal/focused-text-input.gpui";

interface FocusTarget {
  focus(): void;
}

export interface FocusChange {
  /** The control that took focus, or null when none has it. */
  view: View | null;
  /** The keyboard moved focus, or was used last when the app did: CSS's `:focus-visible`. */
  fromKeyboard: boolean;
}

let root: View | null = null;
let focused: View | null = null;
let focusedFromKeyboard = false;
let holder: View | null = null;
let holderBefore: View | null = null;
let focusKeptByPress = false;
let inputCount = 0;
let lastPress: { x: number; y: number } | null = null;
const containers = new Set<View>();
const listeners = new Set<(change: FocusChange) => void>();

function notify(change: FocusChange): void {
  for (const listener of listeners) listener(change);
}

/** Registers the view that holds focus while no control has it. */
export function setFocusRoot(view: View | null): void {
  root = view;
}

export function focusRoot(): void {
  root?.focus();
}

/** The control with keyboard focus, or null while the root holds it. */
export function getFocusedView(): View | null {
  // A view that is unmounted with focus does not report that it lost it.
  return canTakeFocus(focused) ? focused : null;
}

export function noteFocused(view: View, fromKeyboard: boolean): void {
  if (view !== holder) holderBefore = holder;
  holder = view;
  focused = view === root ? null : view;
  focusedFromKeyboard = fromKeyboard;
  notify({ view: focused, fromKeyboard });
}

/** Whether the keyboard, not a click, gave the focused view its focus. */
export function isFocusFromKeyboard(): boolean {
  return focusedFromKeyboard;
}

/**
 * Called when the button going down on a control already opened a screen. In a browser the control
 * gets focus once the event is handled, and so takes it back from a screen that focused itself by
 * then. Here it has focus before, so such a screen asks `isFocusKeptByPress` and leaves it there. A
 * screen that takes longer to open, as one does the first time, keeps the focus it takes.
 */
export function keepFocusOnPress(): void {
  focusKeptByPress = true;
  setTimeout(() => {
    focusKeptByPress = false;
  }, 0);
}

export function isFocusKeptByPress(): boolean {
  return focusKeptByPress;
}

/**
 * Called as the button goes down on `control`, which leaves focus where it was: what
 * `preventDefault` does in a browser. The control has already taken focus by then, though the
 * event that says so may not have arrived.
 */
export function leaveFocusOnPress(control: unknown): void {
  const before = holder === control ? holderBefore : holder;
  if (canTakeFocus(before)) before.focus();
}

/** Called for every key and press, before anything acts on it. */
export function noteInput(): void {
  focusKeptByPress = false;
  inputCount += 1;
}

/** Called as the button goes down, with where in the window. */
export function notePress(x: number, y: number): void {
  noteInput();
  lastPress = { x, y };
}

export function isLastPressOn(view: View | null): boolean {
  if (!lastPress || !view) return false;
  const { left, top, right, bottom } = (view as unknown as Element).getBoundingClientRect();
  const { x, y } = lastPress;
  return x >= left && x < right && y >= top && y < bottom;
}

/** How many keys and presses there were, to tell whether one came between two moments. */
export function getInputCount(): number {
  return inputCount;
}

/** Marks an overlay's own surface, which holds focus but does nothing when pressed. */
export function registerFocusContainer(view: View): () => void {
  containers.add(view);
  return () => {
    containers.delete(view);
  };
}

/** Whether Enter presses what has focus: a button or a row, not a text input or an overlay. */
export function isPressableFocused(): boolean {
  const view = getFocusedView();
  return view !== null && !containers.has(view) && !hasFocusedTextInput();
}

export function noteBlurred(view: View): void {
  if (focused === view) focused = null;
}

/**
 * Focuses `view` and counts it as focused at once. Its focus event arrives later, and a held arrow
 * key sends its next press before that.
 */
export function focusView(view: View): void {
  focused = view;
  view.focus();
}

/** Takes focus from `view` and gives it to nothing, which no focus event would report. */
export function blurView(view: View): void {
  view.blur();
  focused = null;
  notify({ view: null, fromKeyboard: false });
}

/** Calls `listener` when a control takes focus, or the root takes it back. */
export function subscribeFocusedView(listener: (change: FocusChange) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** A mounted view, or any handle that can focus itself, such as a text input's. */
export function canTakeFocus<T>(target: T): target is T & FocusTarget {
  if (typeof target !== "object" || target === null) return false;
  const { focus, isConnected } = target as { focus?: unknown; isConnected?: unknown };
  return typeof focus === "function" && isConnected !== false;
}
