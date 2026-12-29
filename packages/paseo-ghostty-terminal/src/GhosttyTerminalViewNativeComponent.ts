import { codegenNativeCommands, codegenNativeComponent } from "react-native";
import type { CodegenTypes, HostComponent, ViewProps } from "react-native";

/** A W3C `KeyboardEvent.code` and the modifiers held with it. `meta` is Command on macOS. */
export type TerminalAppShortcut = Readonly<{
  code: string;
  shift: boolean;
  alt: boolean;
  ctrl: boolean;
  meta: boolean;
}>;

export interface NativeProps extends ViewProps {
  sessionId: string;
  fontFamily?: string;
  fontSize?: CodegenTypes.Float;
  /** Whether the user can see the view. A hidden view is never repainted. */
  presented: boolean;
  /** Keeps the grid clear of the scrollbar. A terminal without scrollback needs none. */
  scrollbar?: boolean;
  /** Keys the terminal leaves to the app, so that they reach `onKeyDown`. */
  appShortcuts?: ReadonlyArray<TerminalAppShortcut>;
  /** What to write to the program: keys, pasted text, mouse and focus reports. */
  onTerminalInput?: CodegenTypes.DirectEventHandler<Readonly<{ data: string }>>;
  /**
   * The grid that fits the view, when it changes. The view does not resize the
   * session.
   */
  onTerminalResize?: CodegenTypes.DirectEventHandler<
    Readonly<{ cols: CodegenTypes.Int32; rows: CodegenTypes.Int32 }>
  >;
  /** Whether anything is selected, when that changes. */
  onTerminalSelectionChange?: CodegenTypes.DirectEventHandler<Readonly<{ hasSelection: boolean }>>;
  /**
   * The user pasted files, or an image when there are no paths. Nothing is sent
   * to the program.
   */
  onTerminalFilePaste?: CodegenTypes.DirectEventHandler<Readonly<{ paths: string[] }>>;
  /** The user pressed the shortcut for finding text. */
  onTerminalFindRequest?: CodegenTypes.DirectEventHandler<Readonly<{}>>;
  /**
   * What the module's `find` has found, whenever that changes. `index` counts
   * from the oldest match and is -1 with none selected. `count` stops at a limit,
   * which `limited` says it reached. `covered` says whether the selected match is
   * under the find field.
   */
  onTerminalFindResult?: CodegenTypes.DirectEventHandler<
    Readonly<{
      index: CodegenTypes.Int32;
      count: CodegenTypes.Int32;
      limited: boolean;
      covered: boolean;
    }>
  >;
  /** The line under the pointer, to look for links in. Answer with `setLinks`. */
  onTerminalLinkText?: CodegenTypes.DirectEventHandler<
    Readonly<{ line: CodegenTypes.Int32; text: string }>
  >;
  /**
   * The user clicked a link: a hyperlink (OSC 8) with its `uri`, or number
   * `index` of the links given for `line`. `aside` says whether Command or
   * Control was held.
   */
  onTerminalLinkOpen?: CodegenTypes.DirectEventHandler<
    Readonly<{
      uri: string;
      line: CodegenTypes.Int32;
      index: CodegenTypes.Int32;
      aside: boolean;
    }>
  >;
}

type GhosttyTerminalViewType = HostComponent<NativeProps>;

interface NativeCommands {
  focus: (viewRef: React.ElementRef<GhosttyTerminalViewType>) => void;
  blur: (viewRef: React.ElementRef<GhosttyTerminalViewType>) => void;
  /** Sends `text` to the program as pasted. */
  paste: (viewRef: React.ElementRef<GhosttyTerminalViewType>, text: string) => void;
  /**
   * The links in the text of `onTerminalLinkText` with the same `line`, the
   * preferred first where they overlap: where each starts and ends, as offsets
   * into the string.
   */
  setLinks: (
    viewRef: React.ElementRef<GhosttyTerminalViewType>,
    line: CodegenTypes.Int32,
    starts: CodegenTypes.Int32[],
    ends: CodegenTypes.Int32[],
  ) => void;
  /** Says how big the find field at the top right is. */
  setFindField: (
    viewRef: React.ElementRef<GhosttyTerminalViewType>,
    width: CodegenTypes.Float,
    height: CodegenTypes.Float,
  ) => void;
}

export const Commands: NativeCommands = codegenNativeCommands<NativeCommands>({
  supportedCommands: ["focus", "blur", "paste", "setLinks", "setFindField"],
});

export default codegenNativeComponent<NativeProps>("PaseoGhosttyTerminalView", {
  interfaceOnly: true,
}) as GhosttyTerminalViewType;
