import { memo, useCallback, useState } from "react";
import { Text, View, type NativeSyntheticEvent, type TargetedEvent } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { PressHighlight } from "@/components/ui/press-highlight";
import { CHAT_OUTLINE_LIST_ROW_HEIGHT } from "./geometry";
import type { ChatOutlinePrompt } from "./model";

interface OutlineListRowProps {
  prompt: ChatOutlinePrompt;
  index: number;
  totalPrompts: number;
  isActive: boolean;
  isFollowing: boolean;
  isInHoveredRange: boolean;
  onSelect: (seq: number) => void;
}

interface RowVisualState {
  hovered?: boolean;
}

export const OutlineListRow = memo(function OutlineListRow({
  prompt,
  index,
  totalPrompts,
  isActive,
  isFollowing,
  isInHoveredRange,
  onSelect,
}: OutlineListRowProps) {
  const [isFocused, setIsFocused] = useState(false);

  const handlePress = useCallback(() => {
    onSelect(prompt.seq);
  }, [onSelect, prompt.seq]);

  const handleFocus = useCallback((event: NativeSyntheticEvent<TargetedEvent>) => {
    const target = event.target as unknown as Element | null;
    const focusVisible = target?.matches?.(":focus-visible") ?? true;
    setIsFocused(focusVisible);
  }, []);

  const handleBlur = useCallback(() => {
    setIsFocused(false);
  }, []);

  const titleStyle = useCallback(
    (hovered: boolean) => {
      if (isFollowing) {
        return [
          styles.rowTitle,
          isInHoveredRange || isActive || hovered || isFocused
            ? styles.rowTitleHighlighted
            : styles.rowTitleDimmed,
        ];
      }
      return [
        styles.rowTitle,
        isActive || hovered || isFocused ? styles.rowTitleHighlighted : null,
      ];
    },
    [isActive, isFocused, isFollowing, isInHoveredRange],
  );

  const rowStyle = useCallback(
    ({ hovered }: RowVisualState) => [
      styles.row,
      Boolean(hovered) && styles.rowHovered,
      isFocused && styles.rowFocused,
    ],
    [isFocused],
  );

  const renderContent = useCallback(
    ({ hovered }: RowVisualState) => (
      <>
        <View style={styles.markerSlot}>
          {isActive ? <View style={styles.markerActivePill} /> : null}
        </View>
        <Text style={titleStyle(Boolean(hovered))} numberOfLines={1} ellipsizeMode="tail">
          {prompt.preview}
        </Text>
        <Text style={styles.rowIndex}>{index + 1}</Text>
      </>
    ),
    [index, isActive, prompt.preview, titleStyle],
  );

  return (
    <PressHighlight
      onPress={handlePress}
      onFocus={handleFocus}
      onBlur={handleBlur}
      role="option"
      aria-selected={isActive}
      accessibilityLabel={`${index + 1} of ${totalPrompts}: ${prompt.preview}`}
      testID={`chat-outline-list-row-${prompt.seq}`}
      style={rowStyle}
      highlightStyle={styles.rowHovered}
    >
      {renderContent}
    </PressHighlight>
  );
});

const styles = StyleSheet.create((theme) => ({
  row: {
    height: CHAT_OUTLINE_LIST_ROW_HEIGHT,
    flexDirection: "row",
    alignItems: "center",
    gap: theme.spacing[2],
    marginHorizontal: theme.spacing[1],
    paddingHorizontal: theme.spacing[2],
    borderWidth: theme.borderWidth[1],
    borderColor: "transparent",
    borderRadius: theme.borderRadius.md,
    outlineWidth: 0,
    outlineColor: "transparent",
  },
  rowHovered: {
    backgroundColor: theme.colors.surface2,
  },
  rowFocused: {
    backgroundColor: theme.colors.surface2,
    borderColor: theme.colors.borderFocus,
  },
  markerSlot: {
    width: 10,
    alignItems: "flex-start",
    justifyContent: "center",
  },
  markerActivePill: {
    width: 8,
    height: 2,
    borderRadius: theme.borderRadius.full,
    backgroundColor: theme.colors.foreground,
  },
  rowTitle: {
    flex: 1,
    minWidth: 0,
    fontSize: theme.fontSize.base,
    color: theme.colors.foregroundMuted,
  },
  rowTitleDimmed: {
    color: theme.colors.foregroundExtraMuted,
  },
  rowTitleHighlighted: {
    color: theme.colors.foreground,
  },
  rowIndex: {
    minWidth: 26,
    textAlign: "right",
    fontSize: theme.fontSize.sm,
    color: theme.colors.foregroundExtraMuted,
    fontVariant: ["tabular-nums"],
  },
}));
