import type { TextInputProps } from "react-native";
import type { NativePastedFile } from "@/composer/native-pasted-image";
import type { PromptPillDescription } from "@/rich-text";

export interface ReplaceTextOptions {
  /** Record the edit in the editor's native Undo history instead of starting a fresh one. */
  undoable?: boolean;
}

/** Stable for the mounted editor lifetime; reset() owns any inner input replacement. */
export interface EditingTextInputHandle {
  focus(): void;
  blur(): void;
  isFocused(): boolean;
  getText(): string;
  replaceText(
    text: string,
    selection?: { start: number; end: number },
    options?: ReplaceTextOptions,
  ): void;
  setSelection(selection: { start: number; end: number }): void;
  /** Clear the editor and reset its intrinsic layout, preserving focus intent. */
  reset(): void;
  getNativeRef(): unknown;
}

/** A part of the text shown as a pill, at UTF-16 offsets. */
export interface InputToken extends PromptPillDescription {
  start: number;
  end: number;
}

export interface EditingTextInputProps extends Omit<
  TextInputProps,
  "defaultValue" | "onChangeText" | "value"
> {
  initialValue?: string;
  androidIntrinsicHeight?: Readonly<{ minHeight: number; maxHeight: number }>;
  /** Changing this key resets the editor buffer to the current `initialValue`. */
  resetKey?: string | number;
  /** Default is `foregroundMuted`; `extraMuted` is reserved for the composer's empty placeholder. */
  placeholderTone?: "muted" | "extraMuted";
  onChangeText?: (text: string) => void;
  onPasteImages?: (files: readonly NativePastedFile[]) => void;
  /**
   * Rich text was pasted into a GPUI input: returns the text to insert, or null for none.
   * Elsewhere the platform inserts the plain text itself.
   */
  onPasteText?: (paste: { text: string; html: string }) => string | null;
  onPasteError?: (message: string) => void;
  /** Reads the parts of the text that a GPUI input shows as pills. Elsewhere none are shown. */
  tokenize?: (text: string) => readonly InputToken[];
  /** Keeps the text clear of the scroll bar in a GPUI input, as the CSS property does on web. */
  scrollbarGutter?: "stable";
  variant?: "default" | "bottom-sheet";
}
