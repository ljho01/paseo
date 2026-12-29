import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  View,
  type GestureResponderEvent,
  type PointerEvent as RNPointerEvent,
} from "react-native";
import { useReducedMotion } from "react-native-reanimated";
import { StyleSheet } from "react-native-unistyles";
import { useRetainedPanelActive } from "@/components/retained-panel";
import { hasFinePointer } from "@/hooks/pointer-capabilities";
import { useHoverSafeZone } from "@/hooks/use-hover-safe-zone";
import { useWindowExit } from "@/hooks/use-window-exit";
import {
  CHAT_OUTLINE_CAPPED_RAIL_HEIGHT,
  CHAT_OUTLINE_LIST_HEIGHT,
  CHAT_OUTLINE_MAX_TICKS,
  CHAT_OUTLINE_RAIL_LEFT,
  CHAT_OUTLINE_RAIL_WIDTH,
} from "./geometry";
import { createChatOutlineHoverIntent } from "./hover-intent";
import {
  computeOutlineListScrollTop,
  isLongChatOutline,
  isTouchOutlinePress,
  promptTickMagnification,
  resolveActiveChatOutlineTick,
  resolveChatOutlineTickRange,
  resolveOutlineListCenterIndex,
  resolveTickRepresentativePromptIndex,
  resolveWheelScrollDeltaY,
} from "./model";
import { OutlineListPopover } from "./outline-list.web";
import type { ChatOutlineRailProps } from "./rail";
import { ChatOutlineSlot } from "./rail-slot";

// Hover tracking lives on the rail and the slots, never on the Pressable inside them:
// magnifying a slot must not move the box the pointer is resting on. See docs/hover.md.
const RAIL_WIDTH = CHAT_OUTLINE_RAIL_WIDTH;
const RAIL_LEFT = CHAT_OUTLINE_RAIL_LEFT;
const LIST_CLOSE_GRACE_MS = 160;

export const ChatOutlineRail = memo(function ChatOutlineRail({
  prompts,
  activePrompt,
  onJumpToPrompt,
}: ChatOutlineRailProps) {
  const [hoveredIndex, setHoveredIndex] = useState<number | null>(null);
  const [focusedIndex, setFocusedIndex] = useState<number | null>(null);
  const [isListOpen, setIsListOpen] = useState(false);
  const [isFollowing, setIsFollowing] = useState(true);
  const [hoveredTickIndex, setHoveredTickIndex] = useState<number | null>(null);
  const [focusedTickIndex, setFocusedTickIndex] = useState<number | null>(null);
  const [scrubRevision, setScrubRevision] = useState(0);
  const [measuredListHeight, setMeasuredListHeight] = useState(CHAT_OUTLINE_LIST_HEIGHT);

  const activeSeq = useSyncExternalStore(activePrompt.subscribe, activePrompt.getActiveSeq);
  const prefersReducedMotion = useReducedMotion();
  const panelActive = useRetainedPanelActive();
  const isLong = isLongChatOutline(prompts.length);

  const railRef = useRef<View>(null);
  const listRef = useRef<View>(null);
  const listScrollRef = useRef<HTMLDivElement>(null);
  const closeTimerRef = useRef<number | null>(null);
  const pointerDownRef = useRef(false);
  const isLongRef = useRef(isLong);
  const isListOpenRef = useRef(isListOpen);
  isLongRef.current = isLong;
  isListOpenRef.current = isListOpen;

  const clearCloseTimer = useCallback(() => {
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);

  const dismissLongOutline = useCallback(() => {
    clearCloseTimer();
    setIsListOpen(false);
    setHoveredTickIndex(null);
    setFocusedTickIndex(null);
    setIsFollowing(true);
  }, [clearCloseTimer]);

  const scheduleClose = useCallback(() => {
    if (closeTimerRef.current !== null) return;
    closeTimerRef.current = window.setTimeout(() => {
      closeTimerRef.current = null;
      dismissLongOutline();
    }, LIST_CLOSE_GRACE_MS);
  }, [dismissLongOutline]);

  const hoverIntent = useMemo(
    () =>
      createChatOutlineHoverIntent({
        activate: (index) => {
          if (!isLongRef.current) {
            setHoveredIndex(index);
            return;
          }
          if (index === null) return;
          clearCloseTimer();
          setIsListOpen(true);
          setIsFollowing(true);
          setHoveredTickIndex(index);
          setScrubRevision((revision) => revision + 1);
        },
        schedule: (callback, delayMs) => window.setTimeout(callback, delayMs),
        cancel: (timerId) => window.clearTimeout(timerId),
      }),
    [clearCloseTimer],
  );

  const dismissShortOutline = useCallback(() => {
    hoverIntent.leave();
    setFocusedIndex(null);
  }, [hoverIntent]);

  useEffect(() => {
    if (!isLong || !panelActive) {
      dismissLongOutline();
    }
  }, [dismissLongOutline, isLong, panelActive]);

  useEffect(() => {
    if (!panelActive) {
      dismissShortOutline();
    }
  }, [dismissShortOutline, panelActive]);

  // A hidden pane and a blurred window fire no pointerleave, so the short rail would keep its
  // hovered tick and show the preview card again with nothing pointing at it.
  useWindowExit({ enabled: !isLong, onExit: dismissShortOutline });

  useEffect(() => {
    if (isLong) {
      setHoveredIndex(null);
      setFocusedIndex(null);
    }
  }, [isLong]);

  useEffect(
    () => () => {
      clearCloseTimer();
      hoverIntent.dispose();
    },
    [clearCloseTimer, hoverIntent],
  );

  useHoverSafeZone({
    enabled: isLong && isListOpen,
    triggerRef: railRef,
    contentRef: listRef,
    onEnterSafeZone: clearCloseTimer,
    onLeaveSafeZone: scheduleClose,
  });

  useEffect(() => {
    if (!isLong || !isListOpen) return;
    const railElement = railRef.current as unknown as HTMLElement | null;
    if (!railElement) return;
    const handleWheel = (event: WheelEvent) => {
      const scroller = listScrollRef.current;
      if (!scroller) return;
      event.preventDefault();
      clearCloseTimer();
      setIsFollowing(false);
      setHoveredTickIndex(null);
      scroller.scrollTop += resolveWheelScrollDeltaY({
        deltaY: event.deltaY,
        deltaMode: event.deltaMode,
        viewportHeight: scroller.clientHeight || measuredListHeight,
      });
    };
    railElement.addEventListener("wheel", handleWheel, { passive: false });
    return () => railElement.removeEventListener("wheel", handleWheel);
  }, [clearCloseTimer, isListOpen, isLong, measuredListHeight]);

  const handlePointerDownRail = useCallback(() => {
    pointerDownRef.current = true;
    window.requestAnimationFrame(() => {
      pointerDownRef.current = false;
    });
  }, []);

  const handlePointerEnterRail = useCallback(
    (event: RNPointerEvent) => {
      const pointerType = event.nativeEvent.pointerType || "mouse";
      if (pointerType === "touch") return;
      if (isLong) {
        clearCloseTimer();
        if (isListOpenRef.current) return;
      }
      hoverIntent.enter({
        x: event.nativeEvent.clientX,
        y: event.nativeEvent.clientY,
      });
    },
    [clearCloseTimer, hoverIntent, isLong],
  );

  const handlePointerMoveRail = useCallback(
    (event: RNPointerEvent) => {
      if (event.nativeEvent.pointerType === "touch") return;
      if (isLong && isListOpenRef.current) return;
      hoverIntent.move({
        x: event.nativeEvent.clientX,
        y: event.nativeEvent.clientY,
      });
    },
    [hoverIntent, isLong],
  );

  const handlePointerLeaveRail = useCallback(() => {
    if (!isLong) {
      hoverIntent.leave();
      return;
    }
    if (!isListOpenRef.current) {
      hoverIntent.leave();
      return;
    }
    hoverIntent.dispose();
    scheduleClose();
  }, [hoverIntent, isLong, scheduleClose]);

  const handlePointerEnterTick = useCallback(
    (index: number, pointerType?: string) => {
      if (pointerType === "touch") return;
      if (isLong && isListOpenRef.current) {
        clearCloseTimer();
        setIsFollowing(true);
        setHoveredTickIndex(index);
        setScrubRevision((revision) => revision + 1);
        return;
      }
      hoverIntent.pointAt(index);
    },
    [clearCloseTimer, hoverIntent, isLong],
  );

  const handleFocusChange = useCallback((index: number, focused: boolean) => {
    setFocusedIndex((current) => {
      if (focused) return index;
      return current === index ? null : current;
    });
  }, []);

  const handleRangeTickFocusChange = useCallback(
    (tickIndex: number, focused: boolean) => {
      if (focused) {
        setFocusedTickIndex(tickIndex);
        if (!pointerDownRef.current) {
          clearCloseTimer();
          setIsListOpen(true);
          setIsFollowing(true);
          setScrubRevision((revision) => revision + 1);
        }
        return;
      }
      setFocusedTickIndex((current) => (current === tickIndex ? null : current));
    },
    [clearCloseTimer],
  );

  const handlePressShortTick = useCallback(
    (slotIndex: number) => {
      const targetPrompt = prompts[slotIndex];
      if (targetPrompt) onJumpToPrompt(targetPrompt.seq);
      handleFocusChange(slotIndex, false);
    },
    [handleFocusChange, onJumpToPrompt, prompts],
  );

  const handlePressRangeTick = useCallback(
    (tickIndex: number, event?: GestureResponderEvent) => {
      if (isTouchOutlinePress(event, hasFinePointer())) {
        hoverIntent.dispose();
        clearCloseTimer();
        setIsListOpen(true);
        setIsFollowing(true);
        setHoveredTickIndex(tickIndex);
        setScrubRevision((revision) => revision + 1);
        return;
      }
      const representativeIndex = resolveTickRepresentativePromptIndex(tickIndex, prompts.length);
      if (representativeIndex !== null) {
        const prompt = prompts[representativeIndex];
        if (prompt) onJumpToPrompt(prompt.seq);
      }
      hoverIntent.dispose();
      dismissLongOutline();
    },
    [clearCloseTimer, dismissLongOutline, hoverIntent, onJumpToPrompt, prompts],
  );

  const handlePointerEnterList = useCallback(() => {
    clearCloseTimer();
    setIsFollowing(false);
    setHoveredTickIndex(null);
    const scroller = listScrollRef.current;
    if (scroller && typeof scroller.scrollTo === "function") {
      // Cancel any in-flight smooth scroll so the list freezes at the row under the user's eye.
      scroller.scrollTo({ top: scroller.scrollTop, behavior: "auto" });
    }
  }, [clearCloseTimer]);

  const handlePointerLeaveList = useCallback(() => {
    scheduleClose();
  }, [scheduleClose]);

  const handleSelectListPrompt = useCallback(
    (seq: number) => {
      onJumpToPrompt(seq);
      hoverIntent.dispose();
      dismissLongOutline();
    },
    [dismissLongOutline, hoverIntent, onJumpToPrompt],
  );

  const handleDismissList = useCallback(() => {
    hoverIntent.dispose();
    dismissLongOutline();
  }, [dismissLongOutline, hoverIntent]);

  const promptIndexBySeq = useMemo(() => {
    const map = new Map<number, number>();
    for (let index = 0; index < prompts.length; index += 1) {
      const prompt = prompts[index];
      if (prompt) map.set(prompt.seq, index);
    }
    return map;
  }, [prompts]);

  const tickRanges = useMemo(
    () =>
      isLong
        ? Array.from({ length: CHAT_OUTLINE_MAX_TICKS }, (_, tickIndex) =>
            resolveChatOutlineTickRange(tickIndex, prompts.length),
          )
        : [],
    [isLong, prompts.length],
  );

  const activePromptIndex = activeSeq === null ? -1 : (promptIndexBySeq.get(activeSeq) ?? -1);
  const activeTickIndex = isLong
    ? resolveActiveChatOutlineTick(activePromptIndex, prompts.length)
    : null;

  const attentionIndex = hoveredIndex ?? focusedIndex;
  const attentionTickIndex = hoveredTickIndex ?? focusedTickIndex;
  const hoveredRange =
    isLong && attentionTickIndex !== null ? (tickRanges[attentionTickIndex] ?? null) : null;

  const targetScrollTop = useMemo(() => {
    if (!isLong || !isListOpen || !isFollowing) return null;
    const centerIndex =
      hoveredRange !== null
        ? resolveOutlineListCenterIndex(hoveredRange)
        : Math.max(0, activePromptIndex);
    return computeOutlineListScrollTop({
      targetPromptIndex: centerIndex,
      promptCount: prompts.length,
      listHeight: measuredListHeight,
    });
  }, [
    activePromptIndex,
    hoveredRange,
    isFollowing,
    isListOpen,
    isLong,
    measuredListHeight,
    prompts.length,
  ]);

  const initialScrollTop = useMemo(() => {
    if (!isLong) return 0;
    const centerIndex =
      hoveredRange !== null
        ? resolveOutlineListCenterIndex(hoveredRange)
        : Math.max(0, activePromptIndex);
    return computeOutlineListScrollTop({
      targetPromptIndex: centerIndex,
      promptCount: prompts.length,
      listHeight: measuredListHeight,
    });
  }, [activePromptIndex, hoveredRange, isLong, measuredListHeight, prompts.length]);

  return (
    <>
      <View
        ref={railRef}
        style={isLong ? styles.railCapped : styles.rail}
        role="tablist"
        testID="chat-outline-rail"
        onPointerDown={handlePointerDownRail}
        onPointerEnter={handlePointerEnterRail}
        onPointerMove={handlePointerMoveRail}
        onPointerLeave={handlePointerLeaveRail}
      >
        {isLong
          ? tickRanges.map((range) => {
              const firstPreview = prompts[range.start]?.preview ?? "";
              const label =
                range.end - range.start === 1
                  ? `Prompt ${range.start + 1} of ${prompts.length}: ${firstPreview}`
                  : `Prompts ${range.start + 1}–${range.end} of ${prompts.length}: ${firstPreview}`;
              return (
                <ChatOutlineSlot
                  key={range.tickIndex}
                  index={range.tickIndex}
                  label={label}
                  testID={`chat-outline-range-tick-${range.tickIndex}`}
                  fixedHeight
                  isActive={range.tickIndex === activeTickIndex}
                  hasAttention={range.tickIndex === attentionTickIndex}
                  magnification={
                    prefersReducedMotion || attentionTickIndex === null
                      ? 0
                      : promptTickMagnification(range.tickIndex - attentionTickIndex)
                  }
                  onHover={handlePointerEnterTick}
                  onFocusChange={handleRangeTickFocusChange}
                  onPress={handlePressRangeTick}
                />
              );
            })
          : prompts.map((prompt, index) => (
              <ChatOutlineSlot
                key={prompt.seq}
                index={index}
                label={`${index + 1} of ${prompts.length}: ${prompt.preview}`}
                testID={`chat-outline-tick-${prompt.seq}`}
                preview={prompt.preview}
                isActive={prompt.seq === activeSeq}
                hasAttention={index === attentionIndex}
                magnification={
                  prefersReducedMotion || attentionIndex === null
                    ? 0
                    : promptTickMagnification(index - attentionIndex)
                }
                onHover={handlePointerEnterTick}
                onFocusChange={handleFocusChange}
                onPress={handlePressShortTick}
              />
            ))}
      </View>
      {isLong && isListOpen ? (
        <OutlineListPopover
          prompts={prompts}
          activePromptIndex={activePromptIndex}
          hoveredRange={hoveredRange}
          isFollowing={isFollowing}
          anchorRailRef={railRef}
          listRef={listRef}
          scrollContainerRef={listScrollRef}
          initialScrollTop={initialScrollTop}
          targetScrollTop={targetScrollTop}
          scrollRequestKey={scrubRevision}
          prefersReducedMotion={prefersReducedMotion}
          onPointerEnter={handlePointerEnterList}
          onPointerLeave={handlePointerLeaveList}
          onMeasuredHeight={setMeasuredListHeight}
          onSelectPrompt={handleSelectListPrompt}
          onDismiss={handleDismissList}
        />
      ) : null}
    </>
  );
});

const styles = StyleSheet.create(() => ({
  rail: {
    position: "absolute",
    left: RAIL_LEFT,
    top: "10%",
    bottom: "10%",
    width: RAIL_WIDTH,
    alignItems: "center",
    justifyContent: "center",
    zIndex: 2,
  },
  railCapped: {
    position: "absolute",
    left: RAIL_LEFT,
    top: "50%",
    marginTop: -CHAT_OUTLINE_CAPPED_RAIL_HEIGHT / 2,
    height: CHAT_OUTLINE_CAPPED_RAIL_HEIGHT,
    width: RAIL_WIDTH,
    alignItems: "center",
    justifyContent: "center",
    zIndex: 2,
  },
}));
