// @vitest-environment jsdom

import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StreamItem } from "@/types/stream";
import { useScrollToMessage } from "./use-scroll-to-message.gpui";

const ROWS = [
  { kind: "user_message", id: "prompt", messageId: "prompt" },
] as unknown as readonly StreamItem[];

function renderJumps() {
  const list = { offsetY: 4_000, rowTop: 48, waiting: false };
  const scrolls: number[] = [];
  const { result } = renderHook(() =>
    useScrollToMessage({
      active: true,
      rows: ROWS,
      readGeometry: () => ({ offsetY: list.offsetY, contentHeight: 6_000, viewportHeight: 600 }),
      rowTop: () => list.rowTop,
      scrollToRow: () => {
        list.waiting = true;
      },
      scrollToOffset: (offsetY) => {
        scrolls.push(offsetY);
        list.offsetY = offsetY;
      },
      isJumpWaiting: () => list.waiting,
      onJump: () => undefined,
    }),
  );
  return { list, scrolls, jumps: result.current };
}

describe("jumping to a message on GPUI", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("leaves a jump the list has yet to make alone", () => {
    const { scrolls, jumps } = renderJumps();

    jumps.scrollToMessage("prompt");
    for (let frame = 0; frame < 8; frame += 1) vi.advanceTimersToNextFrame();

    expect(scrolls).toEqual([]);
    expect(jumps.isJumpSettling()).toBe(true);
  });

  it("corrects the place once the list has made the jump", () => {
    const { list, scrolls, jumps } = renderJumps();
    jumps.scrollToMessage("prompt");
    vi.advanceTimersToNextFrame();

    // Rows above were measured while the jump waited.
    list.waiting = false;
    list.offsetY = 40;
    list.rowTop = 148;
    for (let frame = 0; frame < 4; frame += 1) vi.advanceTimersToNextFrame();

    expect(scrolls).toEqual([140]);
    expect(jumps.isJumpSettling()).toBe(false);
  });
});
