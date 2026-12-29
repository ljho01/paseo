import {
  type ComponentType,
  type Ref,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { type StyleProp, StyleSheet, type ViewStyle } from "react-native";
import type {
  TerminalEmulatorHandle,
  TerminalEmulatorProps,
  TerminalFindResult,
} from "../../components/terminal-emulator-contract";
import { useRetainedPanelActive } from "../../components/retained-panel";
import { requireInputModeReplay } from "../../components/terminal-replay-gate";
import { useStableEvent } from "../../hooks/use-stable-event";
import type { ClaimedShortcut } from "../../keyboard";
import type { TerminalAppShortcut } from "../../../../paseo-ghostty-terminal/src";
import type { TerminalFile } from "../file-paste";
import { resolveTerminalFontFamily, resolveTerminalFontSize } from "../runtime/terminal-font";
import { findTerminalLinks, type TerminalTextLink } from "./links";
import { toTerminalPalette } from "./palette";
import { type GhosttyTerminalNative, type TerminalGridSize, TerminalSession } from "./session";

export type { GhosttyTerminalNative } from "./session";

export interface GhosttySurfaceHandle {
  focus(): void;
  blur(): void;
  /** Sends `text` to the program as pasted. */
  paste(text: string): void;
  /** Answers `onLinkText`, the preferred link first where two overlap. */
  setLinks(line: number, links: readonly { start: number; end: number }[]): void;
  /** Says how big the find field over the view's top right corner is. */
  setFindField(size: { width: number; height: number }): void;
}

/** A click on a link. `aside` says whether Command or Control was held. */
export type GhosttyLinkOpen = { aside: boolean } & (
  | { uri: string }
  /** Number `index` of the links that `setLinks` gave for `line`. */
  | { line: number; index: number }
);

/** The view that paints a session and takes its input. */
export interface GhosttySurfaceProps {
  ref: Ref<GhosttySurfaceHandle>;
  testID: string;
  style: StyleProp<ViewStyle>;
  sessionId: string;
  presented: boolean;
  /** Keeps the grid clear of the scrollbar. */
  scrollbar: boolean;
  fontFamily: string;
  fontSize: number;
  appShortcuts: readonly TerminalAppShortcut[];
  onFocus(): void;
  /** What to write to the program. */
  onInput(data: string): void;
  /** The grid that fits the view, when it changes. */
  onGridResize(size: TerminalGridSize): void;
  /** Whether anything is selected, when that changes. */
  onSelectionChange(hasSelection: boolean): void;
  /** The user pasted a file or an image. */
  onFilePaste(file: Promise<TerminalFile | null>): void;
  onFindRequest(): void;
  onFindResult(result: TerminalFindResult): void;
  /** Asks for the links in a line of output. */
  onLinkText(line: number, text: string): void;
  onLinkOpen(link: GhosttyLinkOpen): void;
}

/** The native terminal and what it needs from the app. */
export interface GpuiTerminalBindings {
  native: GhosttyTerminalNative;
  Surface: ComponentType<GhosttySurfaceProps>;
  /** Calls `listener` with the keys the app has bound, then on every change. */
  subscribeAppShortcuts(listener: (shortcuts: readonly ClaimedShortcut[]) => void): () => void;
  writeClipboard(text: string): Promise<unknown>;
}

export function createGpuiTerminalEmulator(bindings: GpuiTerminalBindings) {
  const { native, Surface, subscribeAppShortcuts, writeClipboard } = bindings;

  function useAppShortcuts(): TerminalAppShortcut[] {
    const [shortcuts, setShortcuts] = useState<TerminalAppShortcut[]>([]);
    useEffect(
      () =>
        subscribeAppShortcuts((claimed) =>
          setShortcuts(
            claimed.map(({ code, shift, alt, ctrl, meta }) => ({
              code,
              shift,
              alt,
              ctrl: ctrl === true,
              meta: meta === true,
            })),
          ),
        ),
      [],
    );
    return shortcuts;
  }

  function GpuiTerminal(props: TerminalEmulatorProps) {
    const {
      ref,
      streamKey,
      testId = "terminal-surface",
      terminalTheme,
      characterWidths,
      scrollbackLines,
      fontFamily,
      fontSize,
      focusRequestToken = 0,
      resizeRequestToken = 0,
    } = props;
    const surfaceRef = useRef<GhosttySurfaceHandle>(null);
    const presented = useRetainedPanelActive();
    const appShortcuts = useAppShortcuts();
    const palette = useMemo(() => toTerminalPalette(terminalTheme), [terminalTheme]);
    const currentPalette = useStableEvent(() => palette);
    const currentScrollback = useStableEvent(() => scrollbackLines);

    const handleResize = useStableEvent(props.onResize ?? (() => {}));
    const handleReady = useStableEvent((change: { streamKey: string; isReady: boolean }) =>
      props.onRendererReadyChange?.(change),
    );
    const handleInputModeChange = useStableEvent(props.onInputModeChange ?? (() => {}));
    const sendInput = useStableEvent(
      (data: string) => void props.onInput?.({ data, source: "terminal" }),
    );

    // A terminal keeps its stream and widths for life, so changing one takes a new
    // terminal.
    const session = useMemo(
      () =>
        new TerminalSession({
          native,
          streamKey,
          characterWidths,
          currentScrollback,
          currentTheme: currentPalette,
          events: {
            onResize: (event) => void handleResize(event),
            onReady: (isReady) => handleReady({ streamKey, isReady }),
            onInputModeChange: (state) => void handleInputModeChange(state),
            onClipboardWrite: (text) =>
              void writeClipboard(text).catch((error) =>
                console.warn("[terminal] a program could not write the clipboard", error),
              ),
            onReply: sendInput,
          },
        }),
      [
        streamKey,
        characterWidths,
        currentScrollback,
        currentPalette,
        handleResize,
        handleReady,
        handleInputModeChange,
        sendInput,
      ],
    );

    useEffect(() => {
      session.start();
      return () => session.stop();
    }, [session]);

    useEffect(() => session.setTheme(palette), [session, palette]);

    useEffect(() => session.setScrollback(scrollbackLines), [session, scrollbackLines]);

    useEffect(() => {
      if (resizeRequestToken > 0) session.reportSize({ shouldClaim: false });
    }, [session, resizeRequestToken]);

    const focus = useStableEvent(() => {
      if (!surfaceRef.current) return;
      surfaceRef.current.focus();
      session.claimSize();
    });

    useEffect(() => {
      if (focusRequestToken > 0) focus();
    }, [focus, focusRequestToken]);

    useImperativeHandle(
      ref,
      (): TerminalEmulatorHandle => ({
        find: {
          setWidgetSize: (size) => surfaceRef.current?.setFindField(size),
          search: (query, direction) => session.find(query, direction),
          clear: () => session.endFind(),
        },
        writeOutput: (data) => session.writeOutput(data),
        replay: (event) => session.replay(event),
        paste: (text) => surfaceRef.current?.paste(text),
        copySelection: async (clipboard) => {
          const text = await session.getSelection();
          if (text) await clipboard.writeText(text);
          return text;
        },
        clear: () => session.clear(),
        claimSize: () => session.claimSize(),
        showKeyboard: focus,
        blur: () => surfaceRef.current?.blur(),
      }),
      [focus, session],
    );

    const handleSurfaceFocus = useStableEvent(() => void props.onFocus?.());
    const handleGridResize = useStableEvent((size: TerminalGridSize) => session.setSize(size));
    const handleSelectionChange = useStableEvent(
      (hasSelection: boolean) => void props.onSelectionChange?.(hasSelection),
    );
    const handleFilePaste = useStableEvent((file: Promise<TerminalFile | null>) =>
      props.onFilePaste?.(file),
    );
    const handleFindRequest = useStableEvent(() => props.onFindRequest?.());
    const handleFindResult = useStableEvent((result: TerminalFindResult) =>
      props.onFindResult?.(result),
    );

    // The links of the line last asked about.
    const linksRef = useRef<{ line: number; links: TerminalTextLink[] }>({ line: 0, links: [] });
    const openUrl = useStableEvent((url: string) => void props.onOpenExternalUrl?.(url));
    const handleLinkText = useStableEvent((line: number, text: string) => {
      linksRef.current = { line, links: [] };
      void findTerminalLinks(
        text,
        {
          openUrl,
          resolveFile: async (source) => (await props.onResolveLocalFileLink?.(source)) ?? null,
          openFile: (target, disposition) => void props.onOpenLocalFileLink?.(target, disposition),
        },
        (links) => {
          if (linksRef.current.line !== line) return;
          linksRef.current = { line, links };
          surfaceRef.current?.setLinks(line, links);
        },
      ).catch((error) => console.warn("[terminal] could not look for links", error));
    });
    const handleLinkOpen = useStableEvent((link: GhosttyLinkOpen) => {
      if ("uri" in link) openUrl(link.uri);
      else if (link.line === linksRef.current.line) {
        linksRef.current.links[link.index]?.open(link.aside);
      }
    });

    const style = useMemo(
      () => [styles.surface, { backgroundColor: terminalTheme.background }],
      [terminalTheme.background],
    );

    return (
      <Surface
        ref={surfaceRef}
        testID={testId}
        style={style}
        sessionId={session.id}
        presented={presented}
        scrollbar={scrollbackLines > 0}
        fontFamily={resolveTerminalFontFamily(fontFamily)}
        fontSize={resolveTerminalFontSize(fontSize)}
        appShortcuts={appShortcuts}
        onFocus={handleSurfaceFocus}
        onInput={sendInput}
        onGridResize={handleGridResize}
        onSelectionChange={handleSelectionChange}
        onFilePaste={handleFilePaste}
        onFindRequest={handleFindRequest}
        onFindResult={handleFindResult}
        onLinkText={handleLinkText}
        onLinkOpen={handleLinkOpen}
      />
    );
  }

  return requireInputModeReplay(GpuiTerminal);
}

const styles = StyleSheet.create({
  surface: {
    flex: 1,
    minHeight: 0,
    minWidth: 0,
    // The cursor shows the focus. An outline of its own takes the place of the renderer's.
    outlineWidth: 0,
  },
});
