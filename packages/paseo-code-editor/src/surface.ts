/** The native half of one editor, with what it is told and what it tells. */
import NativeCodeEditor from "./NativeCodeEditor";
import type { Chord } from "./keys";

export interface MarkStyle {
  /** 0xAARRGGBB. */
  background: number;
  outline?: number;
}

export interface SurfaceConfig {
  /** A CSS font list. */
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
  tabSize: number;
  gutter: boolean;
  wrap: boolean;
  editable: boolean;
  /** 0xAARRGGBB. */
  colors: {
    background: number;
    gutter: number;
    border: number;
    selection: number;
    cursor: number;
    scrollbar: number;
  };
  /** The color of each style. The first is that of text without one. */
  styles: number[];
  marks: MarkStyle[];
}

export interface BlockCursor {
  at: number;
  /** How much of the character's height it covers, from below. */
  height: number;
  color: number;
}

export type Align = "nearest" | "start" | "end" | "center";

/** See `Update` in `desktop/src/document.rs`. */
export interface SurfaceUpdate {
  config?: SurfaceConfig;
  changes?: Array<[from: number, to: number, text: string]>;
  /** Lengths and styles, one after the other, of each line from `firstLine` on. */
  styles?: Array<[firstLine: number, runs: number[][]]>;
  selection?: Array<[anchor: number, head: number, assoc: number]>;
  marks?: Array<[from: number, to: number, style: number]>;
  blockCursors?: BlockCursor[];
  keys?: {
    commands: Chord[];
    app: Chord[];
    modal: boolean;
    control: boolean;
    tabLeaves: boolean;
  };
  reveal?: {
    anchor: number;
    head: number;
    assoc: number;
    x: Align;
    y: Align;
    xMargin: number;
    yMargin: number;
    covered: [top: number, right: number, bottom: number, left: number];
  };
  resizes?: boolean;
  answer?: number;
  composed?: [from: number, to: number];
}

export interface Geometry {
  width: number;
  height: number;
  gutter: number;
  clientWidth: number;
  clientHeight: number;
  scrollWidth: number;
  scrollHeight: number;
  scrollLeft: number;
  scrollTop: number;
  lineHeight: number;
  textHeight: number;
  charWidth: number;
  /** The lines in and around the view, counted from 0. */
  firstLine: number;
  endLine: number;
}

interface Held {
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
  meta: boolean;
}

/** See `desktop/src/event.rs`. */
export type SurfaceEvent =
  | { type: "viewport" }
  | { type: "focus"; focused: boolean }
  | ({ type: "key"; key: string; text?: string; repeat: boolean } & Held)
  | {
      type: "text";
      input: number;
      text: string;
      composing: boolean;
      selected?: [number, number];
      replaces?: [number, number];
    }
  | ({
      type: "mouse";
      phase: "down" | "move" | "up";
      x: number;
      y: number;
      button: number;
      clicks: number;
      /** In milliseconds. */
      time: number;
    } & Held)
  | { type: "drop"; text: string; x: number; y: number }
  | {
      type: "command";
      command: "undo" | "redo" | "cut" | "copy" | "paste" | "selectAll";
      text?: string;
    };

export type MouseInput = Extract<SurfaceEvent, { type: "mouse" }>;
export type TextInput = Extract<SurfaceEvent, { type: "text" }>;
export type DropInput = Extract<SurfaceEvent, { type: "drop" }>;
export type EditCommand = Extract<SurfaceEvent, { type: "command" }>;

let nextId = 1;

/** A number for an editor that no other has or had. */
export function newEditorId(): number {
  return nextId++;
}

export class Surface {
  constructor(private readonly id: number) {}

  open(text: string, update: SurfaceUpdate): void {
    NativeCodeEditor.open(this.id, text, JSON.stringify(update));
  }

  close(): void {
    NativeCodeEditor.close(this.id);
  }

  /** The view shows it with the next update after which no `more` follow. */
  update(update: SurfaceUpdate, more = false): void {
    NativeCodeEditor.update(this.id, JSON.stringify(update), more);
  }

  /** `null` until the view has a size. */
  geometry(): Geometry | null {
    const values = NativeCodeEditor.geometry(this.id);
    if (values.length === 0 || values[0] === 0) return null;
    const [width, height, gutter, clientWidth, clientHeight, scrollWidth, scrollHeight] = values;
    const [scrollLeft, scrollTop, lineHeight, textHeight, charWidth, firstLine, endLine] =
      values.slice(7);
    return {
      width,
      height,
      gutter,
      clientWidth,
      clientHeight,
      scrollWidth,
      scrollHeight,
      scrollLeft,
      scrollTop,
      lineHeight,
      textHeight,
      charWidth,
      firstLine,
      endLine,
    };
  }

  scrollTo(left: number, top: number): boolean {
    return NativeCodeEditor.scrollTo(this.id, left, top);
  }

  scrollBy(left: number, top: number): void {
    NativeCodeEditor.scrollBy(this.id, left, top);
  }

  coordsAt(pos: number, side: number) {
    const [left, top, right, bottom] = NativeCodeEditor.coordsAt(this.id, pos, side);
    return left === undefined ? null : { left, top, right, bottom };
  }

  offsetAt(x: number, y: number) {
    const [pos, assoc] = NativeCodeEditor.offsetAt(this.id, x, y);
    return pos === undefined ? null : { pos, assoc: assoc as -1 | 1 };
  }

  lineBox(pos: number) {
    const [top, bottom] = NativeCodeEditor.lineBox(this.id, pos);
    return top === undefined ? null : { top, bottom };
  }

  lineAtHeight(height: number): number {
    return NativeCodeEditor.lineAtHeight(this.id, height);
  }
}
