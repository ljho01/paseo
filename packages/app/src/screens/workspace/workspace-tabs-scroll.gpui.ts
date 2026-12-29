import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import type { ScrollView } from "react-native";
import { useDragEdgeScroll } from "@/components/gpui-tab-drag";
import type { SortableInlineItemBounds } from "@/components/sortable-inline-list.types";
import type { HorizontalViewportRange } from "@/components/ui/horizontal-scroll-boundary";
import { getRevealScrollDelta } from "@/components/ui/scroll-reveal";
import type { WorkspaceTabsScrollHandle } from "./workspace-tabs-scroll";
import {
  resolveWorkspaceTabsWheelScroll,
  type WorkspaceTabsWheelScrollInput,
} from "./workspace-tabs-wheel-scroll-core";

const SETTLE_EPSILON = 1;
/** By then the layout of the commit that chose a tab has been reported. */
const LAYOUT_REPORT_FRAMES = 2;
const DELTA_MODE_LINE = 1;
/** What Chromium turns one line of a mouse wheel into on macOS, before the page sees the event. */
const WHEEL_LINE_PX = 40;

type WheelDelta = Pick<
  WorkspaceTabsWheelScrollInput,
  "deltaX" | "deltaY" | "deltaMode" | "shiftKey" | "ctrlKey"
>;

export interface WorkspaceTabsScrollController {
  sync(input: { enabled: boolean; activeTabKey: string | null; itemKeys: readonly string[] }): void;
  setViewport(range: HorizontalViewportRange): void;
  setContentWidth(width: number): void;
  setItemBounds(key: string, bounds: SortableInlineItemBounds): void;
  /** Ends the reveal of the chosen tab: a later layout change leaves the strip where it is. */
  settle(): void;
  /** Whether the wheel moved the strip. */
  wheel(delta: WheelDelta): boolean;
}

/** Owns tab bounds, observed viewport, and pending scroll target for GPUI overflow reveal. */
export function createWorkspaceTabsScrollController(
  scrollTo: (x: number) => boolean,
): WorkspaceTabsScrollController {
  let enabled = false;
  let activeTabKey: string | null = null;
  let observedViewport: HorizontalViewportRange = { x: 0, width: 0 };
  let contentWidth = 0;
  let pendingTarget: { key: string; x: number } | null = null;
  // Choosing a tab, or the strip starting to overflow, asks for one reveal. It follows the
  // measurements until they have settled, and waits for them when there are none yet.
  let revealDue = false;
  let settled = false;
  // Where the wheel has asked the strip to be. Scroll events arrive later than the next notch.
  let wheelOffset: number | null = null;
  const itemBounds = new Map<string, SortableInlineItemBounds>();

  function reveal(options: { force?: boolean } = {}): void {
    if (options.force) {
      pendingTarget = null;
    }
    if (!enabled || activeTabKey === null || !revealDue) {
      return;
    }
    const tab = itemBounds.get(activeTabKey);
    if (!tab || tab.width <= 0 || observedViewport.width <= 0) {
      return;
    }
    const delta = getRevealScrollDelta({
      itemStart: tab.x,
      itemEnd: tab.x + tab.width,
      viewportStart: observedViewport.x,
      viewportEnd: observedViewport.x + observedViewport.width,
    });
    if (delta === null) {
      pendingTarget = null;
      if (settled) revealDue = false;
      return;
    }
    const nextX = Math.max(0, observedViewport.x + delta);
    if (
      pendingTarget &&
      pendingTarget.key === activeTabKey &&
      Math.abs(pendingTarget.x - nextX) < SETTLE_EPSILON
    ) {
      return;
    }
    if (scrollTo(nextX)) {
      wheelOffset = null;
      pendingTarget = { key: activeTabKey, x: nextX };
      if (settled) revealDue = false;
    }
  }

  return {
    sync(input) {
      const liveKeys = new Set(input.itemKeys);
      for (const storedKey of itemBounds.keys()) {
        if (!liveKeys.has(storedKey)) {
          itemBounds.delete(storedKey);
        }
      }
      const tabChanged = activeTabKey !== input.activeTabKey;
      if (input.enabled && (tabChanged || !enabled)) {
        revealDue = true;
        settled = false;
      }
      enabled = input.enabled;
      activeTabKey = input.activeTabKey;
      if (!enabled) {
        observedViewport = { x: 0, width: 0 };
        pendingTarget = null;
        wheelOffset = null;
        revealDue = false;
        return;
      }
      reveal({ force: tabChanged });
    },

    setViewport(range) {
      const widthChanged = Math.abs(range.width - observedViewport.width) >= SETTLE_EPSILON;
      observedViewport = range;
      if (wheelOffset !== null && Math.abs(range.x - wheelOffset) < SETTLE_EPSILON) {
        wheelOffset = null;
      }
      if (widthChanged) {
        reveal({ force: true });
        return;
      }
      if (pendingTarget && Math.abs(range.x - pendingTarget.x) < SETTLE_EPSILON) {
        pendingTarget = null;
      }
    },

    setContentWidth(width) {
      contentWidth = width;
    },

    wheel(delta) {
      if (!enabled) return false;
      const lines = delta.deltaMode === DELTA_MODE_LINE;
      const result = resolveWorkspaceTabsWheelScroll({
        ...delta,
        deltaY: lines ? delta.deltaY * WHEEL_LINE_PX : delta.deltaY,
        deltaMode: lines ? 0 : delta.deltaMode,
        scrollLeft: wheelOffset ?? observedViewport.x,
        scrollWidth: contentWidth,
        clientWidth: observedViewport.width,
      });
      if (!result.handled || !scrollTo(result.scrollLeft)) return false;
      wheelOffset = result.scrollLeft;
      pendingTarget = null;
      revealDue = false;
      return true;
    },

    setItemBounds(key, bounds) {
      const previous = itemBounds.get(key);
      itemBounds.set(key, bounds);
      if (key === activeTabKey) {
        const boundsChanged =
          !previous || previous.x !== bounds.x || previous.width !== bounds.width;
        reveal({ force: boundsChanged });
      }
    },

    settle() {
      settled = true;
      const measured = activeTabKey !== null && itemBounds.has(activeTabKey);
      if (measured && observedViewport.width > 0) revealDue = false;
    },
  };
}

/**
 * Scroll the overflowing tab strip on GPUI to a newly active tab, or on a vertical wheel.
 * Uses the boundary's single measured viewport range and `ScrollView.scrollTo`
 * since GPUI has no DOM `querySelector` or `measureLayout`.
 */
export function useWorkspaceTabsScroll(
  enabled: boolean,
  activeTabKey: string | null,
  itemKeys: readonly string[],
): WorkspaceTabsScrollHandle {
  const ref = useRef<ScrollView>(null);
  const controllerRef = useRef<WorkspaceTabsScrollController | null>(null);
  if (controllerRef.current === null) {
    controllerRef.current = createWorkspaceTabsScrollController((x) => {
      const scroller = ref.current;
      if (!scroller) {
        return false;
      }
      scroller.scrollTo({ x, animated: false });
      return true;
    });
  }
  const controller = controllerRef.current;
  useDragEdgeScroll(ref, enabled);

  useLayoutEffect(() => {
    controller.sync({ enabled, activeTabKey, itemKeys });
  }, [activeTabKey, controller, enabled, itemKeys]);

  useEffect(() => {
    let framesLeft = LAYOUT_REPORT_FRAMES;
    let frame = requestAnimationFrame(function countDown() {
      framesLeft -= 1;
      if (framesLeft > 0) frame = requestAnimationFrame(countDown);
      else controller.settle();
    });
    return () => cancelAnimationFrame(frame);
  }, [activeTabKey, controller, enabled]);

  const onViewportChange = useCallback(
    (range: HorizontalViewportRange) => {
      controller.setViewport(range);
    },
    [controller],
  );

  const onItemLayout = useCallback(
    (key: string, bounds: SortableInlineItemBounds) => {
      controller.setItemBounds(key, bounds);
    },
    [controller],
  );

  return useMemo(
    () => ({
      ref,
      onViewportChange,
      onContentWidthChange: controller.setContentWidth,
      onItemLayout,
      wheelProps: {
        onWheel: (event: { nativeEvent: WheelDelta; preventDefault: () => void }) => {
          if (controller.wheel(event.nativeEvent)) event.preventDefault();
        },
      },
    }),
    [controller, onItemLayout, onViewportChange],
  );
}
