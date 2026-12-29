/** What typed text does to an editor, as CodeMirror's `applyDOMChange` does it. */
import {
  type ChangeSpec,
  EditorSelection,
  type EditorState,
  type Text,
  type Transaction,
  type TransactionSpec,
} from "@codemirror/state";
import { EditorView, type ViewUpdate } from "@codemirror/view";
import type { TextInput } from "./surface";

interface Range {
  from: number;
  to: number;
}

/** What `EditorView` keeps in its `inputState`, as far as something asks for it. */
export class Typing {
  /** -1, or how many changes the current composition made. */
  composing = -1;
  /** The text that an input method may still change. */
  composed: Range | null = null;
  /** The number of the last input that is in the text, or was left out of it. */
  answered = 0;
  notifiedFocused = false;
  /** Tab moves the focus on until then, 0 for always, and -1 for never. */
  tabFocusMode = -1;

  constructor(private readonly view: EditorView) {}

  /** Handlers are looked up when an event comes. */
  ensureHandlers(): void {}

  setSelectionOrigin(): void {}

  update(update: ViewUpdate): void {
    if (!this.composed || !update.docChanged) return;
    const { from, to } = this.composed;
    const { changes } = update;
    this.composed = { from: changes.mapPos(from, 1), to: changes.mapPos(to, -1) };
    if (this.composed.from >= this.composed.to) this.composed = null;
  }

  type(input: TextInput): void {
    const { view } = this;
    if (!view.state.facet(EditorView.editable)) return;
    this.answered = input.input;
    const first = this.composing < 0;
    if (input.composing && first) this.composing = 0;
    const main = view.state.selection.main;
    const { from, to } = input.replaces
      ? { from: input.replaces[0], to: input.replaces[1] }
      : (this.composed ?? main);
    const length = view.state.doc.length;
    const change = {
      from: Math.min(from, length),
      to: Math.min(Math.max(from, to), length),
      insert: view.state.toText(input.text),
    };
    this.composed = null;
    // An input method that is done with text that it already typed changes nothing.
    if (view.state.sliceDoc(change.from, change.to) !== change.insert.toString()) {
      this.apply(change, input, first);
    }
    const end = change.from + change.insert.length;
    this.composed = input.composing && end > change.from ? { from: change.from, to: end } : null;
    if (!this.composed) this.composing = -1;
  }

  private apply(change: Range & { insert: Text }, input: TextInput, first: boolean): void {
    const { view } = this;
    const composition = this.composing >= 0;
    if (composition) this.composing += 1;
    const { from, to, insert } = change;
    const [anchor, head] = input.selected ?? [insert.length, insert.length];
    let transaction: Transaction | undefined;
    const typed = () => {
      let userEvent = "input.type";
      if (composition) userEvent += first ? ".compose.start" : ".compose";
      const { state } = view;
      transaction ??= state.update(
        composition
          ? moveTo(state, change, from + anchor, from + head)
          : insertion(state, change, from + anchor, from + head),
        { userEvent, scrollIntoView: true },
      );
      return transaction;
    };
    const handlers = view.state.facet(EditorView.inputHandler);
    if (handlers.some((handler) => handler(view, from, to, insert.toString(), typed))) return;
    view.dispatch(typed());
  }
}

/** Text in place of most of the selection is typed over every selected range. */
function insertion(
  state: EditorState,
  change: Range & { insert: Text },
  anchor: number,
  head: number,
): TransactionSpec {
  const { from, to, insert } = change;
  const main = state.selection.main;
  const end = from + insert.length;
  const covers = from >= main.from && to <= main.to && to - from >= (main.to - main.from) / 3;
  if (!covers || anchor !== end || head !== end) return moveTo(state, change, anchor, head);
  const before = state.sliceDoc(main.from, from);
  const after = state.sliceDoc(to, main.to);
  return state.replaceSelection(
    state.toText(before + insert.sliceString(0, undefined, state.lineBreak) + after),
  );
}

function moveTo(
  state: EditorState,
  change: ChangeSpec,
  anchor: number,
  head: number,
): TransactionSpec {
  const selection = state.selection.replaceRange(EditorSelection.range(anchor, head));
  return { changes: change, selection };
}
