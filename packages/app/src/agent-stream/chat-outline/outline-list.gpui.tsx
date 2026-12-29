import { memo, useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { ScrollView, View, type NativeScrollEvent, type NativeSyntheticEvent } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { useOverlayRegistration, type KeyboardInputEvent } from "@/keyboard";
import { useOverlayLayer } from "@/lib/overlay-root";
import {
  CHAT_OUTLINE_LIST_PADDING_Y,
  CHAT_OUTLINE_LIST_ROW_HEIGHT,
  CHAT_OUTLINE_LIST_WIDTH,
} from "./geometry";
import {
  computeOutlineListVirtualSlice,
  type ChatOutlinePrompt,
  type ChatOutlineTickRange,
} from "./model";
import { OutlineListRow } from "./outline-list-row";

export interface OutlineListPosition {
  left: number;
  top: number;
  height: number;
}

export interface OutlineListPopoverProps {
  prompts: readonly ChatOutlinePrompt[];
  activePromptIndex: number;
  hoveredRange: ChatOutlineTickRange | null;
  isFollowing: boolean;
  position: OutlineListPosition;
  scrollRef: RefObject<ScrollView | null>;
  scrollTopRef: RefObject<number>;
  initialScrollTop: number;
  targetScrollTop: number | null;
  scrollRequestKey: number;
  prefersReducedMotion: boolean;
  onPointerEnter: () => void;
  onPointerLeave: () => void;
  onSelectPrompt: (seq: number) => void;
  onDismiss: () => void;
}

export const OutlineListPopover = memo(function OutlineListPopover({
  prompts,
  activePromptIndex,
  hoveredRange,
  isFollowing,
  position,
  scrollRef,
  scrollTopRef,
  initialScrollTop,
  targetScrollTop,
  scrollRequestKey,
  prefersReducedMotion,
  onPointerEnter,
  onPointerLeave,
  onSelectPrompt,
  onDismiss,
}: OutlineListPopoverProps) {
  const layer = useOverlayLayer("floating");
  const [scrollTop, setScrollTop] = useState(initialScrollTop);
  const initialOffset = useRef({ x: 0, y: initialScrollTop }).current;

  const handleKeyDown = useCallback(
    (event: KeyboardInputEvent): boolean => {
      if (event.key !== "Escape") return false;
      event.preventDefault();
      event.stopPropagation();
      onDismiss();
      return true;
    },
    [onDismiss],
  );
  useOverlayRegistration({
    name: "paseo/chat-outline-list",
    keys: ["Escape"],
    active: true,
    layer,
    onKeyDown: handleKeyDown,
    manageFocus: false,
  });

  useEffect(() => {
    if (!isFollowing || targetScrollTop === null || scrollRequestKey === 0) return;
    if (Math.abs(scrollTopRef.current - targetScrollTop) < 1) return;
    scrollRef.current?.scrollTo({ y: targetScrollTop, animated: !prefersReducedMotion });
  }, [
    isFollowing,
    prefersReducedMotion,
    scrollRef,
    scrollRequestKey,
    scrollTopRef,
    targetScrollTop,
  ]);

  const handleScroll = useCallback(
    (event: NativeSyntheticEvent<NativeScrollEvent>) => {
      const next = event.nativeEvent.contentOffset.y;
      scrollTopRef.current = next;
      setScrollTop(next);
    },
    [scrollTopRef],
  );

  const slice = computeOutlineListVirtualSlice({
    scrollTop,
    viewportHeight: position.height,
    itemCount: prompts.length,
  });
  const contentStyle = useMemo(
    () => ({ height: slice.totalHeight + CHAT_OUTLINE_LIST_PADDING_Y * 2 }),
    [slice.totalHeight],
  );

  const rows = [];
  for (let index = slice.startIndex; index < slice.endIndex; index += 1) {
    const prompt = prompts[index];
    if (!prompt) continue;
    rows.push(
      <OutlineListRow
        key={prompt.seq}
        prompt={prompt}
        index={index}
        totalPrompts={prompts.length}
        isActive={index === activePromptIndex}
        isFollowing={isFollowing}
        isInHoveredRange={
          hoveredRange !== null && index >= hoveredRange.start && index < hoveredRange.end
        }
        onSelect={onSelectPrompt}
      />,
    );
  }

  return (
    <View
      testID="chat-outline-list"
      collapsable={false}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
      style={[styles.popover, position]}
    >
      <ScrollView
        ref={scrollRef}
        role="list"
        accessibilityLabel="Conversation prompts"
        testID="chat-outline-list-scroll"
        style={styles.scroller}
        contentContainerStyle={contentStyle}
        contentOffset={initialOffset}
        onScroll={handleScroll}
        scrollEventThrottle={1}
      >
        <View
          style={[
            styles.window,
            { top: CHAT_OUTLINE_LIST_PADDING_Y + slice.startIndex * CHAT_OUTLINE_LIST_ROW_HEIGHT },
          ]}
        >
          {rows}
        </View>
      </ScrollView>
    </View>
  );
});

const styles = StyleSheet.create((theme) => ({
  popover: {
    position: "absolute",
    zIndex: 3,
    width: CHAT_OUTLINE_LIST_WIDTH,
    backgroundColor: theme.colors.surface1,
    borderWidth: theme.borderWidth[1],
    borderColor: theme.colors.borderAccent,
    borderRadius: theme.borderRadius.lg,
    overflow: "hidden",
    ...theme.shadow.md,
  },
  scroller: {
    flex: 1,
  },
  window: {
    position: "absolute",
    left: 0,
    right: 0,
  },
}));
