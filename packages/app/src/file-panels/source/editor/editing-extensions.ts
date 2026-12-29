import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, indentOnInput } from "@codemirror/language";
import { keymap } from "@codemirror/view";
import type { HighlightStyle } from "@getpaseo/highlight/themes";

export interface EditorVisualTheme {
  colorScheme: "light" | "dark";
  background: string;
  foreground: string;
  cursor: string;
  foregroundMuted: string;
  border: string;
  selection: string;
  /** Focus rings and scrollbars, which the web has from the page's style sheets. */
  focusRing: string;
  scrollbar: string;
  monoFont: string;
  uiFont: string;
  codeFontSize: number;
  syntax: Record<HighlightStyle, string>;
}

/** How the editor edits, whatever draws it. */
export function editingExtensions(onSave: () => void) {
  return [
    history(),
    indentOnInput(),
    bracketMatching(),
    keymap.of([
      { key: "Mod-s", preventDefault: true, run: () => (onSave(), true) },
      indentWithTab,
      ...defaultKeymap,
      ...historyKeymap,
    ]),
  ];
}
