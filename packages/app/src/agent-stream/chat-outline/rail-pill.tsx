import { View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { inlineUnistylesStyle } from "@/styles/unistyles-inline-style";

export interface ChatOutlinePillProps {
  width: number;
  height: number;
  isActive: boolean;
  hasAttention: boolean;
}

export function ChatOutlinePill({ width, height, isActive, hasAttention }: ChatOutlinePillProps) {
  return (
    <View
      style={[
        styles.pill,
        isActive && styles.pillActive,
        hasAttention && styles.pillAttention,
        inlineUnistylesStyle({ width, height }),
      ]}
    />
  );
}

const styles = StyleSheet.create((theme) => ({
  // At rest the pills use low-emphasis chrome so the column stays readable peripherally
  // without competing with the transcript. Attention is the only foreground state.
  pill: {
    borderRadius: theme.borderRadius.full,
    backgroundColor: theme.colors.treeGuide,
    transitionProperty: "width, height, background-color",
    transitionDuration: "140ms",
    transitionTimingFunction: "ease-out",
  },
  pillActive: {
    backgroundColor: theme.colors.foregroundExtraMuted,
  },
  pillAttention: {
    backgroundColor: theme.colors.foreground,
  },
}));
