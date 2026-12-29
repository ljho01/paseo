import {
  type ComponentProps,
  type ElementRef,
  useCallback,
  useImperativeHandle,
  useRef,
} from "react";
import * as Clipboard from "expo-clipboard";
import { subscribeHardwareKeyboardClaimedShortcuts } from "@/keyboard";
import { readDesktopFile } from "@/terminal/drop/terminal-file-drop";
import { readClipboardImage } from "@/terminal/file-paste/clipboard-image";
import {
  createGpuiTerminalEmulator,
  type GhosttySurfaceProps,
  type GhosttyTerminalNative,
} from "@/terminal/gpui-emulator";
// The package is not an npm workspace; the GPUI host autolinks it by path.
import {
  GhosttyTerminalView,
  GhosttyTerminalViewCommands as commands,
  NativeGhosttyTerminal as native,
  toExactArrayBuffer,
} from "../../../paseo-ghostty-terminal/src";

type NativeProps = ComponentProps<typeof GhosttyTerminalView>;

const terminal: GhosttyTerminalNative = {
  createSession: (id, config) => native.createSession(id, config),
  destroySession: (id) => native.destroySession(id),
  writeOutput: (id, data) => native.writeOutput(id, toExactArrayBuffer(data)),
  replayBegin: (id) => native.replayBegin(id),
  replayData: (id, data) => native.replayData(id, toExactArrayBuffer(data)),
  replayEnd: (id) => native.replayEnd(id),
  resize: (id, cols, rows) => native.resize(id, cols, rows),
  setTheme: (id, theme) => native.setTheme(id, theme),
  setScrollback: (id, lines) => native.setScrollback(id, lines),
  clear: (id) => native.clear(id),
  getSelection: (id) => native.getSelection(id),
  find: (id, query, direction) => native.find(id, query, direction),
  endFind: (id) => native.endFind(id),
  onInputModeChange: (listener) => {
    const subscription = native.onInputModeChange(listener);
    return () => subscription.remove();
  },
  onClipboardWrite: (listener) => {
    const subscription = native.onClipboardWrite(listener);
    return () => subscription.remove();
  },
  onReply: (listener) => {
    const subscription = native.onReply(listener);
    return () => subscription.remove();
  },
};

function GhosttySurface({
  ref,
  onInput,
  onGridResize,
  onSelectionChange,
  onFilePaste,
  onFindRequest,
  onFindResult,
  onLinkText,
  onLinkOpen,
  ...props
}: GhosttySurfaceProps) {
  const view = useRef<ElementRef<typeof GhosttyTerminalView>>(null);

  useImperativeHandle(
    ref,
    () => ({
      focus: () => {
        if (view.current) commands.focus(view.current);
      },
      blur: () => {
        if (view.current) commands.blur(view.current);
      },
      paste: (text) => {
        if (view.current) commands.paste(view.current, text);
      },
      setLinks: (line, links) => {
        if (!view.current) return;
        const starts = links.map(({ start }) => start);
        const ends = links.map(({ end }) => end);
        commands.setLinks(view.current, line, starts, ends);
      },
      setFindField: ({ width, height }) => {
        if (view.current) commands.setFindField(view.current, width, height);
      },
    }),
    [],
  );

  const handleInput = useCallback<NonNullable<NativeProps["onTerminalInput"]>>(
    ({ nativeEvent }) => onInput(nativeEvent.data),
    [onInput],
  );
  const handleResize = useCallback<NonNullable<NativeProps["onTerminalResize"]>>(
    ({ nativeEvent: { cols, rows } }) => onGridResize({ cols, rows }),
    [onGridResize],
  );
  const handleSelectionChange = useCallback<NonNullable<NativeProps["onTerminalSelectionChange"]>>(
    ({ nativeEvent }) => onSelectionChange(nativeEvent.hasSelection),
    [onSelectionChange],
  );
  const handleFilePaste = useCallback<NonNullable<NativeProps["onTerminalFilePaste"]>>(
    ({ nativeEvent: { paths } }) => {
      if (paths.length === 0) onFilePaste(readClipboardImage());
      for (const path of paths) onFilePaste(readDesktopFile(path));
    },
    [onFilePaste],
  );
  const handleFindRequest = useCallback(() => onFindRequest(), [onFindRequest]);
  const handleFindResult = useCallback<NonNullable<NativeProps["onTerminalFindResult"]>>(
    ({ nativeEvent: { index, count, limited, covered } }) =>
      onFindResult({
        resultIndex: index,
        resultCount: count,
        limited,
        placement: covered ? "bottom" : "top",
      }),
    [onFindResult],
  );
  const handleLinkText = useCallback<NonNullable<NativeProps["onTerminalLinkText"]>>(
    ({ nativeEvent: { line, text } }) => onLinkText(line, text),
    [onLinkText],
  );
  const handleLinkOpen = useCallback<NonNullable<NativeProps["onTerminalLinkOpen"]>>(
    ({ nativeEvent: { uri, line, index, aside } }) =>
      onLinkOpen(uri ? { uri, aside } : { line, index, aside }),
    [onLinkOpen],
  );

  return (
    <GhosttyTerminalView
      {...props}
      ref={view}
      // A press takes the terminal over from another client also when the view has the focus already.
      onPointerDown={props.onFocus}
      onTerminalInput={handleInput}
      onTerminalResize={handleResize}
      onTerminalSelectionChange={handleSelectionChange}
      onTerminalFilePaste={handleFilePaste}
      onTerminalFindRequest={handleFindRequest}
      onTerminalFindResult={handleFindResult}
      onTerminalLinkText={handleLinkText}
      onTerminalLinkOpen={handleLinkOpen}
    />
  );
}

export default createGpuiTerminalEmulator({
  native: terminal,
  Surface: GhosttySurface,
  subscribeAppShortcuts: subscribeHardwareKeyboardClaimedShortcuts,
  writeClipboard: Clipboard.setStringAsync,
});
