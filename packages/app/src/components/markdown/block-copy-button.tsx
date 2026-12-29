import {
  memo,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type Ref,
} from "react";
import { View } from "react-native";
import Check from "lucide-react-native/icons/check";
import Copy from "lucide-react-native/icons/copy";
import { StyleSheet, withUnistyles } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import { markdownCopyDataSet } from "@/assistant-selection-copy/markup";
import { mutedIconColorMapping } from "@/components/ui/icon-color";
import { smallIconButtonChromeFrameSize } from "@/components/ui/icon-button-chrome";
import { paneContentToolbarIconSize, ToolbarButton } from "@/components/ui/pane-content-toolbar";
import { useIsCompactFormFactor } from "@/constants/layout";
import { useToast } from "@/contexts/toast-api-context";
import type { Theme } from "@/styles/theme";

const ThemedCopy = withUnistyles(Copy, mutedIconColorMapping);
const ThemedCheck = withUnistyles(Check, mutedIconColorMapping);

const COPIED_RESET_MS = 1500;

/** How far the copy glyph sits from the top and trailing edges of its block. */
export function blockCopyGlyphInset(theme: Pick<Theme, "spacing">): number {
  return theme.spacing[2] + theme.spacing[1];
}

/**
 * Room a block reserves so the control never covers its text. Compact layouts always
 * show the control, so it gets a band above the body and the text keeps the full width.
 * Wide layouts usually reveal it on hover, where a band would leave an empty strip above
 * every block, so the text wraps short of it instead.
 */
export function blockCopyRoom(compact: boolean, glyphInset: number) {
  if (compact) {
    return { paddingTop: glyphInset + paneContentToolbarIconSize(compact) + glyphInset };
  }
  return { paddingRight: smallIconButtonChromeFrameSize(compact) + glyphInset };
}

/** How far the button's frame, which overhangs its glyph, is from the edges of its block. */
export function blockCopyFrameInset(compact: boolean, glyphInset: number): number {
  const frame = smallIconButtonChromeFrameSize(compact);
  return glyphInset - (frame - paneContentToolbarIconSize(compact)) / 2;
}

export interface BlockCopyButtonHandle {
  press: () => void;
}

interface BlockCopyButtonProps {
  ref?: Ref<BlockCopyButtonHandle>;
  /** Writes the block to the clipboard. Resolves false, or rejects, when nothing was written. */
  onCopy: () => Promise<boolean>;
  /** The block's own reveal state. Keyboard focus shows the button regardless. */
  visible: boolean;
  /** The keyboard focus is on a stand-in for the button, which has none itself. */
  standsFocused?: boolean;
  label: string;
}

/**
 * The copy control in the top trailing corner of a Markdown block. The block is its
 * positioned ancestor.
 */
export const BlockCopyButton = memo(function BlockCopyButton({
  ref,
  onCopy,
  visible,
  standsFocused = false,
  label,
}: BlockCopyButtonProps) {
  const { t } = useTranslation();
  const toast = useToast();
  const compact = useIsCompactFormFactor();
  const [copied, setCopied] = useState(false);
  const [focused, setFocused] = useState(false);
  const writing = useRef(false);
  const resetRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const focus = useCallback(() => setFocused(true), []);
  const blur = useCallback(() => setFocused(false), []);

  useEffect(
    () => () => {
      if (resetRef.current) clearTimeout(resetRef.current);
    },
    [],
  );

  const handlePress = useCallback(async () => {
    // A slow clipboard must not queue a second write behind the first.
    if (writing.current) return;
    writing.current = true;
    const written = await onCopy()
      .catch(() => false)
      .finally(() => {
        writing.current = false;
      });
    if (!written) {
      toast.error(t("common.errors.unableToCopy"));
      return;
    }
    setCopied(true);
    if (resetRef.current) clearTimeout(resetRef.current);
    resetRef.current = setTimeout(() => setCopied(false), COPIED_RESET_MS);
  }, [onCopy, t, toast]);
  useImperativeHandle(ref, () => ({ press: () => void handlePress() }), [handlePress]);

  const shown = visible || focused;
  const Glyph = copied ? ThemedCheck : ThemedCopy;
  return (
    <View style={styles.corner(compact)} dataSet={markdownCopyDataSet.ignore}>
      <ToolbarButton
        compact={compact}
        label={copied ? t("message.actions.copied") : label}
        tooltipOpen={standsFocused || undefined}
        onPress={handlePress}
        onFocus={focus}
        onBlur={blur}
        style={shown ? styles.shown : styles.hidden}
      >
        <Glyph size={paneContentToolbarIconSize(compact)} />
      </ToolbarButton>
    </View>
  );
});

const styles = StyleSheet.create((theme) => ({
  corner: (compact: boolean) => {
    const inset = blockCopyFrameInset(compact, blockCopyGlyphInset(theme));
    return {
      position: "absolute" as const,
      top: inset,
      right: inset,
      pointerEvents: "box-none" as const,
    };
  },
  shown: { opacity: 1, pointerEvents: "auto" },
  hidden: { opacity: 0, pointerEvents: "none" },
}));
