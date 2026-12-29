import type { TerminalReplayEvent } from "@getpaseo/client";
import {
  DEFAULT_TERMINAL_INPUT_MODE_STATE,
  type TerminalInputModeState,
} from "@getpaseo/protocol/terminal-input-mode";
import type { TerminalResizeEvent } from "../../components/terminal-emulator-contract";
import type {
  ClipboardWrite,
  InputModeChange,
  ProgramReply,
  SessionConfig,
  TerminalPalette,
} from "../../../../paseo-ghostty-terminal/src";
import type { TerminalCharacterWidths } from "../character-widths";

/** The native terminals, by session id. */
export interface GhosttyTerminalNative {
  createSession(sessionId: string, config: SessionConfig): Promise<void>;
  destroySession(sessionId: string): void;
  writeOutput(sessionId: string, data: Uint8Array): void;
  replayBegin(sessionId: string): void;
  replayData(sessionId: string, data: Uint8Array): void;
  replayEnd(sessionId: string): void;
  resize(sessionId: string, cols: number, rows: number): void;
  setTheme(sessionId: string, theme: TerminalPalette): void;
  setScrollback(sessionId: string, lines: number): void;
  clear(sessionId: string): void;
  getSelection(sessionId: string): Promise<string>;
  /** With no direction, selects the match that the selected one grows into. */
  find(sessionId: string, query: string, direction: "next" | "previous" | ""): void;
  endFind(sessionId: string): void;
  /** Returns how to stop listening, as does the next. */
  onInputModeChange(listener: (change: InputModeChange) => void): () => void;
  onClipboardWrite(listener: (write: ClipboardWrite) => void): () => void;
  onReply(listener: (reply: ProgramReply) => void): () => void;
}

export interface TerminalGridSize {
  cols: number;
  rows: number;
}

export interface TerminalSessionEvents {
  onResize(event: TerminalResizeEvent): void;
  onReady(isReady: boolean): void;
  onInputModeChange(state: TerminalInputModeState): void;
  /** The program put `text` on the clipboard. */
  onClipboardWrite(text: string): void;
  /** The terminal answers the program with `data`. */
  onReply(data: string): void;
}

export interface TerminalSessionOptions {
  native: GhosttyTerminalNative;
  streamKey: string;
  characterWidths: TerminalCharacterWidths;
  /** What a new terminal starts with. */
  currentScrollback(): number;
  currentTheme(): TerminalPalette;
  events: TerminalSessionEvents;
}

let sessionCount = 0;

/**
 * One native terminal, from the first grid size the view reports until the
 * view lets go of it. The terminal is created at that size so that the replay
 * that follows lands on a grid of the right shape.
 */
export class TerminalSession {
  readonly id: string;
  private readonly options: TerminalSessionOptions;
  private size: TerminalGridSize | null = null;
  private running = false;
  private status: "none" | "creating" | "ready" = "none";
  /** Counts terminals, so that a slow create cannot speak for a later one. */
  private attempt = 0;
  private replaying = false;
  private stopEvents: (() => void) | null = null;

  constructor(options: TerminalSessionOptions) {
    sessionCount += 1;
    this.id = `${options.streamKey}#${sessionCount}`;
    this.options = options;
  }

  start(): void {
    const { native, events } = this.options;
    this.running = true;
    const stopModes = native.onInputModeChange((change) => {
      if (change.sessionId !== this.id) return;
      events.onInputModeChange({
        kittyKeyboardFlags: change.kittyKeyboardFlags,
        win32InputMode: false,
        bracketedPaste: change.bracketedPaste,
      });
    });
    const stopClipboard = native.onClipboardWrite((write) => {
      if (write.sessionId === this.id) events.onClipboardWrite(write.text);
    });
    const stopReplies = native.onReply((reply) => {
      if (reply.sessionId === this.id) events.onReply(reply.data);
    });
    this.stopEvents = () => {
      stopModes();
      stopClipboard();
      stopReplies();
    };
    events.onInputModeChange(DEFAULT_TERMINAL_INPUT_MODE_STATE);
    void this.create();
  }

  stop(): void {
    this.running = false;
    this.stopEvents?.();
    this.stopEvents = null;
    if (this.status === "none") return;
    const wasReady = this.status === "ready";
    this.status = "none";
    this.replaying = false;
    this.attempt += 1;
    this.options.native.destroySession(this.id);
    if (wasReady) this.options.events.onReady(false);
  }

  /** Takes the grid the view measured. */
  setSize(size: TerminalGridSize): void {
    this.size = size;
    if (this.status === "none") {
      void this.create();
      return;
    }
    // A replay keeps the dimensions it was recorded at until it ends.
    if (!this.replaying) this.options.native.resize(this.id, size.cols, size.rows);
    this.reportSize({ shouldClaim: false });
  }

  /** Asks the host to give this view's size to the terminal. */
  claimSize(): void {
    this.reportSize({ shouldClaim: true, forceClaim: true });
  }

  reportSize(claim: { shouldClaim: boolean; forceClaim?: boolean }): void {
    if (this.status !== "ready" || !this.size) return;
    this.options.events.onResize({ forceClaim: false, ...claim, ...this.size });
  }

  writeOutput(data: Uint8Array): void {
    this.options.native.writeOutput(this.id, data);
  }

  replay(event: TerminalReplayEvent): void {
    const { native } = this.options;
    if (event.type === "begin") {
      this.replaying = true;
      native.replayBegin(this.id);
      if (event.rows && event.cols) native.resize(this.id, event.cols, event.rows);
      return;
    }
    if (event.type === "data") {
      native.replayData(this.id, event.data);
      return;
    }
    this.replaying = false;
    if (this.size) native.resize(this.id, this.size.cols, this.size.rows);
    native.replayEnd(this.id);
    this.reportSize({ shouldClaim: false });
  }

  setTheme(theme: TerminalPalette): void {
    if (this.status !== "none") this.options.native.setTheme(this.id, theme);
  }

  setScrollback(lines: number): void {
    if (this.status !== "none") this.options.native.setScrollback(this.id, lines);
  }

  find(query: string, direction?: "next" | "previous"): void {
    this.options.native.find(this.id, query, direction ?? "");
  }

  endFind(): void {
    this.options.native.endFind(this.id);
  }

  clear(): void {
    this.options.native.clear(this.id);
  }

  getSelection(): Promise<string> {
    return this.options.native.getSelection(this.id);
  }

  private async create(): Promise<void> {
    const size = this.size;
    if (!this.running || !size || this.status !== "none") return;
    const { native, events, characterWidths } = this.options;
    this.status = "creating";
    this.attempt += 1;
    const attempt = this.attempt;
    try {
      await native.createSession(this.id, {
        ...size,
        characterWidths,
        scrollbackLines: this.options.currentScrollback(),
        theme: this.options.currentTheme(),
      });
    } catch (error) {
      if (attempt === this.attempt) this.status = "none";
      console.error("[terminal] could not create a native terminal", error);
      return;
    }
    if (attempt !== this.attempt) return;
    this.status = "ready";
    this.reportSize({ shouldClaim: false });
    events.onReady(true);
  }
}
