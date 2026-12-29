import {
  type Ref,
  useCallback,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { StyleSheet, View, type ViewProps } from "react-native";
import NativeCodeEditorView, { Commands } from "./CodeEditorNativeComponent";
import { readDroppedFiles } from "./dropped-files";
import type { CodeEditorView, EditorParent } from "./editor-view";
import type { Chord, KeyPress } from "./keys";
import { CodeEditorPanels } from "./panels";
import type { SurfaceEvent } from "./surface";

interface CodeEditorProps {
  ref: Ref<EditorParent>;
  testID?: string;
  label?: string;
  /** Keys that would type something, had the app no use for them. */
  appKeys?: readonly Chord[];
  /** Sees the other keys before the editor, which leaves one alone whose default is prevented. */
  onKeyPress?: (press: KeyPress) => void;
  /** The text, not a panel, got or lost the focus. */
  onFocusChange?: (focused: boolean) => void;
  /** The text of a file on this computer, which is inserted when the file is dropped. */
  readFile?: (path: string) => Promise<string>;
}

type FileDropEvent = Readonly<{
  nativeEvent: Readonly<{ files?: ReadonlyArray<{ path: string }>; x: number; y: number }>;
}>;

type NativeEvent = Readonly<{ nativeEvent: Readonly<{ event: string }> }>;
type NativeRef = React.ComponentRef<typeof NativeCodeEditorView>;

/** Shows the `CodeEditorView` that was made with its ref as `parent`. */
export function CodeEditor(props: CodeEditorProps) {
  const { ref, testID, label, appKeys, onKeyPress, onFocusChange, readFile } = props;
  const [view, setView] = useState<CodeEditorView | null>(null);
  const native = useRef<NativeRef>(null);
  const focusRequested = useRef(false);
  const parent = useMemo<EditorParent>(
    () => ({
      show: setView,
      hide: (hidden) => setView((shown) => (shown === hidden ? null : shown)),
      focus() {
        if (native.current) Commands.focus(native.current);
        else focusRequested.current = true;
      },
    }),
    [],
  );
  useImperativeHandle(ref, () => parent, [parent]);
  const setNative = useCallback((node: NativeRef | null) => {
    native.current = node;
    if (!node || !focusRequested.current) return;
    focusRequested.current = false;
    Commands.focus(node);
  }, []);
  const receive = useCallback(
    ({ nativeEvent }: NativeEvent) => {
      const event = JSON.parse(nativeEvent.event) as SurfaceEvent;
      if (event.type === "focus") onFocusChange?.(event.focused);
      view?.receive(event, onKeyPress);
    },
    [onFocusChange, onKeyPress, view],
  );
  const fileDrops = useMemo(() => {
    if (!view || !readFile) return null;
    const onDrop = async ({ nativeEvent: { files = [], x, y } }: FileDropEvent) => {
      const paths = files.map((file) => file.path);
      const text = (await readDroppedFiles(paths, readFile)).join(view.state.lineBreak);
      view.receive({ type: "drop", text, x, y });
    };
    return { acceptsFiles: true, onDrop } as ViewProps;
  }, [readFile, view]);
  useEffect(() => view?.setAppKeys(appKeys ?? []), [appKeys, view]);
  return (
    <View testID={testID} accessibilityLabel={label} style={styles.editor}>
      {view ? <CodeEditorPanels view={view} edge="top" /> : null}
      {view ? (
        <NativeCodeEditorView
          key={view.id}
          ref={setNative}
          editor={view.id}
          style={styles.text}
          onEditorEvent={receive}
          {...fileDrops}
        />
      ) : null}
      {view ? <CodeEditorPanels view={view} edge="bottom" /> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  editor: { flex: 1, minHeight: 0, overflow: "hidden" },
  text: { flex: 1, minHeight: 0 },
});
