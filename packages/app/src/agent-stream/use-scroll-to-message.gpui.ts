import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { getStreamItemMessageId, type StreamItem } from "@/types/stream";
import { useStableEvent } from "@/hooks/use-stable-event";
import { createPromptJumpSettleController, PROMPT_JUMP_TOP_INSET_PX } from "./prompt-jump-settle";
import type { FollowOutputGeometry } from "./follow-output";
import type { ScrollToMessageOccurrence } from "./strategy";

interface UseScrollToMessageInput {
  active: boolean;
  rows: readonly StreamItem[];
  readGeometry: () => FollowOutputGeometry;
  /** The top of a row in content coordinates; undefined while the list has not placed it. */
  rowTop: (index: number) => number | undefined;
  scrollToRow: (index: number, topInset: number) => void;
  scrollToOffset: (offsetY: number) => void;
  /** Whether the list has yet to make the last of these scrolls. */
  isJumpWaiting: () => boolean;
  /** Runs before a jump scrolls, so the end pin lets go of the offset. */
  onJump: () => void;
}

export function useScrollToMessage({
  active,
  rows,
  readGeometry,
  rowTop,
  scrollToRow,
  scrollToOffset,
  isJumpWaiting,
  onJump,
}: UseScrollToMessageInput) {
  const occurrenceRef = useRef<ScrollToMessageOccurrence | undefined>(undefined);
  const removeAbortListener = useRef<(() => void) | null>(null);
  const userIntentListener = useRef<(() => void) | null>(null);
  const findRowIndex = useStableEvent((messageId: string) =>
    // Every row of an assistant message carries the message id; the first one is its top.
    rows.findIndex((item) => getStreamItemMessageId(item) === messageId),
  );
  // Tops are relative to the viewport, as an occurrence reports its own.
  const findTargetTop = useStableEvent((messageId: string) => {
    if (isJumpWaiting()) return null;
    const occurrence = occurrenceRef.current;
    if (occurrence?.signal.aborted) return null;
    if (occurrence) return occurrence.targetTop();
    const index = findRowIndex(messageId);
    const top = index < 0 ? undefined : rowTop(index);
    return top === undefined ? null : top - readGeometry().offsetY;
  });
  const settleController = useMemo(
    () =>
      createPromptJumpSettleController({
        viewport: {
          findTargetTop,
          getContainerTop: () => 0,
          getScrollMetrics() {
            const { offsetY, contentHeight, viewportHeight } = readGeometry();
            return {
              clientHeight: viewportHeight,
              scrollHeight: contentHeight,
              scrollTop: offsetY,
            };
          },
          setScrollTop: scrollToOffset,
          subscribeToUserIntent(listener) {
            userIntentListener.current = listener;
            return () => {
              if (userIntentListener.current === listener) userIntentListener.current = null;
            };
          },
        },
        requestFrame: (callback) => requestAnimationFrame(callback),
        cancelFrame: (frameId) => cancelAnimationFrame(frameId),
      }),
    [findTargetTop, readGeometry, scrollToOffset],
  );

  useEffect(
    () => () => {
      removeAbortListener.current?.();
      settleController.cancel();
    },
    [settleController],
  );
  useLayoutEffect(() => {
    if (!active) settleController.cancel();
  }, [active, settleController]);

  const scrollToMessage = useStableEvent(
    (messageId: string, occurrence?: ScrollToMessageOccurrence) => {
      occurrenceRef.current = occurrence;
      removeAbortListener.current?.();
      const cancel = () => settleController.cancel();
      occurrence?.signal.addEventListener("abort", cancel, { once: true });
      removeAbortListener.current = () => occurrence?.signal.removeEventListener("abort", cancel);
      if (!active) return;
      const index = findRowIndex(messageId);
      if (index < 0) return;
      onJump();
      const occurrenceTop = occurrence?.targetTop() ?? null;
      if (occurrenceTop === null) {
        scrollToRow(index, PROMPT_JUMP_TOP_INSET_PX);
      } else {
        scrollToOffset(readGeometry().offsetY + occurrenceTop - PROMPT_JUMP_TOP_INSET_PX);
      }
      settleController.start(messageId);
    },
  );

  return {
    isJumpSettling: settleController.isActive,
    /** The reader scrolled; a jump still settling must not pull them back. */
    noteUserScroll: useCallback(() => userIntentListener.current?.(), []),
    scrollToMessage,
  };
}
