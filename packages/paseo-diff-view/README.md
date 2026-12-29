# Paseo diff view

Paints a diff in the GPUI app as one element, as the web app paints it on a canvas.

| Directory | What it is                                  |
| --------- | ------------------------------------------- |
| `desktop` | The GPUI host, which the GPUI app autolinks |
| `src`     | The JavaScript bindings                     |

The app lays the diff out with the model that the web uses. This package measures text for that
layout and paints the result. The app's side is
[`diff-document/gpui`](../app/src/git/diff-document/gpui/surface.tsx).

## Text

`NativeDiffText` measures with the fonts and the shaping that `DiffView` paints with, so hit testing
and wrapping agree with what shows. Its calls block the JavaScript thread, so the app measures ASCII
in a font with fixed columns by itself.

## View

- `drawing` is a `DiffDrawing` as JSON. Send the rows around the viewport: rows left out are not
  painted, and a scroll view moves the view before JavaScript hears of it.
- A new `drawing` keeps the shaped lines whose text and colors did not change.
- `selection` and `activeFile` are apart from `drawing`, so that a drag or a hover sends no rows.
- The view scrolls the code of each file sideways by itself and reports it through `onDiffScroll`.
  `offset` in the drawing counts only when the view first shows the file.
- One gesture scrolls either the code of one file or the scroll view around the document. The code of
  each file is one of the window's scroll containers, so GPUI chooses (`Window::offer_scroll`).
- Long lines are measured in pieces, and `seams` says where they were cut. The view shapes the same
  pieces, because text shaped alone can differ from the same text in the middle of a line, and skips
  those out of sight.
- `onDiffPress` comes before `onContextMenu`, so JavaScript knows the line a menu opens on.
- The focused view takes Copy and Select All from the Edit menu and their keys. It takes Escape only
  while text is selected.

## Test

From the repository root, against the GPUI app's installed React Native GPUI:

```sh
npm run gpui:install
node packages/paseo-diff-view/scripts/test-desktop.mjs
```

The build needs what the [GPUI app](../app/gpui/README.md) needs.
