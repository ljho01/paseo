import {
  createContext,
  memo,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactElement,
} from "react";
import {
  Animated,
  Easing,
  ScrollView,
  View,
  type GestureResponderEvent,
  type LayoutChangeEvent,
  type ViewProps,
} from "react-native";
import { useDragScrollHost } from "@/components/ui/drag-scroll-host";
import { subscribeHardwareKeyboard } from "@/keyboard";
import type {
  DraggableListDragHandleProps,
  DraggableListHandleProps,
  DraggableListProps,
  DraggableRenderItemInfo,
} from "./draggable-list.types";
import { useDragReorderState } from "./drag-reorder";
import { SortableDrag, type SortableDragListener } from "./drag-reorder/sortable-drag";

export type { DraggableListHandleProps, DraggableListProps, DraggableRenderItemInfo };

// GPUI's View takes key events and mouse cursors that React Native's types do not list.
type DesktopViewProps = ViewProps & { onKeyDown?: (event: HandleKeyEvent) => void };
interface HandleKeyEvent {
  nativeEvent: { key: string };
  preventDefault(): void;
}

/** What starts and drives the drag of one row, for its handle. */
interface RowHandle {
  dragHandleProps: DraggableListDragHandleProps;
  onKeyDown: (event: HandleKeyEvent) => void;
}

/** The row's handle. Absent unless the list uses drag handles. */
const RowHandleContext = createContext<RowHandle | undefined>(undefined);

const GRAB_CURSOR = { cursor: "grab" } as object;
const DISPLACE_MS = 200;
const DISPLACE_EASING = Easing.bezier(0.25, 0.1, 0.25, 1);

export function DraggableListHandle({
  accessibilityLabel,
  testID,
  style,
  children,
}: DraggableListHandleProps) {
  const handle = useContext(RowHandleContext);
  const handleStyle = useMemo(() => [GRAB_CURSOR, style], [style]);
  const keyProps = { onKeyDown: handle?.onKeyDown } as DesktopViewProps;
  return (
    <View
      {...(handle?.dragHandleProps.listeners as ViewProps | undefined)}
      {...keyProps}
      focusable
      accessibilityRole="button"
      accessibilityLabel={accessibilityLabel}
      style={handleStyle}
      testID={testID}
    >
      {children}
    </View>
  );
}

function pointer(event: GestureResponderEvent) {
  return { x: event.nativeEvent.pageX, y: event.nativeEvent.pageY };
}

/** The responder handlers that drag row `id` once the mouse has moved far enough. */
function dragListeners(drag: SortableDrag, id: string): Record<string, unknown> {
  return {
    onTouchStart: (event: GestureResponderEvent) => drag.press(id, pointer(event)),
    onMoveShouldSetResponder: (event: GestureResponderEvent) =>
      drag.shouldStart(id, pointer(event)),
    onResponderGrant: (event: GestureResponderEvent) => drag.start(id, pointer(event)),
    onResponderMove: (event: GestureResponderEvent) => drag.move(pointer(event)),
    onResponderRelease: () => drag.drop(),
    onResponderTerminate: () => drag.cancel(),
    onResponderTerminationRequest: () => false,
  } satisfies ViewProps;
}

function keyHandler(drag: SortableDrag, id: string) {
  return (event: HandleKeyEvent) => {
    if (drag.handleKey(id, event.nativeEvent.key)) event.preventDefault();
  };
}

interface SortableItemProps<T> {
  id: string;
  item: T;
  index: number;
  renderItem: (info: DraggableRenderItemInfo<T>) => ReactElement;
  drag: SortableDrag;
  /** The row's offset while a drag is on. */
  offset: Animated.Value | undefined;
  isActive: boolean;
  useDragHandle: boolean;
}

function noDrag() {}

function SortableItemInner<T>({
  id,
  item,
  index,
  renderItem,
  drag,
  offset,
  isActive,
  useDragHandle,
}: SortableItemProps<T>) {
  const handle = useMemo(
    () => ({
      dragHandleProps: { listeners: dragListeners(drag, id) },
      onKeyDown: keyHandler(drag, id),
    }),
    [drag, id],
  );
  const onLayout = useCallback(
    (event: LayoutChangeEvent) => {
      const { y, height } = event.nativeEvent.layout;
      drag.setBox(id, { top: y, height });
    },
    [drag, id],
  );
  useEffect(() => () => drag.removeBox(id), [drag, id]);
  const style = useMemo(() => {
    if (!offset) return undefined;
    return isActive
      ? { transform: [{ translateY: offset }, { scale: 1.02 }], opacity: 0.9, zIndex: 1000 }
      : { transform: [{ translateY: offset }], zIndex: 1 };
  }, [offset, isActive]);
  const info: DraggableRenderItemInfo<T> = {
    item,
    index,
    drag: noDrag,
    isActive,
    dragHandleProps: useDragHandle ? handle.dragHandleProps : undefined,
  };
  return (
    <Animated.View
      {...(useDragHandle ? null : (handle.dragHandleProps.listeners as ViewProps))}
      onLayout={onLayout}
      style={style}
    >
      <RowHandleContext.Provider value={useDragHandle ? handle : undefined}>
        {renderItem(info)}
      </RowHandleContext.Provider>
    </Animated.View>
  );
}

const SortableItem = memo(SortableItemInner) as typeof SortableItemInner;

/** Moves the rows of one drag. Its values live as long as the drag. */
function useRowOffsets() {
  const [offsets, setOffsets] = useState<ReadonlyMap<string, Animated.Value> | null>(null);
  const current = useRef(offsets);
  const begin = useCallback((ids: readonly string[]) => {
    current.current = new Map(ids.map((id) => [id, new Animated.Value(0)]));
    setOffsets(current.current);
  }, []);
  const follow = useCallback((id: string, offset: number) => {
    current.current?.get(id)?.setValue(offset);
  }, []);
  const displace = useCallback((id: string, offset: number) => {
    const value = current.current?.get(id);
    if (!value) return;
    Animated.timing(value, {
      toValue: offset,
      duration: DISPLACE_MS,
      easing: DISPLACE_EASING,
      useNativeDriver: false,
    }).start();
  }, []);
  const end = useCallback(() => {
    for (const value of current.current?.values() ?? []) value.stopAnimation();
    current.current = null;
    setOffsets(null);
  }, []);
  return useMemo(
    () => ({ offsets, begin, follow, displace, end }),
    [offsets, begin, follow, displace, end],
  );
}

/**
 * Reorders with the mouse as the web list does with dnd-kit: a row lifts after 6 px, follows the
 * pointer vertically, its neighbours make room, and it snaps into place when dropped. Dragging to
 * an edge scrolls the list, or the `DragScrollHost` around a list that does not scroll itself.
 */
export function DraggableList<T>({
  data,
  keyExtractor,
  renderItem,
  onDragEnd,
  style,
  containerStyle,
  contentContainerStyle,
  testID,
  ListFooterComponent,
  ListHeaderComponent,
  ListEmptyComponent,
  showsVerticalScrollIndicator = true,
  scrollEnabled = true,
  useDragHandle = false,
  onDragBegin,
  onDragRelease,
}: DraggableListProps<T>) {
  const { activeId, items, handlers } = useDragReorderState({
    data,
    keyExtractor,
    onDragEnd,
    onDragBegin,
  });
  const ids = useMemo(
    () => items.map((item, index) => keyExtractor(item, index)),
    [items, keyExtractor],
  );
  const scrollRef = useRef<ScrollView>(null);
  const host = useDragScrollHost();
  const rows = useRowOffsets();

  const listener: SortableDragListener = {
    ids,
    scroll: scrollEnabled ? scrollRef : host,
    onStart(id) {
      rows.begin(ids);
      handlers.onDragStart({ active: { id } } as Parameters<typeof handlers.onDragStart>[0]);
    },
    onFollow: rows.follow,
    onDisplace: rows.displace,
    onEnd(id, overId) {
      rows.end();
      onDragRelease?.();
      if (overId === null) {
        handlers.onDragCancel();
        return;
      }
      handlers.onDragEnd({
        active: { id },
        over: { id: overId },
      } as Parameters<typeof handlers.onDragEnd>[0]);
    },
  };
  const [drag] = useState(() => new SortableDrag(listener));
  useEffect(() => {
    drag.listener = listener;
  });
  useEffect(() => () => drag.cancel(), [drag]);
  useEffect(() => {
    if (activeId === null) return;
    return subscribeHardwareKeyboard((event) => {
      if (event.phase === "down" && event.key === "Escape") drag.cancel();
    });
  }, [activeId, drag]);

  const wrapperStyle = useMemo(
    () => [scrollEnabled ? { flex: 1, minHeight: 0 } : null, containerStyle],
    [scrollEnabled, containerStyle],
  );
  const content = (
    <>
      {ListHeaderComponent}
      {items.length === 0 && ListEmptyComponent}
      {items.map((item, index) => {
        const id = ids[index];
        return (
          <SortableItem
            key={id}
            id={id}
            item={item}
            index={index}
            renderItem={renderItem}
            drag={drag}
            offset={rows.offsets?.get(id)}
            isActive={activeId === id}
            useDragHandle={useDragHandle}
          />
        );
      })}
      {ListFooterComponent}
    </>
  );
  return (
    <View style={wrapperStyle} testID={scrollEnabled ? undefined : testID}>
      {scrollEnabled ? (
        <ScrollView
          ref={scrollRef}
          testID={testID}
          style={style}
          contentContainerStyle={contentContainerStyle}
          showsVerticalScrollIndicator={showsVerticalScrollIndicator}
        >
          {content}
        </ScrollView>
      ) : (
        content
      )}
    </View>
  );
}
