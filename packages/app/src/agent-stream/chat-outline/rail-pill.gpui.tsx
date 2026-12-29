import { memo, useMemo } from "react";
import Animated, { useReducedMotion } from "react-native-reanimated";
import { withUnistyles } from "react-native-unistyles";
import type { Theme } from "@/styles/theme";
import type { ChatOutlinePillProps } from "./rail-pill";

export type { ChatOutlinePillProps };

const PILL_TRANSITION_MS = 140;

interface PillColors {
  resting: string;
  active: string;
  attention: string;
  radius: number;
}

function resolvePillColor(
  colors: PillColors,
  { isActive, hasAttention }: ChatOutlinePillProps,
): string {
  if (hasAttention) return colors.attention;
  return isActive ? colors.active : colors.resting;
}

/** The renderer runs no CSS transition of its own; Reanimated's do the same on the UI side. */
function Pill({ colors, ...props }: ChatOutlinePillProps & { colors: PillColors }) {
  const { width, height } = props;
  const reducedMotion = useReducedMotion();
  const backgroundColor = resolvePillColor(colors, props);
  const style = useMemo(
    () => ({
      width,
      height,
      borderRadius: colors.radius,
      backgroundColor,
      transitionProperty: ["width" as const, "height" as const, "backgroundColor" as const],
      transitionDuration: reducedMotion ? 0 : PILL_TRANSITION_MS,
      transitionTimingFunction: "ease-out" as const,
    }),
    [backgroundColor, colors.radius, height, reducedMotion, width],
  );
  return <Animated.View style={style} />;
}

const ThemedPill = withUnistyles(Pill, (theme: Theme) => ({
  colors: {
    resting: theme.colors.treeGuide,
    active: theme.colors.foregroundExtraMuted,
    attention: theme.colors.foreground,
    radius: theme.borderRadius.full,
  },
}));

export const ChatOutlinePill = memo(function ChatOutlinePill(props: ChatOutlinePillProps) {
  return <ThemedPill {...props} />;
});
