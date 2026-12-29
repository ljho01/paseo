import { useMemo } from "react";
import { Animated, type StyleProp, View, type ViewStyle } from "react-native";
import { useIndicatorMotion } from "@/components/indicator-motion";
import { sharedIndicatorClock, useRunningClock } from "@/components/indicator-motion/clock";
import { getIndicatorSteps } from "@/components/indicator-motion/steps";

const PULSE_MS = 2000;
const RESTING_STYLE: ViewStyle = { opacity: 0.4 };
const pulsing = {
  opacity: sharedIndicatorClock
    .cycle(PULSE_MS, { steps: getIndicatorSteps(PULSE_MS) })
    .interpolate({ inputRange: [0, PULSE_MS / 2, PULSE_MS], outputRange: [0.4, 0.8, 0.4] }),
};

/** Opaque handle shared by a skeleton's shapes so they animate in lockstep. */
class SkeletonPulseHandle {
  readonly #resting: boolean;

  constructor(resting: boolean) {
    this.#resting = resting;
  }

  static isResting(handle: SkeletonPulseHandle): boolean {
    return handle.#resting;
  }
}

export type { SkeletonPulseHandle };

const PULSING_HANDLE = new SkeletonPulseHandle(false);
const RESTING_HANDLE = new SkeletonPulseHandle(true);

/** Runs the shared indicator clock while a skeleton is seen, so its shapes pulse together. */
export function useSkeletonPulse(): SkeletonPulseHandle {
  const motion = useIndicatorMotion();
  useRunningClock(sharedIndicatorClock, motion === "moving");
  return motion === "resting" ? RESTING_HANDLE : PULSING_HANDLE;
}

/** A placeholder shape; `style` sets its size, radius and color. */
export function SkeletonPulse({
  pulse,
  style,
  testID = "skeleton-pulse",
}: {
  pulse: SkeletonPulseHandle;
  style: StyleProp<ViewStyle>;
  testID?: string;
}) {
  const resting = SkeletonPulseHandle.isResting(pulse);
  const pulseStyle = useMemo(() => [style, resting ? RESTING_STYLE : pulsing], [resting, style]);
  if (resting) return <View style={pulseStyle as StyleProp<ViewStyle>} testID={testID} />;
  return <Animated.View style={pulseStyle} testID={testID} />;
}
