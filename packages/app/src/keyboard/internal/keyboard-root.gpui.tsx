import { useEffect, useRef, type ReactNode } from "react";
import { View, type BlurEvent, type FocusEvent, type ViewProps } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { noteBlurred, noteFocused, noteInput, notePress, setFocusRoot } from "../focused-view.gpui";
import {
  captureGpuiKeyEvent,
  forwardGpuiKeyEvent,
  isTabHeldForShortcut,
  subscribeGpuiKeyClaims,
  type GpuiClaimedKey,
  type GpuiKeyEvent,
} from "./sources/hardware.gpui";

/** The parts of `@react-native-gpui/core/desktop`, which only GPUI installs, used here. */
const { DesktopWindow, MAIN_WINDOW_ID, Shortcuts } = require("@react-native-gpui/core/desktop") as {
  DesktopWindow: new (id: number) => { focusNext(): Promise<void>; focusPrevious(): Promise<void> };
  MAIN_WINDOW_ID: number;
  Shortcuts: { claimKeys(keys: readonly GpuiClaimedKey[]): void };
};

type GpuiKeyHandler = (event: { nativeEvent: GpuiKeyEvent; stopPropagation(): void }) => void;

let isTaken = false;

// GPUI's desktop View props, which React Native's own types do not list.
const keyHandlers = {
  onKeyDown: ({ nativeEvent }) => {
    const isTabHeld = isTabHeldForShortcut(nativeEvent);
    isTaken = forwardGpuiKeyEvent(nativeEvent, "down");
    if (isTaken || !isTabHeld) return;
    // No action took it, such as Shift+Tab in a composer whose agent has no modes.
    const window = new DesktopWindow(MAIN_WINDOW_ID);
    void (nativeEvent.shiftKey ? window.focusPrevious() : window.focusNext());
  },
  onKeyUp: (event) => {
    forwardGpuiKeyEvent(event.nativeEvent, "up");
  },
  onKeyDownCapture: (event) => {
    noteInput();
    isTaken = captureGpuiKeyEvent(event.nativeEvent);
    if (isTaken) event.stopPropagation();
  },
  // A text input reports every press a second time, right after `onKeyDown`.
  onKeyPressCapture: (event) => {
    if (isTaken) event.stopPropagation();
  },
} satisfies Record<string, GpuiKeyHandler> as ViewProps;

// The target is typed as a node handle; Fabric sends the view itself. GPUI adds `focusVisible`.
const focusHandlers = {
  onFocusCapture: (event: FocusEvent) => {
    const { focusVisible } = event.nativeEvent as { focusVisible?: boolean };
    noteFocused(event.target as unknown as View, focusVisible === true);
  },
  onBlurCapture: (event: BlurEvent) => noteBlurred(event.target as unknown as View),
} as ViewProps;

const inputHandlers = {
  // Asked before the control under the pointer hears of the press. `onTouchStartCapture` is after.
  onStartShouldSetResponderCapture: ({ nativeEvent }) => {
    notePress(nativeEvent.pageX, nativeEvent.pageY);
    return false;
  },
} as ViewProps;

/**
 * GPUI sends a key press only to the focused view, and it bubbles to this root,
 * so the shortcut pipeline hears every press made in the window. The root is
 * focusable so a press still lands here when nothing inside it has focus: a
 * click on an unfocusable area focuses the root, the root takes focus at
 * launch, and the runtime sends presses here after the focused view is blurred
 * or unmounts.
 * The root stays out of Tab order, so Tab only visits the controls inside it.
 */
export function KeyboardRoot({ children }: { children: ReactNode }): ReactNode {
  const rootRef = useRef<View>(null);
  useEffect(() => {
    setFocusRoot(rootRef.current);
    rootRef.current?.focus();
    return () => setFocusRoot(null);
  }, []);
  useEffect(() => subscribeGpuiKeyClaims(Shortcuts.claimKeys), []);
  return (
    <View
      ref={rootRef}
      focusable
      accessibilityRespondsToUserInteraction={false}
      style={styles.root}
      {...keyHandlers}
      {...focusHandlers}
      {...inputHandlers}
    >
      {children}
    </View>
  );
}

const styles = StyleSheet.create({
  // An explicit zero outline suppresses the built-in focus ring. As in a web page, text
  // can be selected wherever nothing says otherwise.
  root: { flex: 1, outlineWidth: 0, outlineColor: "transparent", userSelect: "text" },
});
