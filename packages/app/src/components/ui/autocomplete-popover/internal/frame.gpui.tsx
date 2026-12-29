import { useCallback, type ReactElement } from "react";
import { StyleSheet, type View } from "react-native";
import Animated, {
  measure,
  useAnimatedRef,
  useAnimatedStyle,
  useFrameCallback,
  useSharedValue,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { placeAboveAnchor, type PopoverFrameProps } from "./placement";

/**
 * The composer moves without a layout event of its own: a sidebar that opens or closes moves the
 * views around it, and no observer hears about those. So the frame reads the composer's place on
 * every frame it is open, as the native one reads its height.
 */
export function PopoverFrame({
  anchorRef,
  anchorAtRest,
  reservedLift,
  children,
}: PopoverFrameProps): ReactElement {
  "use no memo";
  // React Compiler memoizes effect captures by reading SharedValue.value during render.
  const topInset = useSafeAreaInsets().top;
  const hostRef = useAnimatedRef<View>();
  const anchor = useSharedValue(anchorAtRest);
  const anchorLost = useSharedValue(false);
  const readAnchor = useCallback(() => {
    "worklet";
    if (anchorLost.value) return;
    const box = measure(anchorRef);
    const host = measure(hostRef);
    if (!box || !host) {
      // The composer unmounts a commit before the portal removes this frame. Each failed
      // measure() logs a warning, so stop measuring.
      anchorLost.value = true;
      return;
    }
    const next = {
      x: box.pageX - host.pageX,
      y: box.pageY - host.pageY,
      width: box.width,
      height: box.height,
      hostHeight: host.height,
    };
    const last = anchor.value;
    if (
      next.x !== last.x ||
      next.y !== last.y ||
      next.width !== last.width ||
      next.hostHeight !== last.hostHeight
    ) {
      anchor.value = next;
    }
  }, [anchor, anchorLost, anchorRef, hostRef]);
  useFrameCallback(readAnchor);

  const style = useAnimatedStyle(
    () => ({
      position: "absolute",
      left: anchor.value.x,
      width: anchor.value.width,
      ...placeAboveAnchor({
        anchorTop: anchor.value.y,
        hostHeight: anchor.value.hostHeight,
        reservedLift: reservedLift.value,
        topInset,
      }),
    }),
    [anchor, reservedLift, topInset],
  );

  return (
    <Animated.View
      ref={hostRef}
      style={StyleSheet.absoluteFill}
      pointerEvents="box-none"
      collapsable={false}
    >
      <Animated.View testID="composer-autocomplete-popover" style={style}>
        {children}
      </Animated.View>
    </Animated.View>
  );
}
