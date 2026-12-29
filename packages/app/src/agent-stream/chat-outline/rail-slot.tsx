import { memo, useCallback } from "react";
import {
  Pressable,
  Text,
  View,
  type GestureResponderEvent,
  type PointerEvent as RNPointerEvent,
} from "react-native";
import { StyleSheet } from "react-native-unistyles";
import {
  CHAT_OUTLINE_POPOVER_GAP,
  CHAT_OUTLINE_RAIL_WIDTH,
  CHAT_OUTLINE_SLOT_HEIGHT,
} from "./geometry";
import { ChatOutlinePill } from "./rail-pill";

const RAIL_WIDTH = CHAT_OUTLINE_RAIL_WIDTH;
const SLOT_HEIGHT = CHAT_OUTLINE_SLOT_HEIGHT;
const RESTING_PILL_HEIGHT = 2;
const MAGNIFIED_PILL_HEIGHT = 4;
const RESTING_PILL_WIDTH = 10;
const ACTIVE_PILL_WIDTH = 18;
const MAGNIFIED_PILL_WIDTH = 26;
const PREVIEW_WIDTH = 260;
const PREVIEW_HEIGHT = 48;
const PREVIEW_GAP = CHAT_OUTLINE_POPOVER_GAP;

interface ChatOutlineSlotProps {
  index: number;
  label: string;
  testID: string;
  preview?: string;
  fixedHeight?: boolean;
  isActive: boolean;
  hasAttention: boolean;
  magnification: number;
  onHover: (index: number, pointerType?: string) => void;
  onFocusChange: (index: number, focused: boolean) => void;
  onPress: (index: number, event?: GestureResponderEvent) => void;
}

export const ChatOutlineSlot = memo(function ChatOutlineSlot({
  index,
  label,
  testID,
  preview,
  fixedHeight = false,
  isActive,
  hasAttention,
  magnification,
  onHover,
  onFocusChange,
  onPress,
}: ChatOutlineSlotProps) {
  const handlePress = useCallback(
    (event: GestureResponderEvent) => onPress(index, event),
    [index, onPress],
  );
  const handlePointerEnter = useCallback(
    (event: RNPointerEvent) => onHover(index, event.nativeEvent.pointerType),
    [index, onHover],
  );
  const handleFocus = useCallback(() => onFocusChange(index, true), [index, onFocusChange]);
  const handleBlur = useCallback(() => onFocusChange(index, false), [index, onFocusChange]);

  // The pill grows inside a slot that never moves, so magnification can never pull the hit
  // target out from under the pointer.
  const restingWidth = isActive ? ACTIVE_PILL_WIDTH : RESTING_PILL_WIDTH;
  const pillWidth = restingWidth + magnification * (MAGNIFIED_PILL_WIDTH - restingWidth);
  const pillHeight =
    RESTING_PILL_HEIGHT + magnification * (MAGNIFIED_PILL_HEIGHT - RESTING_PILL_HEIGHT);

  return (
    <View style={fixedHeight ? styles.slotFixed : styles.slot} onPointerEnter={handlePointerEnter}>
      <Pressable
        style={styles.target}
        onPress={handlePress}
        onFocus={handleFocus}
        onBlur={handleBlur}
        accessibilityRole="tab"
        aria-selected={isActive}
        accessibilityLabel={label}
        testID={testID}
      >
        <ChatOutlinePill
          width={pillWidth}
          height={pillHeight}
          isActive={isActive}
          hasAttention={hasAttention}
        />
      </Pressable>
      {preview !== undefined && hasAttention ? (
        <View style={styles.preview} aria-hidden testID="chat-outline-preview">
          <Text style={styles.previewText} numberOfLines={2}>
            {preview}
          </Text>
        </View>
      ) : null}
    </View>
  );
});

const styles = StyleSheet.create((theme) => ({
  // Slots tile the rail with no gaps, so every pixel of the column belongs to a prompt even
  // when a long conversation squeezes them well below their resting height.
  slot: {
    width: RAIL_WIDTH,
    flexBasis: SLOT_HEIGHT,
    flexShrink: 1,
    alignItems: "center",
    justifyContent: "center",
  },
  slotFixed: {
    width: RAIL_WIDTH,
    height: SLOT_HEIGHT,
    alignItems: "center",
    justifyContent: "center",
  },
  // Pills share one left rail and grow rightward, so magnification reads as a bulge moving
  // with the pointer instead of every tick breathing about its own centre.
  target: {
    width: "100%",
    height: "100%",
    alignItems: "flex-start",
    justifyContent: "center",
    paddingLeft: theme.spacing[1],
    borderRadius: theme.borderRadius.base,
  },
  preview: {
    position: "absolute",
    left: RAIL_WIDTH + PREVIEW_GAP,
    top: "50%",
    marginTop: -PREVIEW_HEIGHT / 2,
    width: PREVIEW_WIDTH,
    height: PREVIEW_HEIGHT,
    justifyContent: "center",
    paddingHorizontal: theme.spacing[3],
    borderRadius: theme.borderRadius.lg,
    borderWidth: theme.borderWidth[1],
    borderColor: theme.colors.border,
    backgroundColor: theme.colors.surface2,
    pointerEvents: "none",
    ...theme.shadow.md,
  },
  previewText: {
    fontSize: theme.fontSize.sm,
    color: theme.colors.foreground,
  },
}));
