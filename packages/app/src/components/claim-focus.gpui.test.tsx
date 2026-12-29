// @vitest-environment jsdom

import { cleanup, renderHook } from "@testing-library/react";
// oxlint-disable-next-line no-restricted-imports -- Reads and sets focus state; it does not render an input.
import { TextInput, type FocusEvent } from "react-native";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useClaimFocusProps } from "./claim-focus.gpui";

const composer = { name: "composer" };
const tab = { name: "tab" };
const acceptAll = () => true;
// Vitest resolves React Native for the web, which has no `currentlyFocusedInput`.
const inputState = TextInput.State as { currentlyFocusedInput?: () => object };

function renderPane(accepts?: () => boolean) {
  const claim = vi.fn();
  const { result } = renderHook(() => useClaimFocusProps(claim, accepts));
  const focus = (target: object) => result.current.onFocus?.({ target } as unknown as FocusEvent);
  return { claim, focus };
}

describe("claiming a pane on GPUI", () => {
  afterEach(() => {
    cleanup();
    delete inputState.currentlyFocusedInput;
  });

  it("claims for a text input that takes focus", () => {
    inputState.currentlyFocusedInput = () => composer;
    const { claim, focus } = renderPane(acceptAll);

    focus(composer);

    expect(claim).toHaveBeenCalledOnce();
  });

  it("does not claim for a tab that takes focus from a text input", () => {
    // The composer reports its blur only after the tab's focus.
    inputState.currentlyFocusedInput = () => composer;
    const { claim, focus } = renderPane(acceptAll);

    focus(tab);

    expect(claim).not.toHaveBeenCalled();
  });

  it("claims for every control where none is exempt", () => {
    const { claim, focus } = renderPane();

    focus(tab);

    expect(claim).toHaveBeenCalledOnce();
  });
});
