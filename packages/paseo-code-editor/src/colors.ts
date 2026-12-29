import { syntaxTree } from "@codemirror/language";
import type { ChangeDesc, EditorState, Line } from "@codemirror/state";
import { highlightTree } from "@lezer/highlight";
import { codeEditorAppearance } from "./appearance";
import type { SurfaceUpdate } from "./surface";

type Styles = NonNullable<SurfaceUpdate["styles"]>;

interface Range {
  from: number;
  to: number;
}

interface LinePart extends Range {
  line: Line;
}

/** Of a line longer than this only what shows is colored. */
export const LONG_LINE = 10_000;
/** How much is colored at a time of what does not show. */
const SLICE_LINES = 300;
const SLICE_LENGTH = 30_000;

/**
 * Keeps track of which lines have the colors of the current syntax tree. Lines that
 * do not show are colored later, so that scrolling to them does not have to wait.
 */
export class LineColors {
  /** What has been colored of each line since the text or its tree last changed. */
  private readonly current = new Map<number, Range>();
  /** Everything before this has been colored, if maybe from an older tree. */
  private done = 0;
  private empty = true;

  update(startState: EditorState, state: EditorState, changes: ChangeDesc): void {
    const tree = syntaxTree(state);
    const highlighter = state.facet(codeEditorAppearance)?.highlighter;
    const recolored = startState.facet(codeEditorAppearance)?.highlighter !== highlighter;
    if (changes.empty && syntaxTree(startState) === tree && !recolored) return;
    this.current.clear();
    this.done = changes.mapPos(Math.min(this.done, changes.length), -1);
    if (recolored || syntaxTree(startState).type !== tree.type) this.done = 0;
    if (tree.length > 0) this.empty = false;
  }

  /** The styles of the lines that show and do not have them yet. */
  shown(state: EditorState, ranges: readonly Range[]): Styles {
    if (this.empty && syntaxTree(state).length === 0) return [];
    const missing: LinePart[] = [];
    for (const range of ranges) {
      let line = state.doc.lineAt(range.from);
      for (;;) {
        const from = Math.max(line.from, range.from);
        const to = Math.min(line.to, range.to);
        const colored = this.current.get(line.number);
        if (!colored || colored.from > from || colored.to < to) missing.push({ line, from, to });
        if (line.to >= range.to || line.number === state.doc.lines) break;
        line = state.doc.line(line.number + 1);
      }
    }
    return this.color(state, missing);
  }

  /** The styles of some lines that nobody has seen, or `null` once all have them. */
  next(state: EditorState): Styles | null {
    const end = Math.min(syntaxTree(state).length, state.doc.length);
    if (this.done >= end) return null;
    const parts: LinePart[] = [];
    let length = 0;
    while (this.done < end && parts.length < SLICE_LINES && length < SLICE_LENGTH) {
      const line = state.doc.lineAt(this.done);
      length += line.length;
      if (line.length <= LONG_LINE) parts.push({ line, from: line.from, to: line.to });
      this.done = line.to + 1;
    }
    return this.color(state, parts);
  }

  private color(state: EditorState, parts: LinePart[]): Styles {
    const styles: Styles = [];
    for (let start = 0; start < parts.length; ) {
      // Whole lines that follow each other are colored in one go.
      let end = start + 1;
      while (
        end < parts.length &&
        parts[end].line.number === parts[end - 1].line.number + 1 &&
        parts[end - 1].to === parts[end - 1].line.to &&
        parts[end].from === parts[end].line.from
      ) {
        end += 1;
      }
      const lines = parts.slice(start, end);
      styles.push([lines[0].line.number - 1, runsOf(state, lines)]);
      for (const { line, from, to } of lines) this.current.set(line.number, { from, to });
      start = end;
    }
    return styles;
  }
}

/** The lengths and styles that make up each line, as far as `lines` go. */
function runsOf(state: EditorState, lines: LinePart[]): number[][] {
  const highlighter = state.facet(codeEditorAppearance)?.highlighter;
  const runs: number[][] = lines.map(() => []);
  if (!highlighter) return runs;
  let index = 0;
  let end = lines[0].line.from;
  const put = (from: number, to: number, classes: string) => {
    for (let at = from; at < to; at = lines[index].line.to + 1) {
      while (at > lines[index].line.to) {
        index += 1;
        end = lines[index].line.from;
      }
      const stop = Math.min(to, lines[index].line.to);
      if (at > end) runs[index].push(at - end, 0);
      if (stop > at) runs[index].push(stop - at, styleOf(classes));
      end = Math.max(end, stop);
      if (index === lines.length - 1) break;
    }
  };
  highlightTree(syntaxTree(state), highlighter, put, lines[0].from, lines[lines.length - 1].to);
  return runs;
}

/** The place in the palette, where 0 is text without a style. */
function styleOf(classes: string): number {
  return 1 + Math.max(...classes.split(" ").map(Number));
}
