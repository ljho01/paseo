/** @vitest-environment jsdom */
import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useKeyboardScroll } from "./use-keyboard-scroll.gpui";

const view = (tagName: string, parentElement: unknown = null) => ({ tagName, parentElement });

function openChat() {
  const scrollTo = vi.fn();
  const { result } = renderHook(() =>
    useKeyboardScroll({
      readGeometry: () => ({ offsetY: 500, contentHeight: 2000, viewportHeight: 400 }),
      scrollTo,
      scrollToEnd: vi.fn(),
    }),
  );
  const { onKeyDown } = result.current as unknown as { onKeyDown: (event: unknown) => void };
  const press = (target: unknown, currentTarget: unknown) => {
    const preventDefault = vi.fn();
    onKeyDown({ nativeEvent: { key: "PageUp" }, target, currentTarget, preventDefault });
    return preventDefault.mock.calls.length > 0;
  };
  return { press, scrollTo };
}

describe("useKeyboardScroll", () => {
  it("scrolls for a key pressed on something in the chat", () => {
    const { press, scrollTo } = openChat();
    const chat = view("RN:View", view("RN:ModalHostView"));
    expect(press(view("RN:View", chat), chat)).toBe(true);
    expect(scrollTo).toHaveBeenCalledExactlyOnceWith(120);
  });

  it("leaves the keys of a menu opened from the chat to the menu", () => {
    const { press, scrollTo } = openChat();
    const chat = view("RN:View");
    const menu = view("RN:ModalHostView", view("RN:View", chat));
    expect(press(view("RN:View", menu), chat)).toBe(false);
    expect(scrollTo).not.toHaveBeenCalled();
  });
});
