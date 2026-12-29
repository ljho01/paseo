# Paseo Ghostty terminal

Native terminal views over the official, unpatched `libghostty-vt`.

| Directory                 | What it is                                                          |
| ------------------------- | ------------------------------------------------------------------- |
| `crates/paseo-ghostty-vt` | The terminal engine. No UI framework, so any native host can use it |
| `desktop`                 | The GPUI host, which the GPUI app autolinks                         |
| `src`                     | The JavaScript bindings                                             |

The GPUI app's terminal pane draws with it, through
[`terminal-emulator.gpui.tsx`](../app/src/components/terminal-emulator.gpui.tsx).

## Engine

```rust
let mut terminal = Terminal::new(TerminalOptions {
    cols: 80,
    rows: 24,
    character_widths: CharacterWidths::Graphemes,
    scrollback_lines: 10_000,
    palette: Palette::default(),
    cursor_style: CursorStyle::Block,
    cursor_blink: false,
})?;

terminal.write(pty_output);
let mut frame = terminal.frame()?;
let mut rows = frame.rows();
while let Some(mut row) = rows.next() {
    if row.is_dirty() {
        // paint row.cells()
    }
}
frame.mark_clean();
```

Input goes the other way. Each encoder returns the bytes to write to the pty, shaped by the modes
the program has set.

| You have        | Call                                                     |
| --------------- | -------------------------------------------------------- |
| A key           | `KeyEncoder::encode`                                     |
| A mouse event   | `MouseEncoder::encode`, one encoder per view             |
| Pasted text     | `Terminal::encode_paste`                                 |
| A focus change  | `Terminal::encode_focus`                                 |
| A find query    | `Terminal::search`, then paint `SearchResults::viewport` |
| A pointer drag  | `Terminal::selection`, then paint `Row::selection`       |
| A copy shortcut | `Terminal::selection`, then `Selection::text`            |

## GPUI host

`NativeGhosttyTerminal` owns terminals by session id and takes pty output as bytes.
`PaseoGhosttyTerminalView` shows one of them.

- Pass output through `toExactArrayBuffer`. The module rejects a `Uint8Array`.
- A view can mount before its session is created, and stays attached across a destroy and create.
- A view with `presented` false is never repainted. Its terminal keeps taking output.
- Nothing repaints between `replayBegin` and `replayEnd`, and a view drawn meanwhile keeps its old
  screen.
- `fontFamily` takes a CSS font list. The first installed family sets the cell size and the others
  are its fallbacks. Unset, the view uses 13 px Menlo on macOS and DejaVu Sans Mono elsewhere.
- The view reports the grid that fits it through `onTerminalResize`. It does not resize the
  session; the caller does.
- Keys, pasted text, mouse and wheel reports and focus reports come out of `onTerminalInput`,
  encoded for the modes the program has set. Input crosses as UTF-8, so a mouse report in the legacy
  encoding is dropped past column 95. SGR reports (`?1006h`) have no limit.
- `onTerminalSelectionChange` says when something becomes selected or nothing is any more.
  `getSelection` returns the text.
- What a program puts on the clipboard (OSC 52) and what the terminal answers about images come from
  the module, as `onClipboardWrite` and `onReply`, because they belong to a session and not to a
  view. Neither repeats in a replay. A program that asks for the clipboard gets no answer.
- `setScrollback` changes the terminal that is there. The session and its output stay.

### Keys and wheel

- The view claims the keys it sends to the program, so React never sees them. The app's shortcuts
  have to be in `appShortcuts` up front, because React cannot claim a key back.
- Without the Kitty keyboard protocol, a key with modifiers sends what xterm.js sends, not Ghostty's
  CSI u: Ctrl+I is a tab, and Ctrl+Shift and a letter is nothing. On macOS that includes Command with
  Enter, Escape, Home, End, Page Up, Page Down, Delete and the function keys.
- Shift and Page Up or Page Down scroll the history, a row less than a page at a time, unless the
  program uses the Kitty protocol.
- The wheel scrolls the history on the normal screen, goes to the program when it tracks the mouse,
  and becomes arrow keys on the alternate screen. Shift keeps it from the program, and Alt turns it
  five times as far. What is around the view does not scroll with it.
- A program hears of the wheel as often as from xterm.js: one event is one step at most, and a slow
  notch of a mouse on macOS is less than one.
- Pasting a file or an image goes to `onTerminalFilePaste` instead of the program. Text wins over an
  image when the clipboard has both.

### Input methods

- Text being composed is drawn at the cursor, over the cells there, and the candidate window opens
  below it. The program gets it when it is committed.
- Whatever the user does next commits it first: a key, a click, a paste, a shortcut of the app, or a
  move to another tab. An input method keeps its own copy of the text and would type it again, so the
  window tells it to forget that. AppKit does not: it sees one view for the whole window, and cannot
  tell that focus moved inside it.

### Pointer and selection

- A program that tracks the mouse gets presses, drags, releases and motion. Shift takes the pointer
  back.
- Otherwise a drag selects characters, a double click a word and a triple click a line. Shift and a
  click extends from the last press, and a drag past the top or bottom scrolls. Option and a drag
  selects a block. As in xterm.js, the right half of a cell counts as the next one, and all that can
  be selected includes the empty rows below the text.
- Option and a click moves the shell's cursor, by sending it the arrow keys that lead there.
- Typing, pasting, clicking once or a press that goes to the program clears the selection.
- A right click, or Control and a click on macOS, selects the word or the link under it unless
  something there is selected, and opens the menu. A program that tracks the mouse gets the press as
  well.
- With `scrollbar` set, the grid keeps clear of a lane on the right for it.

### Links and find

- The view finds hyperlinks (OSC 8) itself. For the others it sends the text of the line under the
  pointer to `onTerminalLinkText`, and `setLinks` answers with offsets into it: only the app knows
  which words are its files. A click reports the link and opens nothing.
- A line is asked about at once, and then no other until one has stood still for 50 ms. Output that
  streams past the pointer would ask about each of its lines, and the app asks the host about the
  files in them.
- `find` highlights every match, marks their rows next to the scrollbar and scrolls to the selected
  one. While find has matches, new output leaves the viewport where it is. `onTerminalFindResult`
  has the count, and whether the selected match is under the find field, whose size `setFindField`
  gives.

### Painting

- The selection is a tint between the cell backgrounds and the glyphs. A theme that recolors
  selected text draws the row a second time in that color and clips each to its side of the edge,
  so no glyph moves when the selection does. Splitting the text runs at the edge would reshape them.
- As in xterm.js, a selected cell keeps half of a background of its own, and the lines of a box and
  the arrows of a prompt keep half of their color.
- While a program is inside synchronized output (DEC 2026), a view shows the screen as it was when
  that frame began, for up to a second. The library reports each hold as it starts, so a finished
  frame is not lost when the next one begins before a repaint.
- The grid is the one that xterm.js makes of the same font: `Metrics::fit` rounds as a browser and
  the WebGL addon do. One terminal must have the same columns in every Paseo app.
- Box drawing, blocks, Braille and Powerline characters are not taken from the font.
  `painter/glyphs.txt` has the shapes of xterm.js, which `scripts/generate-glyphs.mjs` writes from the
  installed `@xterm/addon-webgl`. Run it after upgrading that package. Each shape is rasterized once
  for a size of cell.
- macOS draws Apple Color Emoji larger than asked at small sizes, by an amount that depends on the
  size before display scaling. `EmojiFit` undoes it, since a browser asks for the scaled size.
- Contextual alternates are on, which is where programming fonts keep `=>` and `!=`, and standard
  ligatures off, so prose has no `fi`. A ligature is not made across a change of color or style.
- An underline is cleared around the descenders that cross it, by drawing them in the background's
  color all around first.
- Images are placed by whole logical pixels to a cell and drawn against the real cell, so one that
  is given cells fills them exactly. A picture is converted once, and leaves the graphics card when no
  image in view shows it.
- Ghostty's dirty flags have one consumer, the session. Views of a session share its screen and
  find what changed by comparing rows, so a view never clears a flag another still needs.
- Each character is moved to its cell after shaping, whatever the font advances by. Text that goes
  from right to left cannot be, and a run with it is shaped again cell by cell. So are emoji, which
  have a size of their own.
- SGR blink is not animated.

## Test

```sh
cd crates/paseo-ghostty-vt
cargo test
```

The host is tested against the GPUI app's installed React Native GPUI, from the repository root:

```sh
npm run gpui:install
node packages/paseo-ghostty-terminal/scripts/test-desktop.mjs
```

The builds need Node, a Rust toolchain and libclang. They run `scripts/prepare-libghostty-vt.mjs`,
which fetches the library on first use. The host also needs what the
[GPUI app](../app/gpui/README.md) needs.

## Provenance

`VERSION` pins the release, its upstream minisign public key, the SHA-256 of each archive and the
Zig release. The script checks the hash and the signature of everything it downloads from the
release, and the hash of Zig.

| Target                      | Library                                       |
| --------------------------- | --------------------------------------------- |
| macOS `aarch64` or `x86_64` | A slice of the official static XCFramework    |
| Linux `x86_64`              | Built offline with Zig from the source bundle |

Windows and Linux `arm64` are not supported.

`desktop/src/painter/glyphs.txt` is generated from xterm.js, which is under the MIT license.

Downloads and builds are cached in `~/.cache/paseo-ghostty-vt`, or `$XDG_CACHE_HOME`. Set
`PASEO_GHOSTTY_CACHE_DIR` to move the cache. On Linux, set `ZIG` to use an installed Zig of the
pinned minor version.

The Rust bindings are generated from the release headers at build time. Tests compare them with the
layout the linked library reports in `ghostty_type_json()`, so upgrading the pin fails a test rather
than reading a wrong offset.

## Behavior to know about

- A `Terminal` does not answer queries. The pty's owner does that. It answers only about images and
  sizes in pixels, in `Terminal::take_replies`, because Paseo's daemon runs an engine without them.
- Dirty flags stay set until a frame clears them, so reading a frame without painting is safe.
- The scrollback line limit is an estimate, because Ghostty frees whole pages. Scrollback is also
  capped at 16 MiB.
- A cell keeps at most 64 codepoints after its first.
- Images come with the Kitty graphics protocol, as Sixel, or with iTerm2's protocol, always in the
  output itself. A path to a file is refused: the program can run on another machine. Animations show
  their first frame. A replay has text only, so images are gone after reconnecting.
- Ghostty knows only the Kitty protocol. `tiles` in the engine crate takes the other two out of the
  output, decodes them and writes a character of its own into each cell that an image covers, so text
  written there replaces that part of it, as programs expect. Text that was in those cells before is
  gone, even where the image is transparent.
- The session decodes images without its lock, so that views go on while a large one arrives. Kitty
  images in other formats than PNG are left to the library, which has little to do for them.
- iTerm2's protocol takes PNG, JPEG, GIF, WebP and QOI, and not AVIF. It shows files and does not save
  them. Sixel images always scroll with the text: there is no DECSET 80.
- Option is Alt on macOS. When Option typed a symbol, the host lists Alt in
  `KeyEvent::consumed_mods`.
- Search ignores the case of ASCII letters only.
- Selecting a match, or a drag past the top or bottom edge, scrolls the viewport.
- A highlighted range takes in a cell when the cell's first column is inside it.
