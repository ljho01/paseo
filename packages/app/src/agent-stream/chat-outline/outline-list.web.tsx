import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactElement,
  type RefObject,
  type UIEvent,
} from "react";
import { createPortal } from "react-dom";
import { View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { ActionScope } from "@/actions";
import { useOverlayRegistration, type KeyboardInputEvent } from "@/keyboard";
import { getOverlayRoot, OverlayLayerProvider, useOverlayLayer } from "@/lib/overlay-root";
import { inlineUnistylesStyle } from "@/styles/unistyles-inline-style";
import {
  CHAT_OUTLINE_LIST_HEIGHT,
  CHAT_OUTLINE_LIST_PADDING_Y,
  CHAT_OUTLINE_LIST_ROW_HEIGHT,
  CHAT_OUTLINE_LIST_WIDTH,
} from "./geometry";
import {
  computeOutlineListPopoverPosition,
  computeOutlineListVirtualSlice,
  type ChatOutlinePrompt,
  type ChatOutlineTickRange,
} from "./model";
import { OutlineListRow } from "./outline-list-row";

const SCROLL_CONTAINER_STYLE: CSSProperties = {
  width: "100%",
  height: "100%",
  overflowY: "auto",
  overflowX: "hidden",
  overscrollBehavior: "contain",
};

const LIST_PADDING_STYLE: CSSProperties = {
  paddingTop: CHAT_OUTLINE_LIST_PADDING_Y,
  paddingBottom: CHAT_OUTLINE_LIST_PADDING_Y,
};

export interface OutlineListPopoverProps {
  prompts: readonly ChatOutlinePrompt[];
  activePromptIndex: number;
  hoveredRange: ChatOutlineTickRange | null;
  isFollowing: boolean;
  anchorRailRef: RefObject<View | null>;
  listRef: RefObject<View | null>;
  scrollContainerRef: RefObject<HTMLDivElement | null>;
  initialScrollTop: number;
  targetScrollTop: number | null;
  scrollRequestKey: number;
  prefersReducedMotion: boolean;
  onPointerEnter: () => void;
  onPointerLeave: () => void;
  onMeasuredHeight?: (height: number) => void;
  onSelectPrompt: (seq: number) => void;
  onDismiss: () => void;
}

export const OutlineListPopover = memo(function OutlineListPopover({
  prompts,
  activePromptIndex,
  hoveredRange,
  isFollowing,
  anchorRailRef,
  listRef,
  scrollContainerRef,
  initialScrollTop,
  targetScrollTop,
  scrollRequestKey,
  prefersReducedMotion,
  onPointerEnter,
  onPointerLeave,
  onMeasuredHeight,
  onSelectPrompt,
  onDismiss,
}: OutlineListPopoverProps) {
  const floatingLayer = useOverlayLayer("floating");
  const [scrollTop, setScrollTop] = useState(initialScrollTop);
  const [position, setPosition] = useState<{ left: number; top: number; height: number }>({
    left: -9999,
    top: -9999,
    height: CHAT_OUTLINE_LIST_HEIGHT,
  });
  const didApplyInitialScrollRef = useRef(false);

  const handleKeyDown = useCallback(
    (event: KeyboardInputEvent): boolean => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onDismiss();
        return true;
      }
      return false;
    },
    [onDismiss],
  );

  const overlayHandle = useOverlayRegistration({
    name: "paseo/chat-outline-list",
    keys: ["Escape"],
    active: true,
    layer: floatingLayer,
    onKeyDown: handleKeyDown,
    manageFocus: false,
  });

  const setPopoverRef = useCallback(
    (node: View | null) => {
      listRef.current = node;
      overlayHandle.ref(node);
    },
    [listRef, overlayHandle],
  );

  const measurePosition = useCallback(() => {
    const railElement = anchorRailRef.current as unknown as HTMLElement | null;
    if (!railElement) return;
    const railRect = railElement.getBoundingClientRect();
    const viewportElement = railElement.parentElement;
    const viewportRect = viewportElement
      ? viewportElement.getBoundingClientRect()
      : { top: 0, bottom: window.innerHeight, right: window.innerWidth };
    const next = computeOutlineListPopoverPosition({ railRect, viewportRect });
    setPosition((current) => {
      if (
        current.left === next.left &&
        current.top === next.top &&
        current.height === next.height
      ) {
        return current;
      }
      return next;
    });
    onMeasuredHeight?.(next.height);
  }, [anchorRailRef, onMeasuredHeight]);

  useLayoutEffect(() => {
    measurePosition();
    window.addEventListener("resize", measurePosition);
    const railElement = anchorRailRef.current as unknown as HTMLElement | null;
    const viewportElement = railElement?.parentElement ?? null;
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined" && (railElement || viewportElement)) {
      observer = new ResizeObserver(measurePosition);
      if (railElement) observer.observe(railElement);
      if (viewportElement) observer.observe(viewportElement);
    }
    return () => {
      window.removeEventListener("resize", measurePosition);
      observer?.disconnect();
    };
  }, [anchorRailRef, measurePosition, prompts.length]);

  useEffect(() => {
    const handleOutsidePointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      const listElement = listRef.current as unknown as HTMLElement | null;
      const railElement = anchorRailRef.current as unknown as HTMLElement | null;
      if (listElement?.contains(target) || railElement?.contains(target)) {
        return;
      }
      onDismiss();
    };
    document.addEventListener("pointerdown", handleOutsidePointerDown, true);
    return () => document.removeEventListener("pointerdown", handleOutsidePointerDown, true);
  }, [anchorRailRef, listRef, onDismiss]);

  useLayoutEffect(() => {
    const scroller = scrollContainerRef.current;
    if (!scroller || didApplyInitialScrollRef.current) return;
    didApplyInitialScrollRef.current = true;
    scroller.scrollTop = initialScrollTop;
    setScrollTop(scroller.scrollTop);
  }, [initialScrollTop, scrollContainerRef]);

  useEffect(() => {
    const scroller = scrollContainerRef.current;
    if (!scroller || !isFollowing || targetScrollTop === null || scrollRequestKey === 0) return;
    if (Math.abs(scroller.scrollTop - targetScrollTop) < 1) return;
    if (typeof scroller.scrollTo === "function") {
      scroller.scrollTo({
        top: targetScrollTop,
        behavior: prefersReducedMotion ? "auto" : "smooth",
      });
    } else {
      scroller.scrollTop = targetScrollTop;
    }
  }, [isFollowing, prefersReducedMotion, scrollContainerRef, scrollRequestKey, targetScrollTop]);

  const handleScroll = useCallback((event: UIEvent<HTMLDivElement>) => {
    setScrollTop(event.currentTarget.scrollTop);
  }, []);

  const slice = useMemo(
    () =>
      computeOutlineListVirtualSlice({
        scrollTop,
        viewportHeight: position.height,
        itemCount: prompts.length,
      }),
    [position.height, prompts.length, scrollTop],
  );

  const visibleRows = useMemo(() => {
    const rows: ReactElement[] = [];
    for (let index = slice.startIndex; index < slice.endIndex; index += 1) {
      const prompt = prompts[index];
      if (!prompt) continue;
      const isInHoveredRange =
        hoveredRange !== null && index >= hoveredRange.start && index < hoveredRange.end;
      rows.push(
        <OutlineListRow
          key={prompt.seq}
          prompt={prompt}
          index={index}
          totalPrompts={prompts.length}
          isActive={index === activePromptIndex}
          isFollowing={isFollowing}
          isInHoveredRange={isInHoveredRange}
          onSelect={onSelectPrompt}
        />,
      );
    }
    return rows;
  }, [
    activePromptIndex,
    hoveredRange,
    isFollowing,
    onSelectPrompt,
    prompts,
    slice.endIndex,
    slice.startIndex,
  ]);

  const spacerStyle = useMemo<CSSProperties>(
    () => ({ position: "relative", height: slice.totalHeight }),
    [slice.totalHeight],
  );
  const windowStyle = useMemo<CSSProperties>(
    () => ({
      position: "absolute",
      top: slice.startIndex * CHAT_OUTLINE_LIST_ROW_HEIGHT,
      left: 0,
      right: 0,
    }),
    [slice.startIndex],
  );

  const content = (
    <OverlayLayerProvider layer={floatingLayer}>
      <ActionScope activation={overlayHandle.actionScope}>
        <View
          ref={setPopoverRef}
          testID="chat-outline-list"
          collapsable={false}
          onPointerEnter={onPointerEnter}
          onPointerLeave={onPointerLeave}
          style={[
            styles.popover,
            inlineUnistylesStyle({
              left: position.left,
              top: position.top,
              height: position.height,
              zIndex: floatingLayer,
            }),
          ]}
        >
          <div
            ref={scrollContainerRef}
            role="listbox"
            aria-label="Conversation prompts"
            style={SCROLL_CONTAINER_STYLE}
            onScroll={handleScroll}
            data-testid="chat-outline-list-scroll"
          >
            <div style={LIST_PADDING_STYLE}>
              <div style={spacerStyle}>
                <div style={windowStyle}>{visibleRows}</div>
              </div>
            </div>
          </div>
        </View>
      </ActionScope>
    </OverlayLayerProvider>
  );

  if (typeof document === "undefined") {
    return null;
  }
  return createPortal(content, getOverlayRoot());
});

const styles = StyleSheet.create((theme) => ({
  popover: {
    position: "absolute",
    width: CHAT_OUTLINE_LIST_WIDTH,
    backgroundColor: theme.colors.surface1,
    borderWidth: theme.borderWidth[1],
    borderColor: theme.colors.borderAccent,
    borderRadius: theme.borderRadius.lg,
    overflow: "hidden",
    pointerEvents: "auto",
    ...theme.shadow.md,
  },
}));
