/** Copying and pasting as CodeMirror does it, where nothing selected stands for its line. */
import { EditorSelection, type EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

export interface Clipboard {
  readText(): Promise<string>;
  writeText(text: string): Promise<unknown>;
}

/** The last text that was copied as whole lines, which are pasted as such. */
let lastLines: string | null = null;

function filtered(
  state: EditorState,
  facet: typeof EditorView.clipboardInputFilter,
  text: string,
): string {
  return state.facet(facet).reduce((value, filter) => filter(value, state), text);
}

function copied(state: EditorState) {
  const { doc, selection, lineBreak } = state;
  const selected = selection.ranges.filter((range) => !range.empty);
  const ranges = selected.map(({ from, to }) => ({ from, to }));
  const content = selected.map(({ from, to }) => state.sliceDoc(from, to));
  if (selected.length === 0) {
    let last = -1;
    for (const { from } of selection.ranges) {
      const line = doc.lineAt(from);
      if (line.number > last) {
        content.push(line.text);
        ranges.push({ from: line.from, to: Math.min(doc.length, line.to + 1) });
      }
      last = line.number;
    }
  }
  const text = filtered(state, EditorView.clipboardOutputFilter, content.join(lineBreak));
  return { text, ranges, lines: selected.length === 0 };
}

export function copy(view: EditorView, clipboard: Clipboard, cut: boolean): void {
  const { text, ranges, lines } = copied(view.state);
  if (!text && !lines) return;
  lastLines = lines ? text : null;
  if (cut && !view.state.readOnly) {
    view.dispatch({ changes: ranges, scrollIntoView: true, userEvent: "delete.cut" });
  }
  void clipboard.writeText(text);
}

export function paste(view: EditorView, pasted: string): void {
  const { state } = view;
  if (state.readOnly) return;
  const input = filtered(state, EditorView.clipboardInputFilter, pasted);
  const text = state.toText(input);
  const { ranges } = state.selection;
  const perRange = text.lines === ranges.length;
  let next = 1;
  let changes;
  if (lastLines === text.toString() && ranges.every((range) => range.empty)) {
    let last = -1;
    changes = state.changeByRange((range) => {
      const line = state.doc.lineAt(range.from);
      if (line.from === last) return { range };
      last = line.from;
      const insert = state.toText((perRange ? text.line(next++).text : input) + state.lineBreak);
      return {
        changes: { from: line.from, insert },
        range: EditorSelection.cursor(range.from + insert.length),
      };
    });
  } else if (perRange) {
    changes = state.changeByRange((range) => {
      const line = text.line(next++);
      return {
        changes: { from: range.from, to: range.to, insert: line.text },
        range: EditorSelection.cursor(range.from + line.length),
      };
    });
  } else {
    changes = state.replaceSelection(text);
  }
  view.dispatch(changes, { userEvent: "input.paste", scrollIntoView: true });
}
