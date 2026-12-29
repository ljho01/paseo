import type { EditorState } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import * as Clipboard from "expo-clipboard";
import * as FileSystem from "expo-file-system/legacy";
import { type ReactNode, type Ref, useEffect, useState } from "react";
import { View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { pathToFileUri } from "@/attachments/utils";
import {
  captureGpuiKeyEvent,
  forwardGpuiKeyEvent,
} from "@/keyboard/internal/sources/hardware.gpui";
import {
  registerFocusedTextInput,
  subscribeHardwareKeyboardClaimedShortcuts,
  useKeyboardFocusSurface,
} from "@/keyboard";
// The package is not an npm workspace; the GPUI host autolinks it by path.
import {
  type Chord,
  chordOfCode,
  CodeEditor,
  CodeEditorView,
  type EditorParent,
  type KeyPress,
  typesText,
} from "../../../../../paseo-code-editor/src";

export type { EditorParent } from "../../../../../paseo-code-editor/src";

interface EditorHostProps {
  ref: Ref<EditorParent>;
  label?: string;
}

const clipboard = { readText: Clipboard.getStringAsync, writeText: Clipboard.setStringAsync };

export function EditorFrame({ children }: { children: ReactNode }) {
  return <View style={styles.fill}>{children}</View>;
}

export function EditorHost({ ref, label }: EditorHostProps) {
  const appKeys = useAppKeys();
  const [focused, setFocused] = useState(false);
  useKeyboardFocusSurface("editable", focused);
  useEffect(() => (focused ? registerFocusedTextInput() : undefined), [focused]);
  return (
    <CodeEditor
      ref={ref}
      testID="file-source-editor"
      label={label}
      appKeys={appKeys}
      onKeyPress={offerToApp}
      onFocusChange={setFocused}
      readFile={readFile}
    />
  );
}

export function ReadonlyEditorHost({ ref, label }: EditorHostProps) {
  return <CodeEditor ref={ref} testID="file-source-editor" label={label} onKeyPress={offerToApp} />;
}

export function createEditorView(parent: EditorParent, state: EditorState): EditorView {
  return new CodeEditorView({ parent, state, clipboard });
}

const readFile = (path: string) => FileSystem.readAsStringAsync(pathToFileUri(path));

/** As on the web, the app's shortcuts come first, and what they do not handle is the editor's. */
const offerToApp = (press: KeyPress) => {
  if (captureGpuiKeyEvent(press)) press.preventDefault();
  else forwardGpuiKeyEvent(press, "down");
};

/** The app's shortcuts that the editor would type instead, such as the end of a chord. */
function useAppKeys(): readonly Chord[] {
  const [keys, setKeys] = useState<readonly Chord[]>([]);
  useEffect(
    () =>
      subscribeHardwareKeyboardClaimedShortcuts((shortcuts) => {
        setKeys(shortcuts.flatMap(chordOfCode).filter(typesText));
      }),
    [],
  );
  return keys;
}

const styles = StyleSheet.create({
  fill: { flex: 1, minHeight: 0, minWidth: 0 },
});
