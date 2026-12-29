import type { View } from "react-native";
import { expect, it, onTestFinished, vi } from "vitest";
import { getFocusedView, noteFocused, subscribeFocusedView } from "./focused-view.gpui";
import { blurFocusedControl, isFocusKeptByPress, keepFocusOnPress } from "./native-focus.gpui";

function focusNew(tagName: string) {
  const view = { tagName, isConnected: true, focus: vi.fn(), blur: vi.fn() };
  noteFocused(view as unknown as View, true);
  return view;
}

it("tells listeners that a dialog took focus from a control", () => {
  const button = focusNew("RN:View");
  const listener = vi.fn();
  onTestFinished(subscribeFocusedView(listener));
  blurFocusedControl();
  expect(button.blur).toHaveBeenCalledOnce();
  expect(getFocusedView()).toBeNull();
  expect(listener).toHaveBeenCalledExactlyOnceWith({ view: null, fromKeyboard: false });
});

it("leaves focus in a terminal", () => {
  const terminal = focusNew("RN:TerminalView");
  blurFocusedControl();
  expect(terminal.blur).not.toHaveBeenCalled();
  expect(getFocusedView()).toBe(terminal);
});

it("keeps focus on a pressed control only for a screen that opens at once", async () => {
  keepFocusOnPress();
  expect(isFocusKeptByPress()).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(isFocusKeptByPress()).toBe(false);
});
