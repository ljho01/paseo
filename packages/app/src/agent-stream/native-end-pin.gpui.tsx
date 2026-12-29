import { forwardRef, type ComponentType, type ReactNode, type RefAttributes } from "react";
import { Animated, type ScrollView, type ScrollViewProps } from "react-native";
import type { EndPinMode, EndPinnedScrollViewProps, InitialEndPinMode } from "./native-end-pin";

export type { EndPinMode, EndPinnedScrollViewProps, InitialEndPinMode };

export interface GpuiAnimatedScrollViewProps extends ScrollViewProps {
  pinToEnd?: boolean;
  repinToEnd?: boolean;
  children?: ReactNode;
}

export interface GpuiEndPinnedScrollViewProps extends EndPinnedScrollViewProps {
  /** Take the pin again in the event that scrolls back to the end. */
  repinToEnd?: boolean;
}

type GpuiScrollViewComponent = ComponentType<
  GpuiAnimatedScrollViewProps & RefAttributes<ScrollView>
>;

const KEEPS_FIRST_VISIBLE = { minIndexForVisible: 0 };

const GpuiAnimatedScrollView = Animated.ScrollView as unknown as GpuiScrollViewComponent;

// GPUI's native ScrollView snaps `scroll_y = max_scroll_y` synchronously during
// `ViewStore::apply_batch` before Frame 1 paints, and GPUI markdown measures synchronously
// during Yoga's first layout pass, so cached chats can render visible at the bottom on Frame 1.
export function getInitialEndPinMode(): InitialEndPinMode {
  return "synchronous";
}

export function createGpuiEndPinnedScrollView(ScrollComponent: GpuiScrollViewComponent) {
  return forwardRef<ScrollView, GpuiEndPinnedScrollViewProps>(function EndPinnedScrollView(
    { endPinMode, children, maintainVisibleContentPosition, ...rest },
    ref,
  ) {
    return (
      <ScrollComponent
        {...rest}
        ref={ref}
        pinToEnd={endPinMode !== "off"}
        // A pin comes before it. The scroll that ends the pin mounts rows in the same commit as
        // LegendList's first adjustment, and that commit still counts with the props before it.
        maintainVisibleContentPosition={maintainVisibleContentPosition ?? KEEPS_FIRST_VISIBLE}
      >
        {children}
      </ScrollComponent>
    );
  });
}

export const EndPinnedScrollView = createGpuiEndPinnedScrollView(GpuiAnimatedScrollView);
