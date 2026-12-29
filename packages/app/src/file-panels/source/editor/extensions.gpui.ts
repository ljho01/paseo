import { tagHighlighter } from "@lezer/highlight";
import { WEB_SCROLLBAR_RESTING_OPACITY } from "@/styles/web-scrollbar";
import { hexColorWithAlpha } from "@/utils/color";
// The package is not an npm workspace; the GPUI host autolinks it by path.
import { codeEditorAppearance, codeEditorLineNumbers } from "../../../../../paseo-code-editor/src";
import { editingExtensions, type EditorVisualTheme } from "./editing-extensions";
import { syntaxRoleTags } from "./highlight-style";

export function editorBaseExtensions(onSave: () => void) {
  return [codeEditorLineNumbers.of(true), ...editingExtensions(onSave)];
}

const highlighter = tagHighlighter(
  syntaxRoleTags.map(({ tag }, index) => ({ tag, class: `${index}` })),
);

/** What `extensions.web.ts` has as CSS, along with what CodeMirror's own theme adds to it. */
export function editorTheme(theme: EditorVisualTheme) {
  return codeEditorAppearance.of({
    fontFamily: theme.monoFont,
    fontSize: theme.codeFontSize,
    lineHeight: 1.45,
    dark: theme.colorScheme === "dark",
    colors: {
      background: theme.background,
      foreground: theme.foreground,
      lineNumbers: theme.foregroundMuted,
      border: theme.border,
      selection: theme.selection,
      cursor: theme.cursor,
      scrollbar: hexColorWithAlpha(theme.scrollbar, WEB_SCROLLBAR_RESTING_OPACITY),
      focusRing: theme.focusRing,
    },
    highlighter,
    syntax: syntaxRoleTags.map(({ role }) => theme.syntax[role]),
    marks: [
      { class: "cm-searchMatch", background: theme.selection },
      { class: "cm-searchMatch-selected", background: theme.selection, outline: theme.cursor },
      { class: "cm-matchingBracket", background: "#328c8252", focused: true },
      { class: "cm-nonmatchingBracket", background: "#bb555544", focused: true },
    ],
  });
}
