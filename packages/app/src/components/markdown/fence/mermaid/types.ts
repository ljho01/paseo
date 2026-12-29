import type { TextStyle, ViewStyle } from "react-native";
export type MarkdownPhase = "streaming" | "complete";
/** The place of a fence in a text that shows its source there. Only the desktop app's text does. */
export interface FenceRoom {
  box: ViewStyle;
  /** Asks for an empty box this high, or with `null` for the source. */
  onHeight: (height: number | null) => void;
}
export interface MarkdownFenceRendererProps {
  code: string;
  phase: MarkdownPhase;
  inheritedStyles: TextStyle;
  textStyle: TextStyle;
  room?: FenceRoom;
}
