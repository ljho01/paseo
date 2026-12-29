# Paseo code editor

Shows and edits source files in the GPUI app. CodeMirror decides what an edit does, as it does on the
web, and this package draws the result.

| Directory | What it is                                                  |
| --------- | ----------------------------------------------------------- |
| `desktop` | The GPUI host, which the GPUI app autolinks                 |
| `src`     | An `EditorView` without a DOM, and the bindings to the host |

The app's side is [`file-panels/source`](../app/src/file-panels/source/panel.tsx). A `.gpui` file
there says how the editor looks and what surrounds it. What it does with text comes from
[`editing-extensions.ts`](../app/src/file-panels/source/editor/editing-extensions.ts), which the web
shares.

## Two halves

`CodeEditorView` has the methods of CodeMirror's `EditorView` but none of its DOM. State, commands,
history, search, parsing and the Vim package run unchanged against it, on the JavaScript thread. Add
an editing feature there, as a CodeMirror extension, and both clients have it.

An extension that draws does not work here: decorations, widgets, gutters and tooltips have no
element. `codeEditorAppearance` maps the classes of a mark to a background and an outline, and
anything else needs work on the native side.

The host keeps the text in a rope and does all that has to be quick: layout, painting, scrolling, hit
testing, the blinking cursor and the input method. It never waits for JavaScript to scroll or to
paint. It learns of a change as the edit itself, so typing costs the same in a long file.

- The calls of `NativeCodeEditor` run at once and in order on the JavaScript thread. After each one
  the host's text is that of the state, and a question about places is about that text.
- `more` in an update says that others follow. The view paints after the last.
- Lines have no color until JavaScript has parsed them. Those that show come first, then the others,
  a few at a time. An edited line keeps its colors until it gets new ones.

## Keys

A press goes to JavaScript only if the editor claims it: it has a binding, it edits, or Vim is in a
mode where keys are commands. The rest is typed through the system's text input, which is how Hangul
and dead keys work.

The app sees a claimed press first and can prevent it. Its shortcuts that would type a character,
such as the second key of a chord, are left to it through `appKeys`.

The host learns of a new mode a moment after the press that caused it. A key that comes in between
still carries its text, and `CodeEditorView` types it.

## Panels

Go to line and Vim's command line build themselves out of elements. `panel-document.ts` is as much of
a document as they need, and `panels.tsx` renders it with React Native views.

## Matching the web

The measurements are Chromium's: lengths are cut to 64ths of a pixel, a line of ASCII breaks by
Blink's own table, and a wheel, a scrollbar and the keys that scroll move the view as far and as
fast. A comment says so where a number comes from there. To compare the two clients, seed the files
with [`seed-editor.mjs`](../app/gpui/parity/seed-editor.mjs) and capture the `editor-` scenes of the
[parity harness](../app/gpui/README.md).

Known differences:

- After a jump to the end of a file with some 100,000 lines, colors come about a second later.
- A line of Thai, or another script that needs a dictionary for it, does not wrap between words.
- Right-to-left text is painted in its order, but the cursor and the selection inside of it are not.

## Test

From the repository root, the JavaScript half, and the host against the GPUI app's installed React
Native GPUI:

```sh
npx vitest run packages/paseo-code-editor/src/editor-view.test.ts
npm run gpui:install
node packages/paseo-code-editor/scripts/test-desktop.mjs
```

The build needs what the [GPUI app](../app/gpui/README.md) needs.
