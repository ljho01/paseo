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
  StyleSheet as NativeStyleSheet,
  View,
  type LayoutChangeEvent,
  type NativeSyntheticEvent,
  type PointerEvent as RNPointerEvent,
  type ScrollView,
  type ViewProps,
} from "react-native";
import { useReducedMotion } from "react-native-reanimated";
import { StyleSheet } from "react-native-unistyles";
import { useRetainedPanelActive } from "@/components/retained-panel";
import {
  CHAT_OUTLINE_CAPPED_RAIL_HEIGHT,
  CHAT_OUTLINE_MAX_TICKS,
  CHAT_OUTLINE_POPOVER_GAP,
  CHAT_OUTLINE_RAIL_LEFT,
  CHAT_OUTLINE_RAIL_WIDTH,
} from "./geometry";
import { createChatOutlineHoverIntent } from "./hover-intent";
import {
  computeOutlineListPopoverPosition,
  computeOutlineListScrollTop,
  isLongChatOutline,
  promptTickMagnification,
  resolveActiveChatOutlineTick,
  resolveChatOutlineTickRange,
  resolveOutlineListCenterIndex,
  resolveTickRepresentativePromptIndex,
  resolveWheelScrollDeltaY,
  type ChatOutlineTickRange,
} from "./model";
import { OutlineListPopover } from "./outline-list.gpui";
import type { ChatOutlineRailProps } from "./rail";
import { ChatOutlineSlot } from "./rail-slot";

export type { ChatOutlineRailProps };

const LIST_CLOSE_GRACE_MS = 160;

type Timer = ReturnType<typeof setTimeout>;

type RailWheelHandler = (
  event: NativeSyntheticEvent<{ deltaY: number; deltaMode: number }>,
) => void;

/** The outline of `rail.web.tsx`. Its list lies in the chat's own view: there is no DOM to
 *  portal into, and the list never reaches past the pane. */
export const ChatOutlineRail = memo(function ChatOutlineRail(props: ChatOutlineRailProps) {
  const isLong = isLongChatOutline(props.prompts.length);
  return isLong ? <LongOutline {...props} /> : <ShortOutline {...props} />;
});

function useHoverIntent(activate: (index: number | null) => void) {
  const activateRef = useRef(activate);
  activateRef.current = activate;
  const intent = useMemo(() => {
    const timers = new Map<number, Timer>();
    let nextId = 0;
    return createChatOutlineHoverIntent({
      activate: (index) => activateRef.current(index),
      schedule: (callback, delayMs) => {
        nextId += 1;
        const id = nextId;
        timers.set(
          id,
          setTimeout(() => {
            timers.delete(id);
            callback();
          }, delayMs),
        );
        return id;
      },
      cancel: (id) => {
        const timer = timers.get(id);
        if (timer !== undefined) clearTimeout(timer);
        timers.delete(id);
      },
    });
  }, []);
  useEffect(() => () => intent.dispose(), [intent]);
  return intent;
}

function pointOf(event: RNPointerEvent) {
  return { x: event.nativeEvent.clientX, y: event.nativeEvent.clientY };
}

function ShortOutline({ prompts, activePrompt, onJumpToPrompt }: ChatOutlineRailProps) {
  const [hoveredIndex, setHoveredIndex] = useState<number | null>(null);
  const [focusedIndex, setFocusedIndex] = useState<number | null>(null);
  const activeSeq = useSyncExternalStore(activePrompt.subscribe, activePrompt.getActiveSeq);
  const prefersReducedMotion = useReducedMotion();
  const panelActive = useRetainedPanelActive();
  const hoverIntent = useHoverIntent(setHoveredIndex);

  useEffect(() => {
    if (panelActive) return;
    hoverIntent.leave();
    setFocusedIndex(null);
  }, [hoverIntent, panelActive]);

  const handleEnter = useCallback(
    (event: RNPointerEvent) => hoverIntent.enter(pointOf(event)),
    [hoverIntent],
  );
  const handleMove = useCallback(
    (event: RNPointerEvent) => hoverIntent.move(pointOf(event)),
    [hoverIntent],
  );
  const handleLeave = useCallback(() => hoverIntent.leave(), [hoverIntent]);
  const handleEnterTick = useCallback((index: number) => hoverIntent.pointAt(index), [hoverIntent]);
  const handleFocusChange = useCallback((index: number, focused: boolean) => {
    setFocusedIndex((current) => {
      if (focused) return index;
      return current === index ? null : current;
    });
  }, []);
  const handlePress = useCallback(
    (index: number) => {
      const prompt = prompts[index];
      if (prompt) onJumpToPrompt(prompt.seq);
      handleFocusChange(index, false);
    },
    [handleFocusChange, onJumpToPrompt, prompts],
  );

  const attentionIndex = hoveredIndex ?? focusedIndex;
  return (
    <View
      style={styles.rail}
      role="tablist"
      testID="chat-outline-rail"
      onPointerEnter={handleEnter}
      onPointerMove={handleMove}
      onPointerLeave={handleLeave}
    >
      {prompts.map((prompt, index) => (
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
          onHover={handleEnterTick}
          onFocusChange={handleFocusChange}
          onPress={handlePress}
        />
      ))}
    </View>
  );
}

/** What the open list follows: a tick under the pointer, a tick with the focus, or its own scroll. */
interface OpenList {
  tick: number | null;
  isFollowing: boolean;
  revision: number;
}

function followTick(tick: number | null) {
  return (current: OpenList | null): OpenList => ({
    tick,
    isFollowing: true,
    revision: (current?.revision ?? 0) + 1,
  });
}

function releaseTick(current: OpenList | null): OpenList | null {
  return current && { ...current, tick: null, isFollowing: false };
}

function LongOutline({ prompts, activePrompt, onJumpToPrompt }: ChatOutlineRailProps) {
  const [paneSize, setPaneSize] = useState({ width: 0, height: 0 });
  const [list, setList] = useState<OpenList | null>(null);
  const activeSeq = useSyncExternalStore(activePrompt.subscribe, activePrompt.getActiveSeq);
  const prefersReducedMotion = useReducedMotion();
  const panelActive = useRetainedPanelActive();
  const isOpen = list !== null;
  const isOpenRef = useRef(isOpen);
  isOpenRef.current = isOpen;
  const scrollRef = useRef<ScrollView | null>(null);
  const scrollTopRef = useRef(0);
  const closeTimerRef = useRef<Timer | null>(null);

  const clearCloseTimer = useCallback(() => {
    if (closeTimerRef.current !== null) clearTimeout(closeTimerRef.current);
    closeTimerRef.current = null;
  }, []);
  const hoverIntent = useHoverIntent((index) => {
    if (index === null) return;
    clearCloseTimer();
    setList(followTick(index));
  });
  const dismiss = useCallback(() => {
    hoverIntent.dispose();
    clearCloseTimer();
    setList(null);
  }, [clearCloseTimer, hoverIntent]);
  const scheduleClose = useCallback(() => {
    closeTimerRef.current ??= setTimeout(dismiss, LIST_CLOSE_GRACE_MS);
  }, [dismiss]);
  useEffect(() => clearCloseTimer, [clearCloseTimer]);
  useEffect(() => {
    if (!panelActive) dismiss();
  }, [dismiss, panelActive]);

  const handleEnter = useCallback(
    (event: RNPointerEvent) => {
      clearCloseTimer();
      if (!isOpenRef.current) hoverIntent.enter(pointOf(event));
    },
    [clearCloseTimer, hoverIntent],
  );
  const handleMove = useCallback(
    (event: RNPointerEvent) => {
      if (!isOpenRef.current) hoverIntent.move(pointOf(event));
    },
    [hoverIntent],
  );
  const handleLeave = useCallback(() => {
    if (!isOpenRef.current) {
      hoverIntent.leave();
      return;
    }
    hoverIntent.dispose();
    scheduleClose();
  }, [hoverIntent, scheduleClose]);
  const handleEnterTick = useCallback(
    (index: number) => {
      if (!isOpenRef.current) {
        hoverIntent.pointAt(index);
        return;
      }
      clearCloseTimer();
      setList(followTick(index));
    },
    [clearCloseTimer, hoverIntent],
  );
  const handleFocusChange = useCallback(
    (index: number, focused: boolean) => {
      if (!focused) return;
      clearCloseTimer();
      setList(followTick(index));
    },
    [clearCloseTimer],
  );
  const handleSelect = useCallback(
    (seq: number) => {
      onJumpToPrompt(seq);
      dismiss();
    },
    [dismiss, onJumpToPrompt],
  );
  const handlePressTick = useCallback(
    (tickIndex: number) => {
      const index = resolveTickRepresentativePromptIndex(tickIndex, prompts.length);
      const prompt = index === null ? undefined : prompts[index];
      if (prompt) onJumpToPrompt(prompt.seq);
      dismiss();
    },
    [dismiss, onJumpToPrompt, prompts],
  );
  const handleEnterList = useCallback(() => {
    clearCloseTimer();
    setList(releaseTick);
    // Stops a smooth scroll, so the list freezes at the row under the user's eye.
    scrollRef.current?.scrollTo({ y: scrollTopRef.current, animated: false });
  }, [clearCloseTimer]);

  const position = useMemo(
    () =>
      computeOutlineListPopoverPosition({
        railRect: {
          right: CHAT_OUTLINE_RAIL_LEFT + CHAT_OUTLINE_RAIL_WIDTH,
          top: (paneSize.height - CHAT_OUTLINE_CAPPED_RAIL_HEIGHT) / 2,
          height: CHAT_OUTLINE_CAPPED_RAIL_HEIGHT,
        },
        viewportRect: { top: 0, bottom: paneSize.height, right: paneSize.width },
      }),
    [paneSize],
  );
  const handlePaneLayout = useCallback((event: LayoutChangeEvent) => {
    const { width, height } = event.nativeEvent.layout;
    if (height > 0) setPaneSize({ width, height });
  }, []);
  const wheelProps = useMemo(() => {
    const onWheel: RailWheelHandler = (event) => {
      event.preventDefault();
      clearCloseTimer();
      setList(releaseTick);
      const { deltaY, deltaMode } = event.nativeEvent;
      const delta = resolveWheelScrollDeltaY({
        deltaY,
        deltaMode,
        viewportHeight: position.height,
      });
      scrollRef.current?.scrollTo({
        y: Math.max(0, scrollTopRef.current + delta),
        animated: false,
      });
    };
    // The renderer delivers `onWheel`, which React Native's own `ViewProps` do not list.
    return isOpen ? ({ onWheel } as ViewProps) : null;
  }, [clearCloseTimer, isOpen, position.height]);

  const tickRanges = useMemo(
    () =>
      Array.from({ length: CHAT_OUTLINE_MAX_TICKS }, (_, tickIndex) =>
        resolveChatOutlineTickRange(tickIndex, prompts.length),
      ),
    [prompts.length],
  );
  const activePromptIndex = useMemo(
    () => prompts.findIndex((prompt) => prompt.seq === activeSeq),
    [activeSeq, prompts],
  );
  const activeTickIndex = resolveActiveChatOutlineTick(activePromptIndex, prompts.length);
  const attentionTick = list?.tick ?? null;
  const hoveredRange: ChatOutlineTickRange | null =
    attentionTick === null ? null : (tickRanges[attentionTick] ?? null);
  const targetScrollTop = computeOutlineListScrollTop({
    targetPromptIndex:
      hoveredRange === null
        ? Math.max(0, activePromptIndex)
        : resolveOutlineListCenterIndex(hoveredRange),
    promptCount: prompts.length,
    listHeight: position.height,
  });
  if (!isOpen) scrollTopRef.current = targetScrollTop;

  return (
    <>
      <View
        style={NativeStyleSheet.absoluteFill}
        pointerEvents="none"
        onLayout={handlePaneLayout}
      />
      <View
        style={styles.railCapped}
        role="tablist"
        testID="chat-outline-rail"
        onPointerEnter={handleEnter}
        onPointerMove={handleMove}
        onPointerLeave={handleLeave}
        {...wheelProps}
      >
        {tickRanges.map((range) => (
          <ChatOutlineSlot
            key={range.tickIndex}
            index={range.tickIndex}
            label={rangeLabel(range, prompts)}
            testID={`chat-outline-range-tick-${range.tickIndex}`}
            fixedHeight
            isActive={range.tickIndex === activeTickIndex}
            hasAttention={range.tickIndex === attentionTick}
            magnification={
              prefersReducedMotion || attentionTick === null
                ? 0
                : promptTickMagnification(range.tickIndex - attentionTick)
            }
            onHover={handleEnterTick}
            onFocusChange={handleFocusChange}
            onPress={handlePressTick}
          />
        ))}
      </View>
      {list ? (
        <>
          <View
            style={[styles.bridge, { top: position.top, height: position.height }]}
            onPointerEnter={clearCloseTimer}
            onPointerLeave={scheduleClose}
          />
          <OutlineListPopover
            prompts={prompts}
            activePromptIndex={activePromptIndex}
            hoveredRange={hoveredRange}
            isFollowing={list.isFollowing}
            position={position}
            scrollRef={scrollRef}
            scrollTopRef={scrollTopRef}
            initialScrollTop={targetScrollTop}
            targetScrollTop={list.isFollowing ? targetScrollTop : null}
            scrollRequestKey={list.revision}
            prefersReducedMotion={prefersReducedMotion}
            onPointerEnter={handleEnterList}
            onPointerLeave={scheduleClose}
            onSelectPrompt={handleSelect}
            onDismiss={dismiss}
          />
        </>
      ) : null}
    </>
  );
}

function rangeLabel(range: ChatOutlineTickRange, prompts: ChatOutlineRailProps["prompts"]): string {
  const preview = prompts[range.start]?.preview ?? "";
  return range.end - range.start === 1
    ? `Prompt ${range.start + 1} of ${prompts.length}: ${preview}`
    : `Prompts ${range.start + 1}–${range.end} of ${prompts.length}: ${preview}`;
}

const styles = StyleSheet.create(() => ({
  rail: {
    position: "absolute",
    left: CHAT_OUTLINE_RAIL_LEFT,
    top: "10%",
    bottom: "10%",
    width: CHAT_OUTLINE_RAIL_WIDTH,
    alignItems: "center",
    justifyContent: "center",
    zIndex: 2,
  },
  railCapped: {
    position: "absolute",
    left: CHAT_OUTLINE_RAIL_LEFT,
    top: "50%",
    marginTop: -CHAT_OUTLINE_CAPPED_RAIL_HEIGHT / 2,
    height: CHAT_OUTLINE_CAPPED_RAIL_HEIGHT,
    width: CHAT_OUTLINE_RAIL_WIDTH,
    alignItems: "center",
    justifyContent: "center",
    zIndex: 2,
  },
  // The gap between the rail and its list: crossing it keeps the list open.
  bridge: {
    position: "absolute",
    left: CHAT_OUTLINE_RAIL_LEFT + CHAT_OUTLINE_RAIL_WIDTH,
    width: CHAT_OUTLINE_POPOVER_GAP,
    zIndex: 2,
  },
}));
