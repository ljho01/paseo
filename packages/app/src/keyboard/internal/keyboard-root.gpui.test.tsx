/** @vitest-environment jsdom */
import { render } from "@testing-library/react";
import { beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { KeyboardRoot } from "./keyboard-root.gpui";
import {
  setHardwareKeyboardClaimedShortcuts,
  subscribeHardwareKeyboard,
  type GpuiKeyEvent,
} from "./sources/hardware.gpui";

type Handler = (event: { nativeEvent: GpuiKeyEvent; stopPropagation(): void }) => void;

const gpui = vi.hoisted(() => {
  const mock = { focusPrevious: vi.fn(async () => {}), rootProps: {} as Record<string, Handler> };
  // The component takes this with `require`, which Vitest leaves to Node.
  const Module = process.getBuiltinModule("node:module") as unknown as {
    _load(name: string, ...rest: unknown[]): unknown;
  };
  const load = Module._load;
  Module._load = (name, ...rest) =>
    name === "@react-native-gpui/core/desktop"
      ? {
          DesktopWindow: class {
            focusPrevious = mock.focusPrevious;
          },
          MAIN_WINDOW_ID: 1,
          Shortcuts: { claimKeys: () => {} },
        }
      : load(name, ...rest);
  return mock;
});

vi.mock("react-native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("react-native")>()),
  View: (props: Record<string, Handler>) => {
    gpui.rootProps = props;
    return null;
  },
}));

const SHIFT_TAB: GpuiKeyEvent = {
  key: "Tab",
  code: "Tab",
  repeat: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  shiftKey: true,
};

/** What GPUI reports of a press in a text input. Returns whether the input hears of it. */
function pressInTextInput(nativeEvent: GpuiKeyEvent): boolean {
  const stopPropagation = vi.fn();
  const { onKeyDownCapture, onKeyDown, onKeyPressCapture } = gpui.rootProps;
  for (const report of [onKeyDownCapture, onKeyDown, onKeyPressCapture]) {
    report({ nativeEvent, stopPropagation });
  }
  return stopPropagation.mock.calls.length === 0;
}

function onShortcut(run: Parameters<typeof subscribeHardwareKeyboard>[0]) {
  onTestFinished(subscribeHardwareKeyboard(run));
}

describe("KeyboardRoot", () => {
  beforeEach(() => {
    gpui.focusPrevious.mockClear();
    render(<KeyboardRoot>{null}</KeyboardRoot>);
    setHardwareKeyboardClaimedShortcuts([{ code: "Tab", shift: true, alt: false }]);
    onTestFinished(() => setHardwareKeyboardClaimedShortcuts([]));
  });

  it("keeps a press that a shortcut took from the text input", () => {
    onShortcut((event) => event.preventDefault?.());
    expect(pressInTextInput(SHIFT_TAB)).toBe(false);
    expect(gpui.focusPrevious).not.toHaveBeenCalled();
  });

  it("moves focus for a claimed Tab that no shortcut took", () => {
    onShortcut(() => {});
    expect(pressInTextInput(SHIFT_TAB)).toBe(true);
    expect(gpui.focusPrevious).toHaveBeenCalledOnce();
  });
});
