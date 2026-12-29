# Native text selection

Keep completed assistant prose in one native text view so selection crosses paragraphs, headings and lists. The shared [Markdown renderer](markdown-renderer.md) owns that view.

## GPUI desktop

The renderer has one selection for the window, and it runs through messages, tool calls, code, tables and diffs as in Electron. What can be selected is up to `userSelect`, as on the web: `text` on a view (`keyboard-root.gpui.tsx` around the app, `components/ui/modal.tsx` around a dialog) makes everything in it one document, and `none` takes a part out of it. A press on such a part leaves the selection alone, so a copy button or a toolbar can act on it. Give a label or control that Electron does not let users select `userSelect: "none"` in the shared style, and check it in both clients.

The renderer follows the pointer, scrolls at the edges, copies and opens the right-click menu (`rn-gpui/src/builtins/text_select.rs`). The Markdown engine only answers for its own text (`desktop/src/selection.rs`): a position is a block, such as a paragraph, a code block or a table cell, and a byte offset in it.

- A double click selects a word and a triple click a block; a drag after either grows by that unit. Shift and a click extend the selection. Escape keeps it, as in Electron.
- The chat list unmounts rows out of view. The selection keeps their text, so a long drag copies all of it. A row that comes back is recognized by its `nativeID`, which `strategy-gpui.tsx` sets.
- An inline image is one character in the selection. A formula is one for each part that a line may end after. Copy writes the image's alt text or the whole source of the formula, also when only one part is selected.
- A selection inside one message copies Markdown and HTML (`desktop/src/copy.rs`). One that leaves the message copies what a reader sees, with a blank line between paragraphs.
- A press without a drag clears the selection and still fires `onLinkPress`, `onImagePress` and the other press events. A press that turns into a drag does not.
- Selected text, links and pictures can be dragged into another app (`rn-gpui/src/drag_out.rs`). Selected text needs the button held for 150 ms before the pointer moves, as in Chromium; a quicker drag selects anew. The plain text of a drag is what the reader sees, not the Markdown that copy writes.
- A diagram is not part of the selection. A selection that crosses one copies the text on both sides, as in Electron. The copy button of a quote with a diagram in it copies its fence too.
- A right click on a link does not open the Copy menu: the view sends `onLinkContextMenu` and the app opens its link menu, also when `selectable={false}`.

`desktop/src/copy_table.json` holds what Electron copies for selections in the Markdown fixture, and a test compares the engine with it. After a change to selection copy on the web, write it again with `packages/app/gpui/parity/copied-markdown.mjs`. The engine reads the parsed document, not the source, so a table or a list comes back in one normalized form, as the web's copy does.

A press on the Markdown must also take keyboard focus from a text input, or the host sends Cmd/Ctrl+C and Cmd/Ctrl+A to the input. The view is therefore `accessible` on GPUI (`src/native/hostViewProps.gpui.ts`), which lets the host focus it without adding a tab stop, as it does a `Text`. `focusable_by_default` is not an alternative: paseo-12 reads it only when props update, and it adds a tab stop.

## Tables

On Android, a long press on text inside a table cell starts native selection within that cell, so the selection action mode copies the selected text or its Markdown. Selection stays inside the cell; the table is not one selectable run. A long press on the cell background opens the whole-table menu when `enableBlockContextMenu` is on. iOS table cells are not selectable yet (upstream #1100).

## Diagrams in lists and quotes

On iOS and Android selection stops at a Mermaid diagram. The renderer there extracts Mermaid fences into separate views because the library exposes no native block renderer override. A diagram inside a list or quote therefore appears outside that container, and its following prose starts a separate Markdown fragment.

Reopening a list marker or quote prefix on the following fragment cannot place the diagram inside the original container or continue its quote rule. Preserving the group requires a native block renderer hook or a host that owns the whole group. Keep native diagrams at the top level until that exists; nested grouping remains a known limitation.

## Leading inline images

The image decoders on iOS and Android do not support SVG badges, so the renderer shows their alt text there. Pending images share the web placeholder: a reserved image box with a small centred image glyph; confirmed acquisition or decoding failures show alt text.

The native library classifies an image from the text preceding it. A raster image at the start of a paragraph uses block sizing even when text follows; the inline size setting only affects images the library recognizes as inline. Correcting that classification requires a native library change and new app builds. JavaScript-only updates retain that classification until native app builds include a library fix.
