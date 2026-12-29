import { useCallback, useEffect, useRef, useState } from "react";
import type { LayoutChangeEvent } from "react-native";
import { retainDiffViewport, type DiffViewport } from "../viewport";

const RESIZE_SETTLE_DELAY_MS = 120;

/** The size of the diff, which takes on a new one when a resize pauses. */
export function useSettledViewport(): {
  viewport: DiffViewport;
  onLayout: (event: LayoutChangeEvent) => void;
} {
  const [viewport, setViewport] = useState<DiffViewport>({ width: 0, height: 0 });
  const settleTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(settleTimerRef.current), []);
  const onLayout = useCallback((event: LayoutChangeEvent) => {
    const { width, height } = event.nativeEvent.layout;
    const next = { width, height };
    setViewport((current) =>
      current.width > 0 && current.height > 0 ? current : retainDiffViewport(current, next),
    );
    clearTimeout(settleTimerRef.current);
    settleTimerRef.current = setTimeout(
      () => setViewport((current) => retainDiffViewport(current, next)),
      RESIZE_SETTLE_DELAY_MS,
    );
  }, []);
  return { viewport, onLayout };
}

/** The scroll offset that the measured rows are placed around. It moves once per viewport. */
export function measuredWindowTop(scrollTop: number, viewportHeight: number): number {
  if (viewportHeight <= 0) return 0;
  return Math.floor(Math.max(0, scrollTop) / viewportHeight) * viewportHeight;
}

/**
 * The rows to measure and send to the renderer. It scrolls without waiting for JavaScript, so there
 * are always three viewports of rows ahead of it either way.
 */
export function measuredWindow(
  windowTop: number,
  viewportHeight: number,
): { top: number; height: number } {
  return { top: Math.max(0, windowTop - viewportHeight * 3), height: viewportHeight * 8 };
}
