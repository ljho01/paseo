import type { CodegenTypes, TurboModule } from "react-native";
import { TurboModuleRegistry } from "react-native";

/** Colors are 0xRRGGBB unless said otherwise. `ansi` is the eight normal colors, then the eight bright ones. */
export interface TerminalPalette {
  foreground: number;
  background: number;
  cursor: number;
  ansi: Array<number>;
  /** 0xAARRGGBB, painted over selected cells. */
  selectionBackground: number;
  /** The color of selected text. Without it each character keeps its own. */
  selectionForeground?: number;
}

export interface SessionConfig {
  cols: number;
  rows: number;
  characterWidths: "graphemes" | "legacy";
  scrollbackLines: number;
  theme: TerminalPalette;
}

export interface InputModeChange {
  sessionId: string;
  bracketedPaste: boolean;
  focusReporting: boolean;
  mouseTracking: boolean;
  alternateScreen: boolean;
  kittyKeyboardFlags: number;
}

export interface ClipboardWrite {
  sessionId: string;
  text: string;
}

export interface ProgramReply {
  sessionId: string;
  /** What to write to the program. */
  data: string;
}

/** Calls run in order off the JS thread. Calls for a session that does not exist do nothing. */
export interface Spec extends TurboModule {
  createSession(sessionId: string, config: SessionConfig): Promise<void>;
  destroySession(sessionId: string): void;
  writeOutput(sessionId: string, data: ArrayBuffer): void;
  /** Resets the terminal. Nothing repaints until `replayEnd`. */
  replayBegin(sessionId: string): void;
  replayData(sessionId: string, data: ArrayBuffer): void;
  replayEnd(sessionId: string): void;
  resize(sessionId: string, cols: number, rows: number): void;
  setTheme(sessionId: string, theme: TerminalPalette): void;
  /** How many lines to keep above the screen. Fewer drops the oldest. */
  setScrollback(sessionId: string, lines: number): void;
  clear(sessionId: string): void;
  /** The selected text, or an empty string. */
  getSelection(sessionId: string): Promise<string>;
  /**
   * Highlights every match, ignoring the case of ASCII letters, and selects one:
   * the "next" (newer) or "previous" (older) from the selected text, or with no
   * direction the one that text grows into, else the newest. The view reports
   * the result.
   */
  find(sessionId: string, query: string, direction: string): void;
  /** Removes the highlights. The selected match stays selected. */
  endFind(sessionId: string): void;
  readonly onInputModeChange: CodegenTypes.EventEmitter<InputModeChange>;
  /** A program put text on the clipboard (OSC 52). A replay does not repeat it. */
  readonly onClipboardWrite: CodegenTypes.EventEmitter<ClipboardWrite>;
  /** An answer to a program about its images. A replay does not repeat it. */
  readonly onReply: CodegenTypes.EventEmitter<ProgramReply>;
}

export default TurboModuleRegistry.getEnforcing<Spec>("NativeGhosttyTerminal");
