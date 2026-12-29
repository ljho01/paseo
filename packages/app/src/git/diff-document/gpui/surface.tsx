import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ComponentType,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import {
  ScrollView,
  StyleSheet,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  type PointerEvent,
  type ViewStyle,
} from "react-native";
import { useStore } from "zustand";
import { createStore, type StoreApi } from "zustand/vanilla";
import { useStableEvent } from "@/hooks/use-stable-event";
import { InlineReviewAddButton, InlineReviewThread, type InlineReviewActions } from "@/review";
import type { ReviewableDiffTarget } from "@/utils/diff-layout";
import type { DiffViewProps } from "../../../../../paseo-diff-view/src";
import { DocumentFileHeader } from "../document-file-header";
import { resolveVisibleFileSections, stickyHeaderOffsetY } from "../header-layout";
import { hitTestDiffDocument } from "../hit-testing";
import { retainHorizontalOffsetMapForPaths } from "../horizontal-offsets";
import {
  captureScrollAnchor,
  fileAtDocumentOffset,
  resolveRelayoutScrollTop,
  shouldApplyRelayoutScroll,
} from "../model";
import { DiffSourceContextMenu } from "../source-context-menu";
import type {
  DiffDocumentModel,
  DiffFileSection,
  DiffSurfaceProps,
  DiffTypography,
} from "../types";
import { useDiffFocusRequest } from "../use-focus-request";
import { maxDiffScrollTop } from "../viewport";
import type { DiffDocumentWorkspaceCache } from "../workspace-cache";
import { diffDrawingJson, drawingHighlights } from "./drawing";
import { useDiffSelection, type DiffCellHit, type DiffMarks } from "./selection";
import { createGpuiTextMeasurer, type NativeText } from "./text";
import { measuredWindow, measuredWindowTop, useSettledViewport } from "./viewport";

/** What the renderer provides: the view that paints the lines, and its text measurements. */
export interface NativeDiff {
  View: ComponentType<DiffViewProps>;
  text: NativeText;
}

type GpuiDiffSurfaceProps = DiffSurfaceProps & {
  native: NativeDiff;
  cache: DiffDocumentWorkspaceCache;
};

/** Where to scroll once the model holds the rows there. */
type PendingScroll = { kind: "offset"; offset: number } | { kind: "file"; path: string };

/** The file header held at the top of the viewport, and how far the next one pushed it out. */
interface PinnedHeader {
  fileIndex: number;
  offsetY: number;
}

interface CommentButton {
  target: ReviewableDiffTarget;
  left: number;
  top: number;
}

const EMPTY_MODEL: DiffDocumentModel = {
  files: [],
  rows: [],
  height: 0,
  lineHeight: 0,
  layout: "unified",
  wrapLines: false,
  viewportWidth: 0,
  reviewGeometryKey: "",
};

/**
 * The web surface with its canvas replaced by a native view. The model, hit testing and selection
 * are the web's; the view paints the rows it is sent, holds the file headers in place and scrolls
 * code sideways without waiting for JavaScript. The headers, review threads and buttons over it are
 * React Native views.
 */
export function GpuiDiffSurface({ native, cache, ...props }: GpuiDiffSurfaceProps) {
  const { t } = useTranslation();
  const { displayPreferences, mode, palette, headerTypography, scrollStateRef } = props;
  const { layout, wrapLines, codeFontSize, monoFontFamily } = displayPreferences;
  const contentInsetBottom = props.contentInsetBottom ?? 0;
  const reviewActions = mode.kind === "working" ? mode.reviewActions : undefined;

  const typography = useMemo<DiffTypography>(
    () => ({
      family: monoFontFamily.trim() || "monospace",
      size: codeFontSize,
      lineHeight: Math.round(codeFontSize * 1.5),
    }),
    [codeFontSize, monoFontFamily],
  );
  const { measureText } = useMemo(
    () =>
      cache.typography({
        typography,
        // The renderer loads a font when it is first measured.
        load: async () => {},
        createMeasurer: () => createGpuiTextMeasurer(native.text, typography),
      }),
    [cache, native.text, typography],
  );

  const { viewport, onLayout } = useSettledViewport();
  const scrollRef = useRef<ScrollView>(null);
  const [initialOffset] = useState(() => scrollStateRef?.current.verticalOffset ?? 0);
  const scrollTopRef = useRef(initialOffset);
  const pendingScrollRef = useRef<PendingScroll | null>(
    initialOffset > 0 ? { kind: "offset", offset: initialOffset } : null,
  );
  const [scrolledWindowTop, setWindowTop] = useState<number | null>(null);
  const windowTop = scrolledWindowTop ?? measuredWindowTop(initialOffset, viewport.height);
  const horizontalOffsetsRef = useRef(
    new Map(Object.entries(scrollStateRef?.current.horizontalOffsets ?? {})),
  );

  const previousModelRef = useRef(EMPTY_MODEL);
  const model = useMemo(() => {
    if (viewport.width <= 0) return EMPTY_MODEL;
    const previous = previousModelRef.current;
    return cache.buildModel({
      files: props.files,
      collapsedFilePaths: props.collapsedFilePaths,
      layout,
      wrapLines,
      viewportWidth: viewport.width,
      typography,
      measureText,
      palette,
      reviewActions,
      labels: {
        binary: t("workspace.git.diff.binaryFile"),
        tooLarge: t("workspace.git.diff.tooLarge"),
      },
      materializationWindow: measuredWindow(windowTop, viewport.height),
      materializationAnchor:
        previous === EMPTY_MODEL ? null : captureScrollAnchor(previous, scrollTopRef.current),
    });
  }, [
    cache,
    layout,
    measureText,
    palette,
    props.collapsedFilePaths,
    props.files,
    reviewActions,
    t,
    typography,
    viewport.height,
    viewport.width,
    windowTop,
    wrapLines,
  ]);
  const modelRef = useRef(model);
  modelRef.current = model;
  /** Where the viewport belongs in a model that is about to replace the previous one. */
  const relayoutScrollTop = useCallback((next: DiffDocumentModel) => {
    const pending = pendingScrollRef.current;
    if (pending) return pendingOffset(next, pending) ?? scrollTopRef.current;
    const previous = previousModelRef.current;
    if (previous === EMPTY_MODEL || previous === next) return scrollTopRef.current;
    return resolveRelayoutScrollTop(previous, next, scrollTopRef.current);
  }, []);
  const drawing = useMemo(
    () =>
      diffDrawingJson({
        model,
        window: measuredWindow(
          measuredWindowTop(relayoutScrollTop(model), viewport.height),
          viewport.height,
        ),
        palette,
        typography,
        headerTypography,
        horizontalOffsets: horizontalOffsetsRef.current,
      }),
    [headerTypography, model, palette, relayoutScrollTop, typography, viewport.height],
  );

  const [marks] = useState(() =>
    createStore<DiffMarks>(() => ({ selection: null, hasSelectedText: false, activePath: null })),
  );
  const [pinnedHeader] = useState(() => createStore<PinnedHeader | null>(() => null));
  const [commentButton] = useState(() => createStore<CommentButton | null>(() => null));

  const follow = useCallback(
    (scrollTop: number) => {
      scrollTopRef.current = scrollTop;
      if (scrollStateRef) scrollStateRef.current.verticalOffset = scrollTop;
      // The window already holds the place a pending scroll goes to.
      if (pendingScrollRef.current === null) {
        setWindowTop(measuredWindowTop(scrollTop, viewport.height));
      }
      const next = pinnedHeaderAt(modelRef.current, scrollTop);
      const current = pinnedHeader.getState();
      if (next?.fileIndex !== current?.fileIndex || next?.offsetY !== current?.offsetY) {
        pinnedHeader.setState(next, true);
      }
    },
    [pinnedHeader, scrollStateRef, viewport.height],
  );
  const scrollTo = useCallback(
    (offset: number) => {
      const limit = maxDiffScrollTop(modelRef.current.height, viewport.height, contentInsetBottom);
      const target = Math.min(Math.max(0, offset), limit);
      scrollRef.current?.scrollTo({ y: target, animated: false });
      follow(target);
    },
    [contentInsetBottom, follow, viewport.height],
  );
  const handleScroll = useCallback(
    (event: NativeSyntheticEvent<NativeScrollEvent>) => {
      if (marks.getState().activePath !== null) marks.setState({ activePath: null });
      if (commentButton.getState() !== null) commentButton.setState(null, true);
      follow(event.nativeEvent.contentOffset.y);
    },
    [commentButton, follow, marks],
  );
  useLayoutEffect(() => {
    if (model === EMPTY_MODEL) {
      previousModelRef.current = model;
      return;
    }
    const next = relayoutScrollTop(model);
    const mustScroll =
      pendingScrollRef.current !== null || shouldApplyRelayoutScroll(scrollTopRef.current, next);
    previousModelRef.current = model;
    pendingScrollRef.current = null;
    if (mustScroll) scrollTo(next);
    else follow(scrollTopRef.current);
  }, [follow, model, relayoutScrollTop, scrollTo]);

  // The rows are measured first and scrolled to with the model that has them, so that the renderer
  // never shows the place without its lines.
  const scrollToFile = useCallback(
    (file: DiffFileSection) => {
      if (viewport.height <= 0) return false;
      const nextWindowTop = measuredWindowTop(file.top, viewport.height);
      // The windows of the first viewports are the same, and so is their model.
      if (
        measuredWindow(nextWindowTop, viewport.height).top ===
        measuredWindow(windowTop, viewport.height).top
      ) {
        pendingScrollRef.current = null;
        scrollTo(file.top);
      } else {
        pendingScrollRef.current = { kind: "file", path: file.path };
        setWindowTop(nextWindowTop);
      }
      return true;
    },
    [scrollTo, viewport.height, windowTop],
  );
  useDiffFocusRequest({
    mode,
    files: model.files,
    collapsedFilePaths: props.collapsedFilePaths,
    onToggleFile: props.onToggleFile,
    scrollToFile,
  });

  const publishHorizontalOffsets = useCallback(() => {
    if (!scrollStateRef) return;
    scrollStateRef.current.horizontalOffsets = Object.fromEntries(horizontalOffsetsRef.current);
  }, [scrollStateRef]);
  useLayoutEffect(() => {
    horizontalOffsetsRef.current = retainHorizontalOffsetMapForPaths(
      horizontalOffsetsRef.current,
      props.files.map((file) => file.path),
    );
    publishHorizontalOffsets();
  }, [props.files, publishHorizontalOffsets]);
  const handleHorizontalScroll = useCallback<NonNullable<DiffViewProps["onDiffScroll"]>>(
    ({ nativeEvent: { path, offset } }) => {
      horizontalOffsetsRef.current.set(path, offset);
      publishHorizontalOffsets();
    },
    [publishHorizontalOffsets],
  );

  const selection = useDiffSelection({ modelRef, marks });
  const { clear: clearSelection, prepareMenu } = selection;
  // These lay the source out anew, which moves what a selection points at.
  useEffect(() => {
    clearSelection();
  }, [clearSelection, layout, props.collapsedFilePaths, props.files, typography]);

  const hitAt = useCallback((x: number, documentY: number) => {
    const current = modelRef.current;
    const file = fileAtDocumentOffset(current.files, documentY);
    return hitTestDiffDocument({
      model: current,
      x,
      documentY,
      horizontalOffset: (file && horizontalOffsetsRef.current.get(file.path)) ?? 0,
      scrollTop: scrollTopRef.current,
    });
  }, []);
  const handlePress = useStableEvent<Parameters<NonNullable<DiffViewProps["onDiffPress"]>>, void>(
    ({ nativeEvent: { x, y, button, clickCount, ctrlKey } }) => {
      const hit = hitAt(x, y);
      if (button === 2 || (button === 0 && ctrlKey)) {
        prepareMenu(hit?.kind === "cell" ? hit : null);
      } else if (button === 0) {
        selection.press(hit, { x, y }, clickCount);
      }
    },
  );
  const hideCommentButton = useCallback(() => {
    commentButton.setState(null, true);
  }, [commentButton]);
  const handlePointerMove = useStableEvent((event: PointerEvent) => {
    const { offsetX: x, offsetY: y } = event.nativeEvent;
    const hit = hitAt(x, y);
    commentButton.setState(
      hit?.kind === "cell" ? commentButtonFor(modelRef.current, hit, scrollTopRef.current) : null,
      true,
    );
    selection.move(hit, { x, y });
  });
  const handlePointerUp = useStableEvent((event: PointerEvent) => {
    selection.release({ x: event.nativeEvent.offsetX, y: event.nativeEvent.offsetY });
  });
  const runCommand = useStableEvent<Parameters<NonNullable<DiffViewProps["onDiffCommand"]>>, void>(
    ({ nativeEvent }) => selection.runCommand(nativeEvent.command),
  );

  const contentStyle = useMemo<ViewStyle>(
    () => ({ height: Math.max(model.height, viewport.height) + contentInsetBottom }),
    [contentInsetBottom, model.height, viewport.height],
  );
  const viewStyle = useMemo<ViewStyle>(
    () => ({ ...TEXT_CURSOR, height: model.height, width: model.viewportWidth }),
    [model.height, model.viewportWidth],
  );
  const scrollStyle = useMemo<ViewStyle>(
    () => ({ flex: 1, backgroundColor: palette.surface }),
    [palette.surface],
  );
  const headerFiles = useMemo(
    () =>
      resolveVisibleFileSections({
        files: model.files,
        scrollTop: windowTop,
        viewportHeight: viewport.height,
        overscan: viewport.height,
      }).files,
    [model.files, viewport.height, windowTop],
  );
  const header = {
    width: model.viewportWidth,
    marks,
    mode,
    selectedPath: props.selectedPath,
    onToggleFile: props.onToggleFile,
    onSelectPath: props.onSelectPath,
    onEnter: hideCommentButton,
  };

  return (
    <View style={styles.root} onLayout={onLayout} testID="git-diff-canvas-root">
      <DiffSourceContextMenu {...selection.menu}>
        <ScrollView
          ref={scrollRef}
          testID="git-diff-scroll"
          style={scrollStyle}
          contentContainerStyle={contentStyle}
          onScroll={handleScroll}
          scrollEventThrottle={16}
          persistentScrollbar
        >
          {model === EMPTY_MODEL ? null : (
            <MarkedDiffView
              View={native.View}
              model={model}
              marks={marks}
              testID="git-diff-canvas"
              drawing={drawing}
              style={viewStyle}
              onDiffPress={handlePress}
              onDiffScroll={handleHorizontalScroll}
              onDiffCommand={runCommand}
              onPointerMove={handlePointerMove}
              onPointerUp={handlePointerUp}
              onPointerCancel={selection.cancel}
            />
          )}
          {headerFiles.map((file) => (
            <FileHeaderArea key={file.path} file={file} top={file.top} {...header} />
          ))}
          {reviewActions ? (
            <ReviewThreads model={model} actions={reviewActions} onEnter={hideCommentButton} />
          ) : null}
        </ScrollView>
      </DiffSourceContextMenu>
      <PinnedHeaderArea store={pinnedHeader} files={model.files} {...header} />
      {reviewActions ? (
        <HoveredCommentButton store={commentButton} onPress={reviewActions.onStartComment} />
      ) : null}
    </View>
  );
}

function pendingOffset(model: DiffDocumentModel, pending: PendingScroll): number | undefined {
  if (pending.kind === "offset") return pending.offset;
  return model.files.find((file) => file.path === pending.path)?.top;
}

function pinnedHeaderAt(model: DiffDocumentModel, scrollTop: number): PinnedHeader | null {
  const file = fileAtDocumentOffset(model.files, scrollTop);
  if (!file || scrollTop <= file.top) return null;
  const offsetY = stickyHeaderOffsetY({
    fileBottom: file.bottom,
    scrollOffset: scrollTop,
    headerHeight: file.headerHeight,
  });
  return { fileIndex: file.fileIndex, offsetY };
}

function commentButtonFor(
  model: DiffDocumentModel,
  hit: DiffCellHit,
  scrollTop: number,
): CommentButton | null {
  const row = model.rows[hit.position.rowIndex];
  const file = model.files[hit.position.fileIndex];
  if (!hit.target || !file || row?.kind !== "line") return null;
  const column = row.cells.length === 2 && hit.position.side === "new" ? 1 : 0;
  return {
    target: hit.target,
    left: (column * model.viewportWidth) / row.cells.length + file.gutterWidth - 12,
    top: row.top - scrollTop + (model.lineHeight - 22) / 2,
  };
}

/** The native view with its marks. A drag or a hover renders this and nothing around it. */
function MarkedDiffView({
  View: DiffView,
  model,
  marks,
  ...props
}: DiffViewProps & {
  View: ComponentType<DiffViewProps>;
  model: DiffDocumentModel;
  marks: StoreApi<DiffMarks>;
}) {
  const { selection, hasSelectedText, activePath } = useStore(marks);
  const highlights = useMemo(() => drawingHighlights(model, selection), [model, selection]);
  const activeFile = useMemo(
    () => (activePath === null ? -1 : model.files.findIndex((file) => file.path === activePath)),
    [activePath, model.files],
  );
  return (
    <DiffView
      {...props}
      selection={highlights}
      hasSelection={hasSelectedText}
      activeFile={activeFile}
    />
  );
}

interface HeaderAreaProps {
  width: number;
  marks: StoreApi<DiffMarks>;
  mode: DiffSurfaceProps["mode"];
  selectedPath: string | null;
  onToggleFile: (path: string) => void;
  onSelectPath: (path: string) => void;
  onEnter: () => void;
}

/** What reacts to the pointer over a file header that the native view painted. */
const FileHeaderArea = memo(function FileHeaderArea({
  file,
  top,
  width,
  marks,
  onEnter,
  testID,
  ...header
}: HeaderAreaProps & { file: DiffFileSection; top: number; testID?: string }) {
  const style = useMemo<ViewStyle>(
    () => ({ position: "absolute", left: 0, top, width, height: file.headerHeight }),
    [file.headerHeight, top, width],
  );
  const { path } = file;
  const isInside = useRef(false);
  const activate = useCallback(() => {
    // React also passes on the moves over the header's menu, which lies elsewhere.
    if (!isInside.current) return;
    marks.setState({ activePath: path });
    onEnter();
  }, [marks, onEnter, path]);
  const enter = useCallback(() => {
    isInside.current = true;
    activate();
  }, [activate]);
  const leave = useCallback(() => {
    isInside.current = false;
    if (marks.getState().activePath === path) marks.setState({ activePath: null });
  }, [marks, path]);
  return (
    <View
      style={style}
      onPointerEnter={enter}
      onPointerMove={activate}
      onPointerLeave={leave}
      {...IGNORES_CONTEXT_MENU}
    >
      <DocumentFileHeader file={file} canvasRendered testID={testID} {...header} />
    </View>
  );
});

function PinnedHeaderArea({
  store,
  files,
  ...header
}: HeaderAreaProps & { store: StoreApi<PinnedHeader | null>; files: DiffFileSection[] }) {
  const pinned = useStore(store);
  const file = pinned ? files[pinned.fileIndex] : undefined;
  if (!pinned || !file) return null;
  return (
    <FileHeaderArea file={file} top={pinned.offsetY} testID="git-diff-sticky-header" {...header} />
  );
}

function HoveredCommentButton({
  store,
  onPress,
}: {
  store: StoreApi<CommentButton | null>;
  onPress: InlineReviewActions["onStartComment"];
}) {
  const button = useStore(store);
  const { target, left, top } = button ?? {};
  const style = useMemo<ViewStyle>(() => ({ position: "absolute", left, top }), [left, top]);
  const press = useCallback(() => {
    if (target) onPress(target);
  }, [onPress, target]);
  return target ? <InlineReviewAddButton onPress={press} style={style} /> : null;
}

const ReviewThreads = memo(function ReviewThreads({
  model,
  actions,
  onEnter,
}: {
  model: DiffDocumentModel;
  actions: InlineReviewActions;
  onEnter: () => void;
}) {
  const threads: ReactNode[] = [];
  for (const row of model.rows) {
    if (row.kind !== "line" || row.reviewHeight === 0) continue;
    const width = model.viewportWidth / row.cells.length;
    for (const [index, cell] of row.cells.entries()) {
      const target = cell?.reviewTarget;
      if (!target || !hasThread(actions, target)) continue;
      threads.push(
        <ReviewThread
          key={target.key}
          target={target}
          actions={actions}
          top={row.top + row.height - row.reviewHeight}
          left={index * width}
          width={width}
          height={row.reviewHeight}
          pinToViewport={!model.wrapLines}
          onEnter={onEnter}
        />,
      );
    }
  }
  return threads;
});

function hasThread(actions: InlineReviewActions, target: ReviewableDiffTarget): boolean {
  if ((actions.commentsByTarget.get(target.key)?.length ?? 0) > 0) return true;
  const edited = actions.editor?.target;
  return (
    edited?.filePath === target.filePath &&
    edited.side === target.side &&
    edited.lineNumber === target.lineNumber
  );
}

function ReviewThread({
  target,
  actions,
  top,
  left,
  width,
  height,
  pinToViewport,
  onEnter,
}: {
  target: ReviewableDiffTarget;
  actions: InlineReviewActions;
  top: number;
  left: number;
  width: number;
  height: number;
  pinToViewport: boolean;
  onEnter: () => void;
}) {
  const style = useMemo<ViewStyle>(
    () => ({ position: "absolute", top, left, width, height }),
    [height, left, top, width],
  );
  return (
    <View style={style} onPointerEnter={onEnter} {...IGNORES_CONTEXT_MENU}>
      <InlineReviewThread
        reviewTarget={target}
        reviewActions={actions}
        height={height}
        viewportWidth={width}
        pinToViewport={pinToViewport}
      />
    </View>
  );
}

// The menu is for source lines. React Native's types leave the event out.
const IGNORES_CONTEXT_MENU = {
  onContextMenu: (event: { stopPropagation: () => void }) => event.stopPropagation(),
};

// The I-beam is a web cursor, which React Native's types leave out.
const TEXT_CURSOR = { cursor: "text" } as unknown as ViewStyle;

const styles = StyleSheet.create({
  root: { flex: 1, minHeight: 0, overflow: "hidden" },
});
