/** Selecting with the mouse, as CodeMirror's `MouseSelection` and `basicMouseSelection` do. */
import {
  type CharCategory,
  EditorSelection,
  type EditorState,
  findClusterBreak,
  type SelectionRange,
  type Text,
} from "@codemirror/state";
import type { EditorView, ViewUpdate } from "@codemirror/view";
import type { MouseInput } from "./surface";

interface Place {
  pos: number;
  assoc: -1 | 1;
}

/** What a selection by mouse needs of the editor. */
export interface PointerHost {
  view: EditorView;
  /** `true` when a point is on selected text. */
  isSelected(x: number, y: number): boolean;
  scrollBy(x: number, y: number): void;
  /** Whether the press also gave the editor the focus. */
  focused: boolean;
}

/**
 * A press on selected text drags that text if the pointer then rests this many milliseconds
 * before it moves this far. A quicker one selects, once it has gone further.
 */
const DRAG_DELAY = 150;
const DRAG_DISTANCE = 4;
const SELECT_DISTANCE = 10;
/** How close to an edge the view starts to scroll, and how often it does. */
const SCROLL_MARGIN = 6;
const SCROLL_INTERVAL = 50;

export class MouseSelection {
  private start: Place;
  private startSelection: EditorSelection;
  private last: MouseInput;
  /** `null` until it is known whether a press on selected text drags it. */
  private dragging: boolean | null;
  private tooQuick = false;
  private dragged: SelectionRange | null = null;
  private mustSelect: boolean;
  private speed = { x: 0, y: 0 };
  private scrolling: ReturnType<typeof setInterval> | null = null;

  constructor(
    private readonly host: PointerHost,
    private readonly press: MouseInput,
    /** The pointer let go of the text, or something else took over. */
    private readonly ended: () => void,
  ) {
    this.last = press;
    this.start = this.placeAt(press);
    this.startSelection = host.view.state.selection;
    this.mustSelect = host.focused;
    this.dragging = press.clicks === 1 && host.isSelected(press.x, press.y) ? null : false;
    if (this.dragging === false) this.select(press);
  }

  move(event: MouseInput): void {
    if (this.dragging) {
      this.last = event;
      return;
    }
    if (this.dragging === null) {
      const { x, y } = this.press;
      const distance = Math.max(Math.abs(x - event.x), Math.abs(y - event.y));
      if (distance < DRAG_DISTANCE) return;
      if (!this.tooQuick && event.time - this.press.time >= DRAG_DELAY) {
        this.dragging = true;
        this.dragged = this.host.view.state.selection.main;
        return;
      }
      this.tooQuick = true;
      if (distance < SELECT_DISTANCE) return;
    }
    this.last = event;
    this.select(event);
    const { right, bottom } = this.host.view.scrollDOM.getBoundingClientRect();
    this.scroll(edgeSpeed(event.x, right), edgeSpeed(event.y, bottom));
  }

  up(event: MouseInput): void {
    if (this.dragging === null) this.select(this.last);
    else if (this.dragging && this.dragged) this.drop(event, this.dragged);
    this.end();
  }

  end(): void {
    this.scroll(0, 0);
    this.ended();
  }

  update(update: ViewUpdate): void {
    if (update.transactions.some((transaction) => transaction.isUserEvent("input.type"))) {
      this.end();
      return;
    }
    if (!update.docChanged) return;
    this.start = { ...this.start, pos: update.changes.mapPos(this.start.pos) };
    this.startSelection = this.startSelection.map(update.changes);
    this.dragged = this.dragged?.map(update.changes) ?? null;
  }

  private placeAt({ x, y }: MouseInput): Place {
    return this.host.view.posAndSideAtCoords({ x, y }, false);
  }

  private select(event: MouseInput): void {
    const { view } = this.host;
    const selection = this.selectionAt(event);
    if (this.mustSelect || !selection.eq(view.state.selection, this.dragging === false)) {
      view.dispatch({ selection, userEvent: "select.pointer" });
    }
    this.mustSelect = false;
  }

  private selectionAt(event: MouseInput): EditorSelection {
    const { state } = this.host.view;
    const { clicks, shift } = this.press;
    const end = this.placeAt(event);
    let range = rangeForClick(state, end, clicks);
    if (this.start.pos !== end.pos && !shift) {
      const first = rangeForClick(state, this.start, clicks);
      const from = Math.min(first.from, range.from);
      const to = Math.max(first.to, range.to);
      // CodeMirror passes the side as the column to keep, so that Shift with an arrow up or
      // down continues at the start of the line.
      const { assoc } = range;
      range =
        from < range.from
          ? EditorSelection.range(from, to, assoc)
          : EditorSelection.range(to, from, assoc);
    }
    if (!shift) return EditorSelection.create([range]);
    const { startSelection } = this;
    return startSelection.replaceRange(
      startSelection.main.extend(range.from, range.to, range.assoc),
    );
  }

  private scroll(x: number, y: number): void {
    this.speed = { x, y };
    if (!x && !y) {
      if (this.scrolling) clearInterval(this.scrolling);
      this.scrolling = null;
      return;
    }
    this.scrolling ??= setInterval(() => {
      this.host.scrollBy(this.speed.x, this.speed.y);
      if (this.dragging === false) this.select(this.last);
    }, SCROLL_INTERVAL);
  }

  /** Moves the dragged text, or copies it with Option held. */
  private drop(event: MouseInput, dragged: SelectionRange): void {
    const { view } = this.host;
    const { state } = view;
    const { pos } = this.placeAt(event);
    if (state.readOnly || (pos >= dragged.from && pos <= dragged.to)) return;
    const text = state.doc.slice(dragged.from, dragged.to);
    dropAt(view, pos, text, event.alt ? undefined : dragged);
  }
}

/** Puts dragged text at a place, away from where it was if it moves, and selects it. */
export function dropAt(view: EditorView, pos: number, insert: Text, moves?: SelectionRange): void {
  const inserted = { from: pos, insert };
  const changes = view.state.changes(
    moves ? [{ from: moves.from, to: moves.to }, inserted] : inserted,
  );
  view.dispatch({
    changes,
    selection: { anchor: changes.mapPos(pos, -1), head: changes.mapPos(pos, 1) },
    userEvent: moves ? "move.drop" : "input.drop",
  });
}

/** The faster the further out, once the pointer is near the edge. */
function edgeSpeed(at: number, end: number): number {
  const speed = (distance: number) => Math.max(0, distance) * 0.7 + 8;
  if (at <= SCROLL_MARGIN) return -speed(-at);
  if (at >= end - SCROLL_MARGIN) return speed(at - end);
  return 0;
}

function rangeForClick(state: EditorState, { pos, assoc }: Place, clicks: number): SelectionRange {
  if (clicks <= 1) return EditorSelection.cursor(pos, assoc);
  if (clicks === 2) return groupAt(state, pos, assoc);
  const line = state.doc.lineAt(pos);
  return EditorSelection.undirectionalRange(line.from, Math.min(line.to + 1, state.doc.length));
}

/** The word, the spaces or the symbols around a place. */
export function groupAt(state: EditorState, pos: number, side: number): SelectionRange {
  const categorize = state.charCategorizer(pos);
  const { text, from: start, length } = state.doc.lineAt(pos);
  if (length === 0) return EditorSelection.cursor(pos);
  const at = pos - start;
  const before = at > 0 && (side < 0 || at === length);
  let from = before ? findClusterBreak(text, at, false) : at;
  let to = before ? at : findClusterBreak(text, at);
  const category: CharCategory = categorize(text.slice(from, to));
  while (from > 0) {
    const next = findClusterBreak(text, from, false);
    if (categorize(text.slice(next, from)) !== category) break;
    from = next;
  }
  while (to < length) {
    const next = findClusterBreak(text, to);
    if (categorize(text.slice(to, next)) !== category) break;
    to = next;
  }
  return EditorSelection.undirectionalRange(from + start, to + start);
}
