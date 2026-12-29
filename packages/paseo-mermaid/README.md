# Paseo Mermaid

Draws Mermaid diagrams in the GPUI app with the Mermaid library itself, without a web view.

| Directory | What it is                                  |
| --------- | ------------------------------------------- |
| `desktop` | The GPUI host, which the GPUI app autolinks |
| `src`     | The JavaScript bindings                     |

The app's side is [`native-runtime.gpui.tsx`](../app/src/components/markdown/fence/mermaid/native-runtime.gpui.tsx).

## Script

Mermaid needs a page to measure text and to build its SVG in. `desktop/src/runtime.gen.js` has the
same entry point and the same page as the web view's document, on a small DOM of our own. Its source
is [`runtime`](../app/src/components/markdown/fence/mermaid/runtime): `dom` is that DOM, and
`isolate-drawing.ts` makes a drawing of the finished SVG. After a change there, or an update of
Mermaid, run this in `packages/app` and build the app again:

```sh
npm run build:mermaid-runtime
```

The DOM lays out what Mermaid puts into a diagram, not any page. When a new kind of diagram comes out
wrong, compare its boxes with Chrome's first: Mermaid places everything by `getBBox()` and
`getBoundingClientRect()`, so one wrong size moves the rest.

The script runs in a V8 of its own on a thread of its own, so a large diagram delays neither typing
nor scrolling. The thread starts with the first diagram and ends 30 seconds after the last, because
Mermaid keeps about 80 MB.

## Drawing

- `NativeMermaid.render(diagram)` answers with the size of a diagram. `MermaidView` shows the
  `diagram` that was rendered, and renders one it does not know.
- Text is measured and painted by GPUI, so a label fits its box. Turned or stroked text is drawn as
  outlines with the shapes.
- Shapes are drawn as pixels at the scale that shows, again after every zoom. Chrome gives a pixel
  four samples, and `raster.rs` does the same: exact coverage makes thin lines look different.
- `surface.rs` puts a diagram on the pixel grid where Chrome puts the frame of one.
- Text inside of a diagram cannot be selected, as on the web.

## Test

From the repository root, against the GPUI app's installed React Native GPUI:

```sh
npm run gpui:install
node packages/paseo-mermaid/scripts/test-desktop.mjs
```

The tests of the script are beside its source. To compare every kind of diagram with Electron, start
the fixture daemon with `--mermaid` and capture the `mermaid-*` scenes of the
[parity tools](../app/gpui/parity).
