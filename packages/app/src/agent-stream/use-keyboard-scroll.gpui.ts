import { useMemo, useRef } from "react";
import type { ViewProps } from "react-native";
import { useStableEvent } from "@/hooks/use-stable-event";
import { hasFocusedTextInput } from "@/keyboard";
import type { FollowOutputGeometry } from "./follow-output";

// Chromium's steps: a line is 40 points, and a page leaves an eighth of the view for context,
// but no more than 20 points of it.
const LINE_PX = 40;
const PAGE_FRACTION = 0.875;
const PAGE_OVERLAP_PX = 20;
/** A key held down adds to where the scroll is going, not to where it is. */
const REPEAT_WINDOW_MS = 200;

export interface ScrollKey {
  key: string;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
}

type ScrollStep = { by: number } | "start" | "end";

export function resolveScrollKey(event: ScrollKey, viewportHeight: number): ScrollStep | null {
  if (event.ctrlKey) return null;
  const page = Math.max(viewportHeight * PAGE_FRACTION, viewportHeight - PAGE_OVERLAP_PX);
  const isVertical = event.key === "ArrowUp" || event.key === "ArrowDown";
  if (isVertical) {
    const direction = event.key === "ArrowUp" ? -1 : 1;
    if (event.shiftKey) return null;
    if (event.metaKey) return direction < 0 ? "start" : "end";
    return { by: direction * (event.altKey ? page : LINE_PX) };
  }
  if (event.metaKey || event.altKey) return null;
  switch (event.key) {
    case "PageUp":
      return { by: -page };
    case "PageDown":
      return { by: page };
    // Space without Shift belongs to the app's shortcuts.
    case " ":
      return event.shiftKey ? { by: -page } : null;
    case "Home":
      return "start";
    case "End":
      return "end";
    default:
      return null;
  }
}

export interface ScrollKeyEvent {
  nativeEvent: ScrollKey;
  target: unknown;
  currentTarget: unknown;
  preventDefault(): void;
}

/** React also hands a view the keys of the popups its children open, which cover it on screen. */
export function isFromPopup({ target, currentTarget }: ScrollKeyEvent): boolean {
  let view = target as Element | null;
  while (view && view !== currentTarget) {
    if (view.tagName === "RN:ModalHostView") return true;
    view = view.parentElement;
  }
  return false;
}

interface KeyboardScrollInput {
  readGeometry: () => FollowOutputGeometry;
  scrollTo: (offsetY: number) => void;
  scrollToEnd: () => void;
}

/** The scroll keys of a browser's scroller, for the view that holds the chat. */
export function useKeyboardScroll({ readGeometry, scrollTo, scrollToEnd }: KeyboardScrollInput) {
  const lastRef = useRef({ target: 0, at: Number.NEGATIVE_INFINITY });
  const handleKeyDown = useStableEvent((event: ScrollKeyEvent) => {
    if (hasFocusedTextInput()) return;
    const { offsetY, contentHeight, viewportHeight } = readGeometry();
    const step = resolveScrollKey(event.nativeEvent, viewportHeight);
    if (step === null || isFromPopup(event)) return;
    event.preventDefault();
    if (step === "end") {
      scrollToEnd();
      return;
    }
    const now = performance.now();
    const isRepeat = now - lastRef.current.at < REPEAT_WINDOW_MS;
    const from = isRepeat ? lastRef.current.target : offsetY;
    const wanted = step === "start" ? 0 : from + step.by;
    const target = Math.min(Math.max(0, wanted), Math.max(0, contentHeight - viewportHeight));
    lastRef.current = { target, at: now };
    if (Math.abs(target - offsetY) >= 1) scrollTo(target);
  });
  // GPUI's desktop `onKeyDown`, which React Native's own `ViewProps` do not list.
  return useMemo(() => ({ onKeyDown: handleKeyDown }) as ViewProps, [handleKeyDown]);
}
