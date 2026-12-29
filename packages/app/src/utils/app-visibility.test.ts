import { expect, test } from "vitest";
import { isAppActivelyVisible, isAppVisible } from "./app-visibility";
import * as gpuiVisibility from "./app-visibility.gpui";

test("a visible desktop app remains visible when another window has focus", () => {
  const input = {
    appState: "active",
    native: false,
    documentVisible: true,
    windowFocused: false,
  };

  expect(isAppVisible(input)).toBe(true);
  expect(isAppActivelyVisible(input)).toBe(false);
});

test("a hidden desktop page is neither visible nor actively visible", () => {
  const input = {
    appState: "active",
    native: false,
    documentVisible: false,
    windowFocused: true,
  };

  expect(isAppVisible(input)).toBe(false);
  expect(isAppActivelyVisible(input)).toBe(false);
});

test("a GPUI window is hidden only when the app is hidden or the window minimised", () => {
  const states = ["active", "inactive", "background"];
  expect(states.map((state) => gpuiVisibility.getIsAppVisible(state))).toEqual([true, true, false]);
  expect(states.map((state) => gpuiVisibility.getIsAppActivelyVisible(state))).toEqual([
    true,
    false,
    false,
  ]);
});
