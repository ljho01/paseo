import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Animated, View, type ActivityIndicatorProps, type ViewStyle } from "react-native";
import Svg, { Circle } from "react-native-svg";
import { useIndicatorMotion } from "@/components/indicator-motion";
import { sharedIndicatorClock, useRunningClock } from "@/components/indicator-motion/clock";
import { getIndicatorSteps } from "@/components/indicator-motion/steps";

interface LoadingSpinnerProps {
  color: string;
  size?: ActivityIndicatorProps["size"];
  style?: ActivityIndicatorProps["style"];
  /** What is loading. Screen readers announce "Loading" when this is absent. */
  accessibilityLabel?: string;
}

const SIZES = { small: 20, large: 36 };

// One turn takes 750 ms, which is not a whole number of indicator steps. Two turns are.
const TWO_TURNS_MS = 1500;
const rotation = sharedIndicatorClock
  .cycle(TWO_TURNS_MS, { steps: getIndicatorSteps(TWO_TURNS_MS) })
  .interpolate({ inputRange: [0, TWO_TURNS_MS], outputRange: ["0deg", "720deg"] });
const turning = { transform: [{ rotate: rotation }] };

const container: ViewStyle = { alignItems: "center", justifyContent: "center" };

/** The ring React Native Web's `ActivityIndicator` draws, turned by the native animation driver. */
export function LoadingSpinner({
  color,
  size = "small",
  style,
  accessibilityLabel,
}: LoadingSpinnerProps) {
  const { t } = useTranslation();
  // Like the platform's own, a spinner turns under reduced motion too: that it moves is what it says.
  const motion = useIndicatorMotion();
  useRunningClock(sharedIndicatorClock, motion !== "held");

  const diameter = typeof size === "number" ? size : SIZES[size];
  const ringStyle = useMemo(() => [{ width: diameter, height: diameter }, turning], [diameter]);
  return (
    <View
      style={[container, style]}
      accessibilityRole="progressbar"
      accessibilityLabel={accessibilityLabel ?? t("common.loading")}
    >
      <Animated.View style={ringStyle}>
        <Svg width={diameter} height={diameter} viewBox="0 0 32 32">
          <Circle cx={16} cy={16} r={14} fill="none" stroke={color} strokeWidth={4} opacity={0.2} />
          <Circle
            cx={16}
            cy={16}
            r={14}
            fill="none"
            stroke={color}
            strokeWidth={4}
            strokeDasharray={80}
            strokeDashoffset={60}
          />
        </Svg>
      </Animated.View>
    </View>
  );
}
