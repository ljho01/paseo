/** Where things are in the editor, for the parts of `EditorView` that ask its DOM. */
import type { ChangeDesc, EditorState } from "@codemirror/state";
import { type BlockInfo, BlockType, Direction } from "@codemirror/view";
import { wrapsLines } from "./appearance";
import { LONG_LINE } from "./colors";
import { type Box, PanelElement } from "./panel-document";
import type { Geometry, Surface } from "./surface";

/** Above and below the text. */
const PADDING = 16;
/** How many lines the view may move before other ones count as shown. */
const SLACK_LINES = 40;
/** Around the part of a long line that shows, at least, and when that has to move. */
const LEAST_AROUND = 500;
const MOST_AROUND = 2_000;
/** What counts as shown before the view has a size. */
const FIRST_LINES = 120;

export interface Range {
  from: number;
  to: number;
}

/** What changed, as `ViewUpdate` flags it. */
export const Changed = { Focus: 1, Height: 2, Viewport: 4, ViewportMoved: 8, Geometry: 16 };

/** What `EditorView` keeps in its `viewState`. */
export class Layout {
  /** `undefined` when it has to be asked for again. */
  private known: Geometry | null | undefined;
  /** What the last measurement found. */
  private measured: Geometry | null = null;
  viewport: Range;
  visibleRanges: readonly Range[];
  readonly inView = true;
  readonly defaultTextDirection = Direction.LTR;
  readonly scaleX = 1;
  readonly scaleY = 1;
  readonly paddingTop = PADDING;
  readonly paddingBottom = PADDING;
  readonly heightOracle = new HeightOracle(this);

  constructor(
    public state: EditorState,
    private readonly surface: Surface,
  ) {
    this.viewport = firstLines(state);
    this.visibleRanges = cutLongLines(state, this.viewport, () => ({ from: 0, to: 0 }));
  }

  /** `null` until the view has a size. */
  get geometry(): Geometry | null {
    this.known ??= this.surface.geometry();
    return this.known;
  }

  /** Something changed or scrolled the view. */
  moved(): void {
    this.known = undefined;
  }

  open(state: EditorState): void {
    this.state = state;
    this.viewport = firstLines(state);
    this.visibleRanges = cutLongLines(state, this.viewport, () => ({ from: 0, to: 0 }));
  }

  /** Takes another state. Other lines may show in it, which `measure` finds out. */
  update(state: EditorState, changes: ChangeDesc): void {
    this.state = state;
    if (changes.empty) return;
    const from = changes.mapPos(this.viewport.from, -1);
    const to = changes.mapPos(this.viewport.to, 1);
    this.viewport = this.measured
      ? { from: state.doc.lineAt(from).from, to: state.doc.lineAt(to).to }
      : firstLines(state);
    this.visibleRanges = cutLongLines(state, this.viewport, () => ({ from, to: from }));
  }

  /** The height of the text without what is above and below it. */
  get docHeight(): number {
    const last = this.surface.lineBox(this.state.doc.length);
    return last?.bottom ?? this.state.doc.lines * this.heightOracle.lineHeight;
  }

  get contentHeight(): number {
    return this.docHeight + this.paddingTop + this.paddingBottom;
  }

  lineBlockAt(pos: number): BlockInfo {
    const { from, to, length, number } = this.state.doc.lineAt(pos);
    const { lineHeight } = this.heightOracle;
    const { top, bottom } = this.surface.lineBox(from) ?? {
      top: (number - 1) * lineHeight,
      bottom: number * lineHeight,
    };
    const block = { from, to, length, top, bottom, height: bottom - top, type: BlockType.Text };
    return block as unknown as BlockInfo;
  }

  lineBlockAtHeight(height: number): BlockInfo {
    return this.lineBlockAt(this.surface.lineAtHeight(height));
  }

  elementAtHeight(height: number): BlockInfo {
    return this.lineBlockAtHeight(height);
  }

  get viewportLines(): BlockInfo[] {
    const lines: BlockInfo[] = [];
    for (let at = this.viewport.from; at <= this.viewport.to; ) {
      const block = this.lineBlockAt(at);
      lines.push(block);
      at = block.to + 1;
    }
    return lines;
  }

  /** Asks the view where it is now. Returns the flags of what changed. */
  measure(): number {
    const before = this.measured;
    this.moved();
    const { geometry } = this;
    this.measured = geometry;
    if (!geometry) return 0;
    let flags = 0;
    if (before?.scrollHeight !== geometry.scrollHeight) flags |= Changed.Height;
    const sizes = ["width", "clientWidth", "clientHeight", "gutter", "lineHeight"] as const;
    if (sizes.some((size) => before?.[size] !== geometry[size])) flags |= Changed.Geometry;
    if (this.followLines(geometry)) flags |= Changed.Viewport | Changed.ViewportMoved;
    if (this.followLongLines(geometry)) flags |= Changed.Viewport;
    return flags;
  }

  private followLines({ firstLine, endLine }: Geometry): boolean {
    const { doc } = this.state;
    const first = doc.lineAt(this.viewport.from).number - 1;
    const end = doc.lineAt(this.viewport.to).number;
    const covers =
      first <= (firstLine === 0 ? 0 : firstLine + SLACK_LINES) &&
      end >= Math.min(endLine === doc.lines ? endLine : endLine - SLACK_LINES, doc.lines);
    if (covers && end - first <= endLine - firstLine + 3 * SLACK_LINES) return false;
    const from = doc.line(Math.min(firstLine + 1, doc.lines)).from;
    this.viewport = { from, to: doc.line(Math.min(endLine, doc.lines)).to };
    return true;
  }

  private followLongLines({ width, height }: Geometry): boolean {
    const before = this.visibleRanges;
    const visible = cutLongLines(this.state, this.viewport, (line) => {
      const box = this.surface.lineBox(line.from);
      const top = this.toView(box?.top ?? 0);
      const bottom = this.toView(box?.bottom ?? 0);
      const from = this.surface.offsetAt(0, Math.max(top + 1, 0))?.pos ?? line.from;
      const to = this.surface.offsetAt(width, Math.min(bottom - 1, height))?.pos ?? line.from;
      const around = (length: number): Range => ({
        from: Math.max(line.from, from - length),
        to: Math.min(line.to, Math.max(from, to) + length),
      });
      const least = around(LEAST_AROUND);
      const holds = (range: Range) => range.from <= least.from && range.to >= least.to;
      return (
        before.find((range) => range.from >= line.from && range.to <= line.to && holds(range)) ??
        around(MOST_AROUND)
      );
    });
    this.visibleRanges = visible;
    return (
      visible.length !== before.length ||
      visible.some(({ from, to }, index) => from !== before[index].from || to !== before[index].to)
    );
  }

  /** From a distance to the first line's top to one to the view's. */
  private toView(height: number): number {
    return height + this.paddingTop - (this.geometry?.scrollTop ?? 0);
  }

  /** The box of the text, all of it, and that of the view. */
  readonly contentBox = (): Box => {
    const { geometry } = this;
    if (!geometry) return { left: 0, top: 0, right: 0, bottom: 0 };
    const { gutter, scrollLeft, scrollTop, scrollWidth, scrollHeight } = geometry;
    return {
      left: gutter - scrollLeft,
      top: -scrollTop,
      right: scrollWidth - scrollLeft,
      bottom: scrollHeight - scrollTop,
    };
  };

  readonly viewBox = (): Box => {
    const { width = 0, height = 0 } = this.geometry ?? {};
    return { left: 0, top: 0, right: width, bottom: height };
  };

  /** Panels are above and below the view, and take nothing of it. */
  readonly panelBox = (panel: PanelElement): Box => {
    const { left, top, right, bottom } = this.viewBox();
    const edge = panel.classList.contains("cm-panels-bottom") ? bottom : top;
    return { left, top: edge, right, bottom: edge };
  };
}

/** How large text is. */
class HeightOracle {
  constructor(private readonly layout: Layout) {}

  get charWidth(): number {
    return this.layout.geometry?.charWidth ?? 7;
  }

  get lineHeight(): number {
    return this.layout.geometry?.lineHeight ?? 14;
  }

  get textHeight(): number {
    return this.layout.geometry?.textHeight ?? 14;
  }

  get lineLength(): number {
    const { clientWidth = 210, gutter = 0 } = this.layout.geometry ?? {};
    return Math.max(5, (clientWidth - gutter) / this.charWidth);
  }

  get lineWrapping(): boolean {
    return wrapsLines(this.layout.state);
  }
}

function firstLines({ doc }: EditorState): Range {
  return { from: 0, to: doc.line(Math.min(doc.lines, FIRST_LINES)).to };
}

/** `range` without most of the lines that are too long to be looked at as a whole. */
function cutLongLines(
  state: EditorState,
  range: Range,
  shown: (line: Range) => Range,
): readonly Range[] {
  if (range.to - range.from <= LONG_LINE) return [range];
  const ranges: Range[] = [];
  let { from } = range;
  let line = state.doc.lineAt(range.from);
  for (;;) {
    if (line.length > LONG_LINE) {
      if (from < line.from) ranges.push({ from, to: line.from - 1 });
      ranges.push(shown(line));
      from = line.to + 1;
    }
    if (line.to >= range.to) break;
    line = state.doc.line(line.number + 1);
  }
  if (from <= range.to) ranges.push({ from, to: range.to });
  return ranges;
}

/** The element that scrolls, or one that is as large. */
export class ViewElement extends PanelElement {
  layout: Layout | null = null;
  scrollTo: (left: number, top: number) => void = () => {};

  private get geometry() {
    return this.layout?.geometry;
  }

  get clientWidth(): number {
    return this.geometry?.clientWidth ?? 0;
  }

  get clientHeight(): number {
    return this.geometry?.clientHeight ?? 0;
  }

  get scrollWidth(): number {
    return this.geometry?.scrollWidth ?? 0;
  }

  get scrollHeight(): number {
    return this.geometry?.scrollHeight ?? 0;
  }

  get scrollLeft(): number {
    return this.geometry?.scrollLeft ?? 0;
  }
  set scrollLeft(left: number) {
    this.scrollTo(left, this.scrollTop);
  }

  get scrollTop(): number {
    return this.geometry?.scrollTop ?? 0;
  }
  set scrollTop(top: number) {
    this.scrollTo(this.scrollLeft, top);
  }
}
