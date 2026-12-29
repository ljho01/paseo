import type { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { ReactNode, Ref } from "react";

export type EditorParent = HTMLDivElement;

interface EditorHostProps {
  ref: Ref<EditorParent>;
  /** For an editor that says itself what it is, there is none. */
  label?: string;
}

/** What the editor and its floating Find widget lie in. */
export function EditorFrame({ children }: { children: ReactNode }) {
  return <div style={FRAME_STYLE}>{children}</div>;
}

/** What an editor to write in is put into. */
export function EditorHost({ ref, label }: EditorHostProps) {
  return (
    <div
      ref={ref}
      data-pmono=""
      data-testid="file-source-editor"
      aria-label={label}
      style={HOST_STYLE}
    />
  );
}

/** What an editor to read in is put into. */
export function ReadonlyEditorHost({ ref }: EditorHostProps) {
  return <div ref={ref} data-testid="file-source-editor" style={READONLY_HOST_STYLE} />;
}

export function createEditorView(parent: EditorParent, state: EditorState): EditorView {
  return new EditorView({ parent, state });
}

const FRAME_STYLE = {
  display: "flex",
  position: "relative",
  flex: 1,
  minHeight: 0,
  minWidth: 0,
} as const;
const READONLY_HOST_STYLE = { flex: 1, minHeight: 0, overflow: "hidden" } as const;
// CodeMirror's scrollIntoView scrolls every overflowing ancestor and stops at a fixed or sticky
// one. Sticky (with no offsets it lays out like relative) keeps line reveals inside the editor, so
// they don't shift the host around it, such as the compact workspace sheet.
const HOST_STYLE = { ...READONLY_HOST_STYLE, position: "sticky" } as const;
