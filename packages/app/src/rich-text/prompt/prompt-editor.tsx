import React, {
  useCallback,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactElement,
} from "react";
import {
  Platform,
  Text,
  type NativeSyntheticEvent,
  type TextInputSelectionChangeEventData,
  type TextLayoutEvent,
  type TextStyle,
} from "react-native";
import { EditingTextInput, type EditingTextInputHandle } from "@/components/ui/text-input";
import { usesDesktopPresentation } from "@/constants/presentation";
import { useStableEvent } from "@/hooks/use-stable-event";
import type {
  PromptEditorHandle,
  PromptEditorProps,
  PromptLocalFile,
  PromptReplaceOptions,
  PromptSelection,
} from "./types";
import { useKeyPress, useResetKey } from "./plain-input";

// Plain implementation: the platform text input. It shows pills only where that input draws them,
// from `tokenPill`, and cannot measure character offsets. The caret keeps the platform's color, and
// so does the selection outside the desktop.

const LINE_MEASUREMENT_STYLE: TextStyle = {
  position: "absolute",
  top: 0,
  left: 0,
  right: 0,
  opacity: 0,
  maxHeight: undefined,
  minHeight: undefined,
  height: undefined,
};

function endOf(text: string): PromptSelection {
  return { start: text.length, end: text.length };
}

// A native input refuses new text while the user is typing into it, and keeps the height of the
// text it had. Another document therefore gets another input.
export function PromptEditor(props: PromptEditorProps): ReactElement {
  return <DocumentEditor key={props.documentKey} {...props} />;
}

function DocumentEditor(props: PromptEditorProps): ReactElement {
  const {
    ref,
    initialText,
    resetKey,
    placeholder,
    accessibilityLabel,
    editable,
    autoFocus,
    minHeight,
    maxHeight,
    fullscreen,
    appearance,
    trailingInset,
    reserveEnter,
    onChangeText,
    onSelectionChange,
    onKeyPress,
    onPaste,
    onPasteError,
    onFocus,
    onBlur,
    onRenderedLinesChange,
    tokenize,
    tokenPill,
    testID,
  } = props;
  const inputRef = useRef<EditingTextInputHandle | null>(null);
  const selectionRef = useRef(endOf(initialText));
  // Native text inputs report no line count, so an invisible copy of the text reports it. Without
  // a caller that asks for the count there is no copy, and typing renders nothing here.
  const [measuredText, setMeasuredText] = useState(initialText);
  const countsLines = onRenderedLinesChange !== undefined;
  const measureText = useStableEvent((text: string) => {
    if (countsLines) setMeasuredText(text);
  });
  useLayoutEffect(() => {
    if (countsLines) setMeasuredText(inputRef.current?.getText() ?? "");
  }, [countsLines]);

  const replaceText = useCallback(
    (text: string, selection?: PromptSelection, options?: PromptReplaceOptions) => {
      // Reloading the text already shown leaves the native caret, and so the snapshot, where it is.
      const reloadsShownText = selection === undefined && text === inputRef.current?.getText();
      if (!reloadsShownText) selectionRef.current = selection ?? endOf(text);
      measureText(text);
      // Without a requested selection the native input keeps its own caret, as it did before the seam.
      inputRef.current?.replaceText(text, selection, options);
    },
    [measureText],
  );

  const getSnapshot = useCallback(
    () => ({ text: inputRef.current?.getText() ?? "", selection: selectionRef.current }),
    [],
  );

  useImperativeHandle(
    ref,
    (): PromptEditorHandle => ({
      focus: () => inputRef.current?.focus(),
      blur: () => inputRef.current?.blur(),
      isFocused: () => inputRef.current?.isFocused() ?? false,
      getText: () => inputRef.current?.getText() ?? "",
      getSnapshot,
      replaceText: (text, selection, options) =>
        replaceText(text, selection, { undoable: options?.undoable !== false }),
      setSelection: (selection) => {
        selectionRef.current = selection;
        inputRef.current?.setSelection(selection);
      },
      reset: () => {
        selectionRef.current = endOf("");
        measureText("");
        inputRef.current?.reset();
      },
    }),
    [getSnapshot, measureText, replaceText],
  );

  useResetKey({ resetKey, initialText, replaceText });

  // A browser takes the focus of an editor that stops being editable. A native input keeps it, and
  // keys typed while something covers the editor would reach it once it is editable again.
  useLayoutEffect(() => {
    if (usesDesktopPresentation && !editable) inputRef.current?.blur();
  }, [editable]);

  const handleChangeText = useCallback(
    (text: string) => {
      measureText(text);
      onChangeText(text);
    },
    [measureText, onChangeText],
  );

  const handleSelectionChange = useCallback(
    (event: NativeSyntheticEvent<TextInputSelectionChangeEventData>) => {
      const start = event.nativeEvent.selection?.start ?? 0;
      const end = event.nativeEvent.selection?.end ?? start;
      selectionRef.current = { start, end };
      onSelectionChange({ start, end });
    },
    [onSelectionChange],
  );

  // Key presses cannot be cancelled here, so `submitBehavior` reserves Enter instead.
  const handleKeyPress = useKeyPress({ getSnapshot, onKeyPress });

  // iOS and Android paste text themselves and report only files.
  const handlePasteImages = useCallback(
    (files: readonly PromptLocalFile[]) => {
      onPaste?.({
        text: "",
        html: null,
        files: files.map((file) => ({ kind: "uri" as const, ...file })),
      });
    },
    [onPaste],
  );

  const handlePasteText = useCallback(
    (paste: { text: string; html: string }) =>
      onPaste ? onPaste({ ...paste, files: [] }) : paste.text,
    [onPaste],
  );

  const handleTextLayout = useCallback(
    (event: TextLayoutEvent) => onRenderedLinesChange?.(event.nativeEvent.lines.length),
    [onRenderedLinesChange],
  );

  // No lineHeight on iOS and Android: React Native applies it as a span over the text, and an empty
  // trailing line is laid out from the font's own metrics on some devices, so the input jumps when
  // the first character lands on a new line. The font's natural line box is the same for every line.
  const textStyle = useMemo(
    () => [
      {
        // Preserve the caller's controls when an ancestor constrains an overlong prompt.
        flexShrink: 1,
        width: "100%" as const,
        color: appearance.textColor,
        fontFamily: appearance.fontFamily,
        fontSize: appearance.fontSize,
        // The frame around the prompt shows the focus.
        ...(usesDesktopPresentation && { lineHeight: appearance.lineHeight, outlineWidth: 0 }),
      },
      fullscreen
        ? { flex: 1, height: "100%" as const, textAlignVertical: "top" as const }
        : { minHeight, maxHeight },
      trailingInset > 0 ? { paddingRight: trailingInset } : null,
    ],
    [appearance, fullscreen, maxHeight, minHeight, trailingInset],
  );
  const readPills = useMemo(() => {
    if (!tokenize || !tokenPill) return undefined;
    return (text: string) =>
      tokenize(text).map(({ start, end, ...token }) =>
        Object.assign(tokenPill(token), { start, end }),
      );
  }, [tokenPill, tokenize]);
  const usesIntrinsicHeight = Platform.OS === "android" && !fullscreen;
  const intrinsicHeight = useMemo(() => ({ minHeight, maxHeight }), [maxHeight, minHeight]);

  return (
    <>
      {fullscreen || !onRenderedLinesChange ? null : (
        <Text
          // A retained node with the same layout emits no new event for the next draft.
          key={resetKey}
          accessible={false}
          pointerEvents="none"
          style={[textStyle, LINE_MEASUREMENT_STYLE]}
          onTextLayout={handleTextLayout}
        >
          {`${measuredText}​`}
        </Text>
      )}
      <EditingTextInput
        ref={inputRef}
        initialValue={initialText}
        placeholder={placeholder}
        placeholderTextColor={appearance.placeholderColor}
        {...(usesDesktopPresentation && {
          selectionColor: appearance.selectionColor,
          scrollbarGutter: "stable" as const,
          // The web editor leaves the spaces around a deleted or dragged word as they are.
          smartInsertDelete: false,
          contentEditable: true,
        })}
        accessibilityLabel={accessibilityLabel}
        testID={testID}
        style={textStyle}
        {...(readPills && { tokenize: readPills })}
        {...(usesIntrinsicHeight && {
          androidIntrinsicHeight: intrinsicHeight,
          textAlignVertical: "top" as const,
        })}
        multiline
        submitBehavior={reserveEnter ? "submit" : undefined}
        scrollEnabled
        editable={editable}
        autoFocus={autoFocus}
        onChangeText={handleChangeText}
        onSelectionChange={handleSelectionChange}
        onKeyPress={onKeyPress ? handleKeyPress : undefined}
        onPasteImages={onPaste ? handlePasteImages : undefined}
        onPasteText={onPaste ? handlePasteText : undefined}
        onPasteError={onPasteError}
        onFocus={onFocus}
        onBlur={onBlur}
      />
    </>
  );
}
