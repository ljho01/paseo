import { forwardRef, useCallback, useImperativeHandle, useRef, type ComponentRef } from "react";
import { TextInput, type TextInputProps } from "react-native";
import { isRasterImageFile } from "@/attachments/file-types";
import { reportNativeUserActivity } from "@/hooks/native-user-activity";
import type { NativePastedFile } from "@/composer/native-pasted-image";
import type { EditingTextInputHandle, EditingTextInputProps } from "./types";

/** The methods and paste answer GPUI adds to `TextInput`, which React Native's types do not list. */
type GpuiTextInput = ComponentRef<typeof TextInput> & {
  replaceText(
    text: string,
    options: { selection?: { start: number; end: number }; undoable: boolean },
  ): void;
  setSelection(start: number, end: number): void;
};

interface GpuiPasteEvent {
  nativeEvent: {
    files: readonly NativePastedFile[];
    pasteId?: number;
    text?: string;
    html?: string;
  };
}

/**
 * GPUI's input lays itself out again for new text and keeps focus and its input method across it,
 * so one input serves the editor for its whole life, a reset included.
 */
export const EditingTextInput = forwardRef<EditingTextInputHandle, EditingTextInputProps>(
  function EditingTextInputGpui(allProps, ref) {
    const {
      initialValue = "",
      onChangeText,
      onPasteImages,
      onPasteText,
      onPasteError: _,
      variant: __,
      androidIntrinsicHeight: ___,
      value: ____,
      defaultValue: _____,
      ...props
    } = allProps as EditingTextInputProps & { value?: unknown; defaultValue?: unknown };
    const inputRef = useRef<GpuiTextInput | null>(null);
    const initialTextRef = useRef(initialValue);
    const textRef = useRef(initialTextRef.current);

    useImperativeHandle(
      ref,
      () => ({
        focus: () => inputRef.current?.focus(),
        blur: () => inputRef.current?.blur(),
        isFocused: () => inputRef.current?.isFocused() ?? false,
        getText: () => textRef.current,
        replaceText: (nextText, selection, options) => {
          textRef.current = nextText;
          inputRef.current?.replaceText(nextText, {
            selection,
            undoable: options?.undoable === true,
          });
        },
        setSelection: (selection) => {
          inputRef.current?.setSelection(selection.start, selection.end);
        },
        reset: () => {
          textRef.current = "";
          inputRef.current?.replaceText("", { undoable: false });
        },
        getNativeRef: () => inputRef.current,
      }),
      [],
    );

    const handleChangeText = useCallback(
      (nextText: string) => {
        // The input also reports a composition's steps that leave the text as it was.
        if (nextText === textRef.current) return;
        textRef.current = nextText;
        reportNativeUserActivity();
        onChangeText?.(nextText);
      },
      [onChangeText],
    );
    const handlePaste = useCallback(
      ({ nativeEvent: { files, pasteId, text = "", html = "" } }: GpuiPasteEvent) => {
        const images = files.filter(({ fileName, type }) =>
          isRasterImageFile({ name: fileName, type }),
        );
        if (images.length > 0) onPasteImages?.(images);
        if (pasteId === undefined) return undefined;
        return onPasteText ? onPasteText({ text, html }) : text;
      },
      [onPasteImages, onPasteText],
    );
    const takesPaste = onPasteImages !== undefined || onPasteText !== undefined;

    return (
      <TextInput
        {...props}
        {...((takesPaste ? { onPaste: handlePaste } : undefined) as TextInputProps | undefined)}
        ref={inputRef as React.Ref<TextInput>}
        defaultValue={initialTextRef.current}
        onChangeText={handleChangeText}
      />
    );
  },
);
