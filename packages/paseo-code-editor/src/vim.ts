/** What the editor shows of `@replit/codemirror-vim`, which draws its cursors in the DOM. */
import type { EditorView } from "@codemirror/view";
import type { BlockCursor } from "./surface";

const CURSOR_COLOR = 0xffff9696;

interface MeasureRequest {
  read(): unknown;
  write(): void;
}

/** What it keeps in the view as `cm`, as far as it matters here. */
interface VimAdapter {
  state: {
    vim?: { insertMode?: boolean; visualBlock?: boolean; status?: string } | null;
    overwrite?: boolean;
    vimPlugin?: { blockCursor?: { measureReq?: MeasureRequest } };
  };
}

function adapter(view: EditorView): VimAdapter | undefined {
  return (view as EditorView & { cm?: VimAdapter }).cm;
}

/** `insert` types text, `replace` types over it, and `command` types nothing. */
export type VimMode = "insert" | "replace" | "command";

export function vimMode(view: EditorView): VimMode | null {
  const state = adapter(view)?.state;
  if (!state?.vim) return null;
  if (!state.vim.insertMode) return "command";
  return state.overwrite ? "replace" : "insert";
}

/** Where its cursors are, as its `measureCursor` has them. */
export function vimCursors(view: EditorView): BlockCursor[] {
  const state = adapter(view)?.state;
  const mode = vimMode(view);
  if (!state?.vim || !mode || mode === "insert") return [];
  let height = state.vim.status ? 0.5 : 1;
  if (mode === "replace") height = 0.2;
  const { doc, selection } = view.state;
  const ranges = state.vim.visualBlock ? [selection.main] : selection.ranges;
  return ranges.map((range) => {
    let at = range.head;
    if (range.anchor < at && doc.sliceString(at, at + 1) !== "\n") at -= 1;
    if (at > 1 && /[\uDC00-\uDFFF]/.test(doc.sliceString(at, at + 1))) at -= 1;
    return { at, height, color: CURSOR_COLOR };
  });
}

/** Keeps it from measuring and drawing its cursors itself. */
export function stopVimDrawing(view: EditorView): void {
  const request = adapter(view)?.state.vimPlugin?.blockCursor?.measureReq;
  if (!request) return;
  request.read = () => null;
  request.write = () => {};
}
