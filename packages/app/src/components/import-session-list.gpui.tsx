import React, {
  useCallback,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import {
  FlatList,
  View,
  type LayoutChangeEvent,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  type ViewProps,
} from "react-native";
import { StyleSheet } from "react-native-unistyles";
import {
  isFromPopup,
  resolveScrollKey,
  type ScrollKeyEvent,
} from "@/agent-stream/use-keyboard-scroll.gpui";
import { useStableEvent } from "@/hooks/use-stable-event";
import type { ImportSessionListProps } from "./import-session-list.types";

const INITIAL_ROWS = 12;
const WINDOW_SIZE = 5;

interface WholePointRowProps {
  /** What the row measured last needed to reach a whole point. Most rows need the same. */
  lastRemainder: RefObject<number>;
  children: ReactNode;
}

/** On the web the virtual list rounds the height of every row, so a row of 78.5 points takes 79. */
function WholePointRow({ lastRemainder, children }: WholePointRowProps) {
  const [remainder, setRemainder] = useState(() => lastRemainder.current);
  const handleLayout = useCallback(
    ({ nativeEvent }: LayoutChangeEvent) => {
      const { height } = nativeEvent.layout;
      lastRemainder.current = Math.round(height) - height;
      setRemainder(lastRemainder.current);
    },
    [lastRemainder],
  );
  const style = useMemo(() => ({ marginBottom: remainder }), [remainder]);
  return (
    <View onLayout={handleLayout} style={style}>
      {children}
    </View>
  );
}

export function ImportSessionList<Item>({
  data,
  keyExtractor,
  renderItem,
  header,
  footer,
}: ImportSessionListProps<Item>) {
  const listRef = useRef<FlatList<Item>>(null);
  const geometryRef = useRef({ offset: 0, viewport: 0, content: 0 });
  // Rows are measured as they mount, so the end moves until the last ones have.
  const atEndRef = useRef(false);
  const lastRemainder = useRef(0);

  const handleKeyDown = useStableEvent((event: ScrollKeyEvent) => {
    const { offset, viewport, content } = geometryRef.current;
    const { key } = event.nativeEvent;
    const isPage = key === "PageUp" || key === "PageDown";
    const step = isPage
      ? { by: key === "PageUp" ? -viewport : viewport }
      : resolveScrollKey(event.nativeEvent, viewport);
    if (step === null || isFromPopup(event)) return;
    event.preventDefault();
    atEndRef.current = step === "end";
    if (step === "end") {
      listRef.current?.scrollToEnd({ animated: false });
      return;
    }
    const wanted = step === "start" ? 0 : offset + step.by;
    const target = Math.min(Math.max(0, wanted), Math.max(0, content - viewport));
    geometryRef.current.offset = target;
    listRef.current?.scrollToOffset({ offset: target, animated: false });
  });
  const handleScroll = useCallback(({ nativeEvent }: NativeSyntheticEvent<NativeScrollEvent>) => {
    geometryRef.current.offset = nativeEvent.contentOffset.y;
  }, []);
  const handleLayout = useCallback(({ nativeEvent }: LayoutChangeEvent) => {
    geometryRef.current.viewport = nativeEvent.layout.height;
  }, []);
  const handleContentSizeChange = useCallback((_width: number, height: number) => {
    geometryRef.current.content = height;
    if (atEndRef.current) listRef.current?.scrollToEnd({ animated: false });
  }, []);
  const releaseEnd = useCallback(() => {
    atEndRef.current = false;
  }, []);
  const renderRow = useCallback(
    ({ item }: { item: Item }) => (
      <WholePointRow lastRemainder={lastRemainder}>{renderItem(item)}</WholePointRow>
    ),
    [renderItem],
  );

  // GPUI's View and scroll views take desktop events that React Native's types do not list.
  const keyProps = { onKeyDown: handleKeyDown, onWheel: releaseEnd } as ViewProps;
  return (
    <View {...keyProps} style={styles.list} testID="import-session-list">
      <FlatList
        ref={listRef}
        data={data}
        keyExtractor={keyExtractor}
        renderItem={renderRow}
        ListHeaderComponent={header}
        ListFooterComponent={footer}
        initialNumToRender={INITIAL_ROWS}
        windowSize={WINDOW_SIZE}
        onLayout={handleLayout}
        onScroll={handleScroll}
        onScrollBeginDrag={releaseEnd}
        onContentSizeChange={handleContentSizeChange}
        scrollEventThrottle={16}
        style={styles.list}
      />
    </View>
  );
}

const styles = StyleSheet.create(() => ({
  list: {
    flex: 1,
    minHeight: 0,
  },
}));
