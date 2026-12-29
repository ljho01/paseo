import { useCallback, useEffect, useRef, useState } from "react";
import {
  DeviceEventEmitter,
  // oxlint-disable-next-line paseo/no-raw-pressable -- These are 18px inline note numbers rather than toolbar buttons.
  Pressable,
  Text,
  View,
  type GestureResponderEvent,
  type LayoutChangeEvent,
} from "react-native";
import codegenNativeCommands from "react-native/Libraries/Utilities/codegenNativeCommands";
import { StyleSheet } from "react-native-unistyles";
import type { Annotation } from "./contract";

export const OPEN = "paseo:open-annotation";
export interface Marker {
  note: Annotation;
  number: number;
}
type Rect = [number, number, number, number];
interface Result {
  request: number;
  scope: string;
  rects: Rect[][];
}
const Commands = codegenNativeCommands<{
  measureTextPassages(
    view: View,
    request: number,
    scope: string,
    row: string,
    quotes: string[],
  ): void;
}>({ supportedCommands: ["measureTextPassages"] });
let lastRequest = 0;

// Row-relative geometry moves with the list, including during inertial scrolling.
export function RowMarks({
  scope,
  row,
  markers,
}: {
  scope: string;
  row: string;
  markers: Marker[];
}) {
  const ref = useRef<View | null>(null);
  const [layout, setLayout] = useState<{ width: number; height: number } | null>(null);
  const [result, setResult] = useState<{ markers: Marker[]; rects: Rect[][] } | null>(null);
  const measure = useCallback(({ nativeEvent: { layout: box } }: LayoutChangeEvent) => {
    setLayout((current) =>
      current?.width === box.width && current.height === box.height
        ? current
        : { width: box.width, height: box.height },
    );
  }, []);
  useEffect(() => {
    const view = ref.current;
    if (!view || !layout || layout.width <= 0 || layout.height <= 0) return;
    const request = ++lastRequest;
    const subscription = DeviceEventEmitter.addListener(
      "gpuiDesktop:textPassageRects",
      (event: Result) => {
        if (event.request !== request || event.scope !== scope) return;
        subscription.remove();
        setResult({ markers, rects: event.rects });
      },
    );
    Commands.measureTextPassages(
      view,
      request,
      scope,
      row,
      markers.map(({ note }) => note.anchorText),
    );
    return () => subscription.remove();
  }, [layout, markers, row, scope]);
  const rects = result?.markers === markers ? result.rects : null;
  const occupied: { left: number; top: number }[] = [];
  return (
    <View
      ref={ref}
      collapsable={false}
      pointerEvents="box-none"
      onLayout={measure}
      style={styles.layer}
    >
      {rects &&
        markers.map((marker, index) => {
          const boxes = rects[index];
          const first = boxes?.[0];
          if (!first) return null;
          // Use the row gutter: a passage can start in the middle of a word.
          const left = -21;
          let top = Math.round(first[1] + first[3] / 2) - 9;
          while (occupied.some((p) => Math.abs(p.left - left) < 19 && Math.abs(p.top - top) < 19))
            top += 20;
          occupied.push({ left, top });
          return (
            <Mark
              key={marker.note.id}
              marker={marker}
              scope={scope}
              boxes={boxes}
              left={left}
              top={top}
            />
          );
        })}
    </View>
  );
}
function Mark({
  marker,
  scope,
  boxes,
  left,
  top,
}: {
  marker: Marker;
  scope: string;
  boxes: Rect[];
  left: number;
  top: number;
}) {
  const { note, number } = marker;
  const [hover, setHover] = useState(false);
  const enter = useCallback(() => setHover(true), []);
  const leave = useCallback(() => setHover(false), []);
  const open = useCallback(
    (e: GestureResponderEvent) =>
      DeviceEventEmitter.emit(OPEN, {
        scope,
        note,
        x: e.nativeEvent.pageX,
        y: e.nativeEvent.pageY,
      }),
    [note, scope],
  );
  return (
    <>
      {boxes.map(([x, y, width, height], index) => (
        <View
          key={`${x}:${y}:${width}:${height}`}
          pointerEvents="none"
          testID={index === 0 ? `annotation-highlight-${number}` : undefined}
          style={[
            styles.tint,
            !number && styles.faint,
            hover && styles.focus,
            { left: x, top: y, width, height },
          ]}
        />
      ))}
      <View onPointerEnter={enter} onPointerLeave={leave} style={[styles.position, { left, top }]}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={number ? `Annotation ${number}` : "Sent annotation"}
          testID={`annotation-marker-${number}`}
          onPress={open}
          style={[styles.badge, !number && styles.sent]}
        >
          <Text style={styles.number}>{number || "✓"}</Text>
        </Pressable>
      </View>
    </>
  );
}
const styles = StyleSheet.create((theme) => ({
  layer: {
    position: "absolute",
    top: 0,
    left: 0,
    bottom: 0,
    right: 0,
    zIndex: 5,
    userSelect: "none",
  },
  position: { position: "absolute", zIndex: 1 },
  tint: { position: "absolute", backgroundColor: "rgba(37,99,235,0.18)" },
  faint: { backgroundColor: "rgba(37,99,235,0.08)" },
  focus: { backgroundColor: "rgba(37,99,235,0.3)" },
  badge: {
    backgroundColor: "#2563eb",
    borderRadius: 9,
    paddingHorizontal: 4,
    minWidth: 18,
    height: 18,
    justifyContent: "center",
    alignItems: "center",
  },
  sent: { backgroundColor: theme.colors.foregroundMuted },
  number: { color: "#fff", fontSize: 11, lineHeight: 18, fontWeight: "600" },
}));
