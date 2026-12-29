import {
  type ReactElement,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  View,
  type LayoutChangeEvent,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  type ScrollView,
  type ScrollViewProps,
  type ViewStyle,
} from "react-native";
import {
  LegendList,
  type LegendListRef,
  type LegendListRenderItemProps,
} from "@legendapp/list/react-native";
import { withUnistyles } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import { AnnotationMarkers } from "@/plugins/annotations/layer.gpui";
import { LoadingSpinner } from "@/components/ui/loading-spinner";
import { Button } from "@/components/ui/button";
import { useRetainedPanelActive } from "@/components/retained-panel";
import { useChatColumnRailStyle } from "@/chat-rail";
import { useStableEvent } from "@/hooks/use-stable-event";
import { useNativeSplashHold } from "@/native-splash";
import { useCenterRegionLayout } from "@/shell-layout";
import type { Theme } from "@/styles/theme";
import { getStreamItemMessageId, type StreamItem } from "@/types/stream";
import { afterPaintScheduler } from "@/utils/after-paint-scheduler";
import { useChatFindSelectedMessageId } from "./chat-find";
import {
  createFollowOutput,
  distanceFromContentEnd,
  FOLLOW_OUTPUT_END_PX,
  type FollowOutputGeometry,
} from "./follow-output";
import { useRevisedHistoryRows } from "./history-row-revision";
import {
  isHistoryStartLoadingOperation,
  isHistoryStartVisible,
  isNativeHistoryVisible,
  type HistoryStartPaginationInput,
} from "./history-start-pagination";
import {
  createHistoryStartSettleScheduler,
  type HistoryStartSettleScheduler,
} from "./history-start-settle-scheduler";
import { createInitialDrawDistanceExpansion } from "./initial-draw-distance";
import { estimateInitialStreamItemHeight } from "./initial-row-estimate";
import {
  createEndHoldDistance,
  createNativeDisclosureHold,
  disclosureAnchor,
  type EndHoldDistance,
} from "./native-disclosure-hold";
import type { EndPinMode } from "./native-end-pin";
import { EndPinnedScrollView } from "./native-end-pin.gpui";
import { createNewRowEstimates } from "./new-row-estimates";
import type {
  DisclosureTriggerEdge,
  StreamRenderInput,
  StreamStrategy,
  StreamViewportHandle,
} from "./strategy";
import { createStreamStrategy } from "./strategy";
import {
  computeEstimatedNativeListSize,
  resolveNativeReplacementIndex,
  RowLayoutSync,
  type RowLayoutSyncRegistry,
} from "./strategy-native";
import { useStreamTopOverlayInset } from "./top-overlay";
import { useHistoryStartPagination } from "./use-history-start-pagination";
import { useKeyboardScroll } from "./use-keyboard-scroll.gpui";
import { useScrollToMessage } from "./use-scroll-to-message.gpui";

// The list of the GPUI desktop app: the phone's LegendList with the desktop app's behaviour
// (strategy-web.tsx). Short chats start at the top, any scroll up leaves the end, reaching it
// resumes following, and jumps are immediate.
const HISTORY_START_SLOT_HEIGHT_PX = 32;
const CONTENT_PADDING_PX = 16;
const COMPACT_GUTTER_PX = 8;
const NEAR_BOTTOM_PX = 64;
const READING_LINE_PX = 8;
const HISTORY_START_SETTLE_FRAMES = 2;
const HISTORY_START_SETTLE_MAX_PASSES = 24;
// Only the rows of the viewport mount before the first paint; the scroll reserve follows it.
const INITIAL_DRAW_DISTANCE_PX = 100;
const DRAW_DISTANCE_PX = 2000;
const ESTIMATED_ITEM_SIZE_PX = 220;
const DISCLOSURE_QUIET_FRAMES = 2;

const ThemedLoadingSpinner = withUnistyles(LoadingSpinner);
const foregroundMutedColorMapping = (theme: Theme) => ({
  color: theme.colors.foregroundMuted,
});
const viewportStyle: ViewStyle = { flex: 1, minWidth: 0, minHeight: 0 };
const historyStartSlotStyle: ViewStyle = {
  alignItems: "center",
  justifyContent: "center",
  height: HISTORY_START_SLOT_HEIGHT_PX,
  flexShrink: 0,
};

function keyExtractor(item: StreamItem): string {
  return item.id;
}

function windowTop(view: View | null): number | null {
  let top: number | null = null;
  view?.measureInWindow((_x, y) => {
    top = y;
  });
  return top;
}

function InitialDrawDistanceExpansion({ schedule }: { schedule: () => () => void }) {
  useLayoutEffect(schedule, [schedule]);
  return null;
}

function GpuiStreamViewport(props: StreamRenderInput & { isMobileBreakpoint: boolean }) {
  const {
    agentId,
    segments,
    historyRowRevision,
    liveHeadRowRevision,
    readingRowReplacements,
    renderers,
    listEmptyComponent,
    pluginFooters,
    viewportRef,
    routeBottomAnchorRequest,
    isAuthoritativeHistoryReady,
    isInitialHistoryLoading,
    revealInitialHistory,
    suppressInitialHide,
    onInitialHistoryVisibilityChange,
    onNearBottomChange,
    onReadingPositionChange,
    onNearHistoryStart,
    isLoadingOlderHistory,
    hasOlderHistory,
    olderHistoryProgressKey,
    scrollEnabled,
    listStyle,
    baseListContentContainerStyle,
    contentMaxWidth,
    bottomOverlayInset = 0,
    isMobileBreakpoint,
  } = props;
  const { t } = useTranslation();
  const isActive = useRetainedPanelActive();
  const { renderHistoryMountedRow, renderLiveHeadRow, renderLiveAuxiliary } = renderers;
  const topOverlayInset = useStreamTopOverlayInset();
  const chatColumnRailStyle = useChatColumnRailStyle();
  const contentStart = topOverlayInset + CONTENT_PADDING_PX + HISTORY_START_SLOT_HEIGHT_PX;
  const centerLayout = useCenterRegionLayout();
  const estimatedListSize = useMemo(
    () => computeEstimatedNativeListSize(centerLayout),
    [centerLayout],
  );
  const [drawDistance, setDrawDistance] = useState(INITIAL_DRAW_DISTANCE_PX);
  const [drawDistanceExpansion] = useState(() =>
    createInitialDrawDistanceExpansion(
      {
        requestFrame: (callback) => requestAnimationFrame(callback),
        cancelFrame: (id) => cancelAnimationFrame(id),
      },
      () => setDrawDistance(DRAW_DISTANCE_PX),
    ),
  );
  const listRef = useRef<LegendListRef>(null);
  const [isListPlaced, setIsListPlaced] = useState(false);
  const isListPlacedRef = useRef(false);
  const cancelPlacedCommitRef = useRef<(() => void) | null>(null);
  useEffect(() => () => cancelPlacedCommitRef.current?.(), []);
  const geometryRef = useRef<FollowOutputGeometry>({
    offsetY: 0,
    contentHeight: 0,
    viewportHeight: 0,
  });
  const readGeometry = useCallback(() => geometryRef.current, []);
  const historyStartReadyRef = useRef(false);
  const historyStartSettleSchedulerRef = useRef<HistoryStartSettleScheduler | null>(null);

  const historyItems = useMemo(
    () =>
      segments.historyVirtualized.length === 0
        ? segments.historyMounted
        : [...segments.historyVirtualized, ...segments.historyMounted],
    [segments.historyMounted, segments.historyVirtualized],
  );
  const historyRows = useRevisedHistoryRows(historyItems, historyRowRevision);
  // A live row keeps its id, container and measured size when it moves into history. The fresh
  // identity re-renders every live row, which is how they pick up neighbour and expansion changes.
  const liveRows = useMemo(() => {
    void liveHeadRowRevision;
    return segments.liveHead.map((item) => ({ ...item }));
  }, [segments.liveHead, liveHeadRowRevision]);
  const liveRowIds = useMemo(() => new Set(liveRows.map((item) => item.id)), [liveRows]);
  const [newRowEstimates] = useState(() => createNewRowEstimates<StreamItem>());
  const rows = useMemo(() => {
    const nextRows = [...historyRows, ...liveRows];
    newRowEstimates.noteRows(nextRows);
    return nextRows;
  }, [newRowEstimates, historyRows, liveRows]);
  const rowIndexById = useMemo(() => new Map(rows.map((item, index) => [item.id, index])), [rows]);
  const getEstimatedItemSize = useStableEvent(
    (item: StreamItem) =>
      newRowEstimates.estimate(item) ??
      estimateInitialStreamItemHeight(
        item,
        Math.min(estimatedListSize.width, contentMaxWidth ?? estimatedListSize.width),
      ),
  );

  const [followState, setFollowState] = useState<"following" | "detached" | "held">("following");
  const [followOutput] = useState(() => createFollowOutput(setFollowState));

  // The first row whose bottom clears the reading line, as on web.
  const findReadingRowId = useStableEvent((): string | null => {
    const state = listRef.current?.getState();
    if (!state || rows.length === 0) return null;
    const readingLine = geometryRef.current.offsetY - contentStart + READING_LINE_PX;
    let index = Math.min(Math.max(0, state.start), rows.length - 1);
    while (index > 0 && (state.positionAtIndex(index) ?? 0) > readingLine) index -= 1;
    while (index < rows.length - 1) {
      const nextTop = state.positionAtIndex(index + 1);
      if (nextTop === undefined || nextTop > readingLine) break;
      index += 1;
    }
    return rows[index]?.id ?? null;
  });
  const reportReadingPosition = useStableEvent(() => {
    if (!isActive || !isListPlacedRef.current || !onReadingPositionChange) return;
    onReadingPositionChange(findReadingRowId());
  });

  const publishNearBottom = useStableEvent(() => {
    // Before placement the offset is still 0 under full content.
    if (!isListPlacedRef.current) return;
    onNearBottomChange(
      followOutput.state() === "following" ||
        distanceFromContentEnd(geometryRef.current) <= NEAR_BOTTOM_PX,
    );
  });

  const nativeScrollView = useCallback(
    () => listRef.current?.getNativeScrollRef() as ScrollView | undefined,
    [],
  );
  // Where the last jump sent the list. A scroll event anywhere else is the reader's own scroll.
  const jumpOffsetRef = useRef<number | null>(null);
  const waitingJumpRef = useRef<object | null>(null);
  // Jumps go through LegendList. For a moment after rows were put in above, it does not believe a
  // scroll event from far away and keeps the rows of the place it knows, but it lets its own jumps
  // wait that long.
  const trackJump = useStableEvent((offsetY: number, arrival: Promise<void>) => {
    const { contentHeight, viewportHeight } = geometryRef.current;
    const target = Math.min(Math.max(0, offsetY), Math.max(0, contentHeight - viewportHeight));
    const jump = {};
    const land = () => {
      if (waitingJumpRef.current !== jump) return;
      waitingJumpRef.current = null;
      jumpOffsetRef.current = target;
    };
    waitingJumpRef.current = jump;
    jumpOffsetRef.current = null;
    void arrival.then(land);
    const scroll = listRef.current?.getState().scroll;
    if (scroll === undefined || Math.abs(scroll - target) > FOLLOW_OUTPUT_END_PX) return;
    // It did not have to wait. The scroll event comes later.
    land();
    geometryRef.current = { ...geometryRef.current, offsetY: target };
  });
  const scrollToOffset = useStableEvent((offset: number) => {
    const arrival = listRef.current?.scrollToOffset({ offset, animated: false });
    if (arrival) trackJump(offset, arrival);
  });
  const rowTop = useStableEvent((index: number) => {
    const position = listRef.current?.getState().positionAtIndex(index);
    return position === undefined ? undefined : contentStart + position;
  });
  const { isJumpSettling, noteUserScroll, scrollToMessage } = useScrollToMessage({
    active: isActive,
    rows,
    readGeometry,
    rowTop,
    isJumpWaiting: () => waitingJumpRef.current !== null,
    scrollToRow: (index, topInset) => {
      const arrival = listRef.current?.scrollToIndex({
        index,
        animated: false,
        viewPosition: 0,
        viewOffset: topInset,
      });
      if (arrival) trackJump((rowTop(index) ?? 0) - topInset, arrival);
    },
    scrollToOffset,
    onJump: () => {
      cancelDisclosureHold();
      followOutput.detach();
      onNearBottomChange(false);
    },
  });

  // Rectangles lag behind the UI thread's scroll, but two inside the content lag alike.
  const viewportViewRef = useRef<View>(null);
  const contentTopRef = useRef<View>(null);
  const measureViewTop = useStableEvent((view: View) => {
    const viewTop = windowTop(view);
    const contentTop = windowTop(contentTopRef.current);
    if (viewTop === null || contentTop === null) return null;
    return (
      viewTop - contentTop + topOverlayInset + CONTENT_PADDING_PX - geometryRef.current.offsetY
    );
  });
  // Every row of the message chat find is on stays mounted, so its occurrences can be counted.
  const findMessageId = useChatFindSelectedMessageId();
  const alwaysRender = useMemo(
    () =>
      findMessageId === null
        ? undefined
        : {
            keys: rows
              .filter((item) => getStreamItemMessageId(item) === findMessageId)
              .map(keyExtractor),
          },
    [findMessageId, rows],
  );

  const getHistoryStartPaginationInput = useStableEvent((): HistoryStartPaginationInput | null => {
    const geometry = geometryRef.current;
    if (!isActive || !isListPlacedRef.current || geometry.viewportHeight <= 0) return null;
    const isUnderfilled =
      geometry.contentHeight - contentStart - CONTENT_PADDING_PX < geometry.viewportHeight;
    return {
      distanceFromHistoryStart: geometry.offsetY,
      isUnderfilled,
      hasOlderHistory,
      isLoadingOlderHistory,
      isReady:
        isAuthoritativeHistoryReady &&
        (historyStartReadyRef.current || !isUnderfilled) &&
        !isJumpSettling(),
      progressKey: olderHistoryProgressKey,
    };
  });
  const { state: historyStartPaginationState, controller: historyStartPagination } =
    useHistoryStartPagination({
      initiallyVisible: !isInitialHistoryLoading,
      read: getHistoryStartPaginationInput,
      load: async () => onNearHistoryStart(),
      scheduleSettle: () => scheduleHistoryStartSettle(),
    });
  const evaluateHistoryStart = useStableEvent(() => historyStartPagination.update());
  const rearmHistoryStart = useStableEvent(() => historyStartPagination.rearm());
  const isHistoryStartSettling = useStableEvent(
    () => historyStartPagination.state.status === "settling",
  );
  const finishInitialFill = useStableEvent(() => historyStartPagination.reveal());
  const scheduleHistoryStartSettle = useStableEvent(() => {
    historyStartSettleSchedulerRef.current ??= createHistoryStartSettleScheduler({
      settleFrames: HISTORY_START_SETTLE_FRAMES,
      maxPasses: HISTORY_START_SETTLE_MAX_PASSES,
      requestFrame: requestAnimationFrame,
      cancelFrame: cancelAnimationFrame,
      isSettling: () => isHistoryStartSettling(),
      isLoading: () => getHistoryStartPaginationInput()?.isLoadingOlderHistory === true,
      onSettle: () => historyStartPagination.settle(),
    });
    historyStartSettleSchedulerRef.current.schedule();
  });
  const disposeHistoryStart = useStableEvent(() => historyStartPagination.dispose());
  useEffect(() => {
    const frame = requestAnimationFrame(() => {
      historyStartReadyRef.current = true;
      evaluateHistoryStart();
    });
    return () => {
      cancelAnimationFrame(frame);
      disposeHistoryStart();
      historyStartSettleSchedulerRef.current?.cancel();
      historyStartSettleSchedulerRef.current = null;
    };
  }, [disposeHistoryStart, evaluateHistoryStart]);
  useEffect(() => {
    if (revealInitialHistory) finishInitialFill();
  }, [finishInitialFill, revealInitialHistory]);

  const lastReportedVisibilityRef = useRef<{ agentId: string; visible: boolean } | null>(null);
  const reportInitialHistoryVisibility = useStableEvent(() => {
    const visible = isNativeHistoryVisible(
      isListPlacedRef.current,
      historyStartPagination.state.visible,
      Boolean(revealInitialHistory),
    );
    const previous = lastReportedVisibilityRef.current;
    if (previous?.agentId === agentId && previous.visible === visible) return;
    lastReportedVisibilityRef.current = { agentId, visible };
    onInitialHistoryVisibilityChange?.(visible);
  });
  const historyStartVisible = isHistoryStartVisible(
    historyStartPaginationState.visible,
    Boolean(revealInitialHistory),
  );
  useLayoutEffect(() => {
    reportInitialHistoryVisibility();
  }, [agentId, historyStartVisible, isListPlaced, reportInitialHistoryVisibility]);

  // Disclosure holds work as on the phone (docs/agent-stream-disclosure.md): the held row's top or
  // bottom stays in place until the list has measured the change.
  const [rowLayoutSyncRegistry] = useState<RowLayoutSyncRegistry>(() => new Map());
  const [endHold, setEndHold] = useState<{ rowId: string; distance: EndHoldDistance } | null>(null);
  const releaseDisclosure = useStableEvent(() => {
    const distance = endHold
      ? endHold.distance.current()
      : distanceFromContentEnd(geometryRef.current);
    setEndHold(null);
    followOutput.release({ isAtEnd: distance <= FOLLOW_OUTPUT_END_PX });
  });
  const [disclosureHold] = useState(() =>
    createNativeDisclosureHold({
      quietFrames: DISCLOSURE_QUIET_FRAMES,
      requestFrame: requestAnimationFrame,
      cancelFrame: cancelAnimationFrame,
      onRelease: releaseDisclosure,
    }),
  );
  const cancelDisclosureHold = useStableEvent(() => {
    disclosureHold.cancel();
    setEndHold(null);
    if (followOutput.state() === "held") followOutput.detach();
  });
  useEffect(() => () => disclosureHold.cancel(), [disclosureHold]);
  const holdRow = useStableEvent(
    (rowId: string, apply: () => void, triggerEdge: DisclosureTriggerEdge) => {
      const applyAndMeasure = () => {
        apply();
        rowLayoutSyncRegistry.get(rowId)?.();
      };
      if (triggerEdge === "bottom" && followOutput.state() === "following") {
        applyAndMeasure();
        return;
      }
      const anchor = disclosureAnchor(rows, rowId, triggerEdge);
      followOutput.hold();
      if (anchor.kind === "row" || !isListPlacedRef.current) {
        setEndHold(null);
        disclosureHold.hold(anchor);
        applyAndMeasure();
        return;
      }
      setEndHold({
        rowId,
        distance: createEndHoldDistance(distanceFromContentEnd(geometryRef.current)),
      });
      disclosureHold.holdNextFrame(
        () => disclosureAnchor(rows, rowId, triggerEdge),
        (latestAnchor) => {
          if (latestAnchor.kind === "row") setEndHold(null);
          applyAndMeasure();
        },
      );
    },
  );
  const handleItemSizeChanged = useStableEvent((info: { size: number; itemData: StreamItem }) => {
    newRowEstimates.noteMeasured(info.itemData, info.size);
    disclosureHold.noteItemSizeChanged();
  });
  // The row being read keeps its top when rows change size, as on web. Without a choice LegendList
  // keeps the first row that is fully in view.
  const readingRowIdRef = useRef<string | null>(null);
  const shouldRestorePosition = useStableEvent((item: StreamItem) => {
    const heldRowId = disclosureHold.anchorRowId();
    if (heldRowId !== null) return item.id === heldRowId;
    const readingRowId = readingRowIdRef.current;
    return readingRowId === null || !rowIndexById.has(readingRowId) || item.id === readingRowId;
  });

  const isEndHeld =
    endHold !== null && disclosureAnchor(rows, endHold.rowId, "bottom").kind === "end";
  const isEndPinned = followState === "following" || isEndHeld;
  let endPinMode: EndPinMode = "off";
  if (isEndPinned) endPinMode = isListPlaced ? "following" : "initial";
  // A hold keeps one row in place, so the scroll view must not take the end for the reader's own.
  const repinToEnd = followState !== "held";
  const maintainVisibleContentPosition = useMemo(
    () => (isEndPinned ? false : { data: true, size: true, shouldRestorePosition }),
    [isEndPinned, shouldRestorePosition],
  );
  // A new identity re-renders LegendList's scroll component, which is how the pin follows the mode.
  const renderScrollComponent = useCallback(
    (scrollProps: ScrollViewProps) => (
      <EndPinnedScrollView {...scrollProps} endPinMode={endPinMode} repinToEnd={repinToEnd} />
    ),
    [endPinMode, repinToEnd],
  );

  // The rows at the end have to mount before the offset moves there, so a far jump waits for the
  // commit that projects them. The command takes a pin the reader released in the meantime.
  const [endJump, setEndJump] = useState(0);
  const jumpToEnd = useStableEvent(() => {
    cancelDisclosureHold();
    listRef.current?.cancelScroll();
    followOutput.follow();
    onNearBottomChange(true);
    setEndJump((revision) => revision + 1);
  });
  useLayoutEffect(() => {
    if (endJump > 0) nativeScrollView()?.scrollToEnd({ animated: false });
  }, [endJump, nativeScrollView]);

  const keyboardScrollProps = useKeyboardScroll({
    readGeometry,
    scrollTo: (offsetY) => {
      cancelDisclosureHold();
      noteUserScroll();
      nativeScrollView()?.scrollTo({ y: offsetY, animated: true });
    },
    scrollToEnd: jumpToEnd,
  });

  // A newly routed agent, or one whose history just arrived, opens at its end.
  const hasRouteRequest = routeBottomAnchorRequest !== null;
  const activationKey = routeBottomAnchorRequest?.requestKey ?? agentId;
  const isActivationReady = !hasRouteRequest || isAuthoritativeHistoryReady;
  const handleActivation = useStableEvent(() => {
    if (!isActive || !isActivationReady || !isListPlacedRef.current) return;
    if (hasRouteRequest && followOutput.state() !== "following") return;
    jumpToEnd();
  });
  useLayoutEffect(() => {
    handleActivation();
  }, [activationKey, isActivationReady, handleActivation]);

  useEffect(() => {
    const handle: StreamViewportHandle = {
      focus: () => viewportViewRef.current?.focus(),
      measureViewTop,
      scrollToBottom: jumpToEnd,
      // The end pin follows a viewport that changes size in the same frame.
      prepareForViewportChange: () => undefined,
      holdRow,
      scrollToMessage,
    };
    viewportRef.current = handle;
    return () => {
      if (viewportRef.current === handle) viewportRef.current = null;
    };
  }, [holdRow, jumpToEnd, measureViewTop, scrollToMessage, viewportRef]);

  const lastReadingAnchorRef = useRef<{ key: string; offset: number } | null>(null);
  const noteReadingAnchor = useStableEvent(() => {
    lastReadingAnchorRef.current =
      isEndPinned || !isListPlacedRef.current
        ? null
        : (listRef.current?.anchorVisibleContent({ hold: false }) ?? null);
  });
  // LegendList keeps the first visible row in place by its key. When history folding replaces that
  // row, the reader follows the row that now stands for it.
  useLayoutEffect(() => {
    if (!isEndPinned && isListPlacedRef.current && disclosureHold.anchorRowId() === null) {
      const targetIndex = resolveNativeReplacementIndex(
        lastReadingAnchorRef.current?.key,
        rowIndexById,
        readingRowReplacements,
      );
      if (targetIndex !== undefined) {
        void listRef.current?.scrollToIndex({
          index: targetIndex,
          animated: false,
          viewPosition: 0,
        });
      }
    }
    noteReadingAnchor();
  }, [disclosureHold, isEndPinned, noteReadingAnchor, readingRowReplacements, rowIndexById]);

  useEffect(() => {
    publishNearBottom();
  }, [followState, publishNearBottom]);
  useEffect(() => {
    reportReadingPosition();
  }, [isActive, isListPlaced, reportReadingPosition, rows]);

  const handleScroll = useStableEvent((event: NativeSyntheticEvent<NativeScrollEvent>) => {
    const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
    // A tab behind another one is laid out with no size.
    if (layoutMeasurement.height <= 0) return;
    const previous = geometryRef.current;
    const geometry = {
      offsetY: contentOffset.y,
      contentHeight: contentSize.height,
      viewportHeight: layoutMeasurement.height,
    };
    geometryRef.current = geometry;
    // Placement scrolls to an estimated end first; that is not the reader leaving it.
    if (!isListPlacedRef.current) return;
    const isSameLayout =
      geometry.contentHeight === previous.contentHeight &&
      geometry.viewportHeight === previous.viewportHeight;
    const jumpOffset = jumpOffsetRef.current;
    if (
      isJumpSettling() &&
      jumpOffset !== null &&
      isSameLayout &&
      Math.abs(geometry.offsetY - jumpOffset) > FOLLOW_OUTPUT_END_PX
    ) {
      noteUserScroll();
    }
    followOutput.scrolled(geometry, { isJumpSettling: isJumpSettling() });
    if (geometry.offsetY < previous.offsetY - FOLLOW_OUTPUT_END_PX && isSameLayout) {
      if (followOutput.state() === "held") cancelDisclosureHold();
      finishInitialFill();
      if (!isJumpSettling()) rearmHistoryStart();
    }
    noteReadingAnchor();
    readingRowIdRef.current = findReadingRowId();
    publishNearBottom();
    reportReadingPosition();
    evaluateHistoryStart();
  });
  const handleScrollBeginDrag = useStableEvent(() => {
    noteUserScroll();
    finishInitialFill();
    if (geometryRef.current.offsetY <= FOLLOW_OUTPUT_END_PX) rearmHistoryStart();
  });

  const handleListLayout = useStableEvent((event: LayoutChangeEvent) => {
    const viewportHeight = event.nativeEvent.layout.height;
    if (viewportHeight <= 0) return;
    geometryRef.current = { ...geometryRef.current, viewportHeight };
    publishNearBottom();
    evaluateHistoryStart();
  });
  const handleContentSizeChange = useStableEvent((_width: number, contentHeight: number) => {
    if (contentHeight <= 0) return;
    geometryRef.current = { ...geometryRef.current, contentHeight };
    endHold?.distance.noteContentSize(geometryRef.current);
    // Content growing below a detached reader moves the end away without a scroll.
    publishNearBottom();
    reportReadingPosition();
    evaluateHistoryStart();
    if (isHistoryStartSettling()) scheduleHistoryStartSettle();
  });
  const handleListPlaced = useStableEvent(() => {
    isListPlacedRef.current = true;
    cancelPlacedCommitRef.current?.();
    cancelPlacedCommitRef.current = afterPaintScheduler.schedule(() => setIsListPlaced(true));
    // The pin can settle the list without a scroll event; LegendList has the offset.
    const offsetY = listRef.current?.getState().scroll;
    if (offsetY !== undefined && Number.isFinite(offsetY)) {
      geometryRef.current = { ...geometryRef.current, offsetY };
    }
    followOutput.follow();
    evaluateHistoryStart();
    reportInitialHistoryVisibility();
  });

  useEffect(() => {
    evaluateHistoryStart();
    if (isHistoryStartSettling()) scheduleHistoryStartSettle();
  }, [
    evaluateHistoryStart,
    hasOlderHistory,
    isActive,
    isAuthoritativeHistoryReady,
    isHistoryStartSettling,
    isListPlaced,
    isLoadingOlderHistory,
    olderHistoryProgressKey,
    scheduleHistoryStartSettle,
  ]);

  // LegendList re-renders a mounted row when its item or `extraData` changes, not when renderItem
  // does. `extraData` carries the history renderer, whose identity changes with the history layout.
  const renderItem = useStableEvent(
    ({ item, index }: LegendListRenderItemProps<StreamItem>): ReactElement => (
      <RowLayoutSync rowId={item.id} registry={rowLayoutSyncRegistry}>
        {/* The selection knows a row it scrolled away from by its ID. */}
        <View nativeID={item.id}>
          {liveRowIds.has(item.id)
            ? renderLiveHeadRow(item, index - historyRows.length, segments.liveHead)
            : renderHistoryMountedRow(item, index, historyItems)}
          <AnnotationMarkers item={item} />
        </View>
      </RowLayoutSync>
    ),
  );
  const liveAuxiliary = useMemo(() => renderLiveAuxiliary(), [renderLiveAuxiliary]);
  const footer = useMemo(
    () =>
      pluginFooters || liveAuxiliary ? (
        <View>
          {pluginFooters}
          {liveAuxiliary}
        </View>
      ) : undefined,
    [liveAuxiliary, pluginFooters],
  );
  const historyStartSlot = useMemo(() => {
    const isLoadingOperation = isHistoryStartLoadingOperation(historyStartPaginationState);
    return (
      <View ref={contentTopRef} style={historyStartSlotStyle} testID="older-history-slot">
        {isLoadingOperation ? (
          <View testID="load-older-history-spinner">
            <ThemedLoadingSpinner size="small" uniProps={foregroundMutedColorMapping} />
          </View>
        ) : null}
        {!isLoadingOperation &&
        historyStartPaginationState.status === "failed" &&
        hasOlderHistory ? (
          <Button variant="ghost" size="sm" onPress={rearmHistoryStart}>
            {t("paneFind.retry")}
          </Button>
        ) : null}
      </View>
    );
  }, [historyStartPaginationState, hasOlderHistory, rearmHistoryStart, t]);
  const listContentContainerStyle = useMemo(
    () => [
      baseListContentContainerStyle,
      {
        paddingTop: topOverlayInset + CONTENT_PADDING_PX,
        paddingBottom: bottomOverlayInset + CONTENT_PADDING_PX,
      },
      isMobileBreakpoint && { paddingHorizontal: COMPACT_GUTTER_PX },
      chatColumnRailStyle,
    ],
    [
      baseListContentContainerStyle,
      bottomOverlayInset,
      chatColumnRailStyle,
      isMobileBreakpoint,
      topOverlayInset,
    ],
  );
  const showsEmpty = rows.length === 0 && !liveAuxiliary && bottomOverlayInset === 0;

  useNativeSplashHold(isActive && !isListPlaced);
  const canExpandDrawDistance =
    drawDistance < DRAW_DISTANCE_PX && isActive && isListPlaced && historyStartVisible;
  // Focusable so that a press in the chat gives it the scroll keys, as it does a browser's
  // scroller. It stays out of the Tab order.
  return (
    <View
      ref={viewportViewRef}
      style={viewportStyle}
      focusable
      accessibilityRespondsToUserInteraction={false}
      {...keyboardScrollProps}
    >
      <LegendList<StreamItem>
        ref={listRef}
        data={rows}
        renderItem={renderItem}
        extraData={renderHistoryMountedRow}
        keyExtractor={keyExtractor}
        testID="agent-chat-scroll"
        nativeID="agent-chat-scroll-gpui"
        ListHeaderComponent={historyStartSlot}
        ListEmptyComponent={(showsEmpty ? listEmptyComponent : undefined) as ReactElement}
        ListFooterComponent={footer}
        contentContainerStyle={listContentContainerStyle}
        style={[listStyle, { opacity: historyStartVisible ? 1 : 0 }]}
        onLayout={handleListLayout}
        onScroll={handleScroll}
        onScrollBeginDrag={handleScrollBeginDrag}
        scrollEventThrottle={16}
        onContentSizeChange={handleContentSizeChange}
        onItemSizeChanged={handleItemSizeChanged}
        onReady={handleListPlaced}
        maintainVisibleContentPosition={maintainVisibleContentPosition}
        // The scroll view pins its offset on the UI thread; the rows at the new end mount in the
        // same commit.
        projectWindowToEnd={endPinMode === "following"}
        nativeInitialEndPin={endPinMode === "initial"}
        renderScrollComponent={renderScrollComponent}
        // Rows are heterogeneous and hold local state, so each keeps its own mount.
        recycleItems={false}
        alwaysRender={alwaysRender}
        initialScrollAtEnd
        estimatedListSize={estimatedListSize}
        suppressInitialHide={suppressInitialHide}
        estimatedItemSize={ESTIMATED_ITEM_SIZE_PX}
        drawDistance={drawDistance}
        getEstimatedItemSize={getEstimatedItemSize}
        scrollEnabled={scrollEnabled}
        showsVerticalScrollIndicator
        // Always shown beside the chat, and never takes width from it.
        persistentScrollbar={!isMobileBreakpoint}
      />
      {canExpandDrawDistance ? (
        <InitialDrawDistanceExpansion schedule={drawDistanceExpansion.schedule} />
      ) : null}
    </View>
  );
}

export function createGpuiStreamStrategy(input: { isMobileBreakpoint: boolean }): StreamStrategy {
  return createStreamStrategy({
    render: (renderInput) => (
      <GpuiStreamViewport {...renderInput} isMobileBreakpoint={input.isMobileBreakpoint} />
    ),
    orderTailReverse: false,
    orderHeadReverse: false,
    assistantTurnTraversalStep: -1,
    edgeSlot: "footer",
    historyLiveBoundaryEdge: "last",
    liveHeadHistoryBoundaryEdge: "first",
    frameChildOrder: "content-then-footer",
    bottomAnchorTransportBehavior: {
      verificationDelayFrames: 0,
      verificationRetryMode: "rescroll",
    },
    disableParentScrollOnInlineDetailsExpansion: false,
    anchorBottomOnContentSizeChange: true,
    animateManualScrollToBottom: false,
    useVirtualizedList: true,
    isNearBottom: ({ threshold, ...metrics }) => distanceFromContentEnd(metrics) <= threshold,
    getBottomOffset: (metrics) => Math.max(0, metrics.contentHeight - metrics.viewportHeight),
  });
}
