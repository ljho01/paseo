import { type EditorState, Facet } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { Highlighter } from "@lezer/highlight";
import { processColor } from "react-native";
import type { SurfaceConfig } from "./surface";

/** What a theme's CSS is on the web. Colors are CSS colors. */
export interface CodeEditorAppearance {
  /** A CSS font list. */
  fontFamily: string;
  fontSize: number;
  /** Times the font size. */
  lineHeight: number;
  dark: boolean;
  colors: {
    background: string;
    foreground: string;
    lineNumbers: string;
    border: string;
    selection: string;
    cursor: string;
    scrollbar: string;
    /** The ring around a focused control of a panel. */
    focusRing: string;
  };
  /** Its classes are places in `syntax`. The greatest wins where a token has several. */
  highlighter: Highlighter;
  syntax: string[];
  /** How text marked with a class looks. `focused` is one that shows only with the focus. */
  marks: Array<{ class: string; background: string; outline?: string; focused?: boolean }>;
}

/** The first one is what the editor looks like. */
export const codeEditorAppearance = Facet.define<
  CodeEditorAppearance,
  CodeEditorAppearance | undefined
>({ combine: (values) => values[0] });

/** Numbers the lines, as CodeMirror's `lineNumbers` does. */
export const codeEditorLineNumbers = Facet.define<boolean, boolean>({
  combine: (values) => values.includes(true),
});

/** 0xAARRGGBB. */
function argb(color: string | undefined): number {
  const processed = color ? processColor(color) : 0;
  return typeof processed === "number" ? processed >>> 0 : 0;
}

/** `EditorView.lineWrapping` is a class of the content, which its CSS wraps. */
export function wrapsLines(state: EditorState): boolean {
  return state
    .facet(EditorView.contentAttributes)
    .some((attributes) => typeof attributes === "object" && attributes.class === "cm-lineWrapping");
}

export function surfaceConfig(state: EditorState): SurfaceConfig {
  const appearance = state.facet(codeEditorAppearance);
  const { colors, fontSize = 12, lineHeight = 1.4, marks = [], syntax = [] } = appearance ?? {};
  return {
    fontFamily: appearance?.fontFamily ?? "monospace",
    fontSize,
    lineHeight: fontSize * lineHeight,
    tabSize: state.tabSize,
    gutter: state.facet(codeEditorLineNumbers),
    wrap: wrapsLines(state),
    editable: state.facet(EditorView.editable),
    colors: {
      background: argb(colors?.background),
      gutter: argb(colors?.lineNumbers),
      border: argb(colors?.border),
      selection: argb(colors?.selection),
      cursor: argb(colors?.cursor),
      scrollbar: argb(colors?.scrollbar),
    },
    styles: [colors?.foreground, ...syntax].map(argb),
    marks: marks.map((mark) => ({
      background: argb(mark.background),
      outline: argb(mark.outline),
    })),
  };
}
