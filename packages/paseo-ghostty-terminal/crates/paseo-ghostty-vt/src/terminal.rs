use std::ffi::c_void;
use std::ptr;

use crate::error::{check, expect, present, Error};
use crate::ffi;
use crate::images::{self, IMAGE_BYTE_LIMIT};
use crate::render::{CursorStyle, Frame, RenderState};
use crate::search::{Search, SearchHandle};
use crate::selection::{Gesture, Selection};
use crate::selectors::{TerminalData, TerminalOption};
use crate::tiles::Tiles;
use crate::working_directory::{self, WorkingDirectory};

/// Caps scrollback memory whatever the line limit is.
pub const SCROLLBACK_BYTE_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl From<ffi::GhosttyColorRgb> for Rgb {
    fn from(color: ffi::GhosttyColorRgb) -> Self {
        Rgb {
            r: color.r,
            g: color.g,
            b: color.b,
        }
    }
}

impl From<Rgb> for ffi::GhosttyColorRgb {
    fn from(color: Rgb) -> Self {
        ffi::GhosttyColorRgb {
            r: color.r,
            g: color.g,
            b: color.b,
        }
    }
}

/// The theme's colors. A program can still override them with OSC sequences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// The eight normal colors followed by the eight bright ones.
    pub ansi: [Rgb; 16],
}

impl Default for Palette {
    /// Ghostty's own colors.
    fn default() -> Self {
        let defaults = default_colors();
        let white = Rgb {
            r: 255,
            g: 255,
            b: 255,
        };
        Palette {
            foreground: white,
            background: Rgb::default(),
            cursor: white,
            ansi: std::array::from_fn(|index| defaults[index].into()),
        }
    }
}

fn default_colors() -> [ffi::GhosttyColorRgb; 256] {
    let mut colors = [ffi::GhosttyColorRgb::default(); 256];
    // SAFETY: the function writes exactly 256 colors.
    unsafe { ffi::ghostty_color_palette_default(colors.as_mut_ptr()) };
    colors
}

/// How many cells a character occupies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CharacterWidths {
    /// One width per grapheme cluster (DEC mode 2027 on).
    #[default]
    Graphemes,
    /// One width per codepoint, as `wcwidth` does (DEC mode 2027 off).
    Legacy,
}

#[derive(Clone, Debug)]
pub struct TerminalOptions {
    pub cols: u16,
    pub rows: u16,
    pub character_widths: CharacterWidths,
    /// Ghostty frees scrollback a page at a time, so the number of lines kept
    /// only approximates this. Zero keeps none.
    pub scrollback_lines: usize,
    pub palette: Palette,
    /// The cursor until a program picks one, and after it asks for the default
    /// again.
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseTracking {
    None,
    /// Button presses only (mode 9).
    X10,
    /// Presses and releases (mode 1000).
    Normal,
    /// Also motion while a button is held (mode 1002).
    Button,
    /// All motion (mode 1003).
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseFormat {
    X10,
    Utf8,
    Sgr,
    Urxvt,
    SgrPixels,
}

/// What the running program asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputModes {
    pub bracketed_paste: bool,
    pub focus_reporting: bool,
    /// The strongest tracking mode that is on.
    pub mouse_tracking: MouseTracking,
    /// The most capable mouse format that is on.
    pub mouse_format: MouseFormat,
    pub alternate_screen: bool,
    /// The wheel moves the cursor on the alternate screen (DEC mode 1007).
    pub alternate_scroll: bool,
    /// Kitty keyboard protocol flags; zero means legacy encoding.
    pub kitty_keyboard_flags: u8,
}

/// The size of a cell in logical pixels, which images are measured in. Zero until
/// it is known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CellSize {
    pub width: f32,
    pub height: f32,
    /// How many pixels of the display make up a logical one, each way.
    pub scale: f32,
}

impl CellSize {
    /// The size in whole pixels, as the Kitty graphics protocol needs it. It is
    /// not taller than the cell, so that no image reaches into a row that the
    /// terminal takes to be free.
    pub fn whole(self) -> (u32, u32) {
        (self.width.round() as u32, self.height.floor() as u32)
    }
}

/// The viewport's place in the scrollback, in rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scrollbar {
    /// Scrollback and active area together.
    pub total: u64,
    /// Rows above the viewport.
    pub offset: u64,
    /// Rows in the viewport.
    pub visible: u64,
}

/// Synchronized output (DEC mode 2026), as the library reports it.
struct RenderHold {
    /// Where to capture the screen when a hold begins.
    render: ffi::GhosttyRenderState,
    active: bool,
    /// How many holds have begun.
    count: u64,
}

/// What the library reports from inside its own calls.
struct Reports {
    hold: RenderHold,
    /// The last text a program put on the clipboard that nobody has taken.
    clipboard: Option<String>,
    /// What to tell programs about their images.
    replies: Vec<u8>,
}

/// Called from inside the library call that starts or ends a hold.
unsafe extern "C" fn on_render_hold(
    terminal: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    held: bool,
) {
    // SAFETY: the userdata is the terminal's own `Reports`, which nothing else
    // is reading while the library runs.
    let hold = unsafe { &mut (*userdata.cast::<Reports>()).hold };
    hold.active = held;
    if held {
        hold.count += 1;
        // The screen is complete now and half-drawn from here on. A failed
        // capture leaves the previous one, and there is no one to tell.
        // SAFETY: both handles are live.
        unsafe { ffi::ghostty_render_state_update(hold.render, terminal) };
    }
}

/// Called from inside the write that carries a program's clipboard write (OSC
/// 52). Only text for the clipboard proper is kept.
unsafe extern "C" fn on_clipboard_write(
    _terminal: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    write: *const ffi::GhosttyClipboardWrite,
) {
    // SAFETY: the request and all it points to are live until this returns.
    let request = unsafe { &*write };
    let text = (request.location == ffi::GHOSTTY_CLIPBOARD_LOCATION_STANDARD)
        .then(|| {
            (0..request.contents_len)
                // SAFETY: the array has `contents_len` entries.
                .map(|index| unsafe { &*request.contents.add(index) })
                // SAFETY: as above.
                .find(|content| unsafe { bytes(&content.mime) }.starts_with(b"text/plain"))
        })
        .flatten()
        // SAFETY: as above.
        .map(|content| String::from_utf8_lossy(unsafe { bytes(&content.data) }).into_owned());
    let reply = ffi::GhosttyClipboardWriteReply {
        size: std::mem::size_of::<ffi::GhosttyClipboardWriteReply>(),
        result: if text.is_some() {
            ffi::GHOSTTY_CLIPBOARD_WRITE_RESULT_SUCCESS
        } else {
            ffi::GHOSTTY_CLIPBOARD_WRITE_RESULT_UNSUPPORTED
        },
        ..Default::default()
    };
    if text.is_some() {
        // SAFETY: the userdata is the terminal's own `Reports`, which nothing
        // else is reading while the library runs.
        unsafe { (*userdata.cast::<Reports>()).clipboard = text };
    }
    if let Some(answer) = request.reply {
        // SAFETY: the library asks for the answer from inside this call.
        unsafe { answer(write, &reply) };
    }
}

/// Called from inside the write that a reply is for. The host answers programs,
/// but its terminal knows nothing of images.
unsafe extern "C" fn on_reply(
    _terminal: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    data: *const u8,
    length: usize,
) {
    // SAFETY: the library vouches for the reply until this returns.
    let reply = unsafe { std::slice::from_raw_parts(data, length) };
    if reply.starts_with(b"\x1b_G") {
        // SAFETY: the userdata is the terminal's own `Reports`, which nothing
        // else is reading while the library runs.
        unsafe { &mut *userdata.cast::<Reports>() }
            .replies
            .extend_from_slice(reply);
    }
}

/// # Safety
///
/// The string must be live for as long as the result is used.
unsafe fn bytes(string: &ffi::GhosttyString) -> &[u8] {
    if string.len == 0 {
        return &[];
    }
    // SAFETY: the caller vouches for the string.
    unsafe { std::slice::from_raw_parts(string.ptr, string.len) }
}

pub struct Terminal {
    raw: ffi::GhosttyTerminal,
    // The library writes through this pointer, so it is not a `Box`.
    reports: *mut Reports,
    // Ghostty's change tracking has one consumer, so the terminal owns it.
    render: RenderState,
    // These are dropped after the terminal is freed. The library allows that:
    // freeing the terminal releases what they track inside it.
    pub(crate) search: SearchHandle,
    pub(crate) gesture: Gesture,
    /// See [`Terminal::set_cell_size`].
    cell: CellSize,
    pub(crate) tiles: Tiles,
}

// SAFETY: libghostty-vt ties no object to a thread. It asks only that calls on
// one terminal be serialized, which `&mut self` and the `!Sync` handles give.
unsafe impl Send for Terminal {}

impl Terminal {
    pub fn new(options: TerminalOptions) -> Result<Terminal, Error> {
        let render = RenderState::new()?;
        let gesture = Gesture::new()?;
        let mut raw = ptr::null_mut();
        // SAFETY: a NULL allocator selects the default one.
        check(unsafe {
            ffi::ghostty_terminal_new(ptr::null(), &mut raw, options.cols, options.rows)
        })?;
        let reports = Box::into_raw(Box::new(Reports {
            hold: RenderHold {
                render: render.raw(),
                active: false,
                count: 0,
            },
            clipboard: None,
            replies: Vec::new(),
        }));
        let mut terminal = Terminal {
            raw,
            reports,
            render,
            search: SearchHandle::empty(),
            gesture,
            cell: CellSize::default(),
            tiles: Tiles::default(),
        };
        // On failure, dropping `terminal` frees it.
        terminal.search = SearchHandle::new(raw)?;
        terminal.watch_reports()?;
        terminal.set_scrollback_lines(options.scrollback_lines)?;
        images::accept_png();
        terminal.set(
            TerminalOption::KITTY_IMAGE_STORAGE_LIMIT,
            &(IMAGE_BYTE_LIMIT as u64),
        )?;
        // A mode default, so that it survives the program resetting the terminal.
        let graphemes = ffi::GhosttyTerminalModeConfig {
            mode: ffi::GHOSTTY_MODE_GRAPHEME_CLUSTER,
            value: options.character_widths == CharacterWidths::Graphemes,
        };
        terminal.set(TerminalOption::MODE_DEFAULT, &graphemes)?;
        terminal.set_palette(&options.palette)?;
        terminal.set_default_cursor(options.cursor_style, options.cursor_blink)?;
        Ok(terminal)
    }

    /// Feeds output from the pty. Sequences may be split across calls.
    pub fn write(&mut self, mut output: &[u8]) {
        while let Some(image) = self.write_until_image(&mut output) {
            self.show_image(image.decode());
        }
    }

    /// Gives `output` to the library as it is.
    pub(crate) fn feed(&mut self, output: &[u8]) {
        // SAFETY: the slice is valid for the duration of the call.
        unsafe { ffi::ghostty_terminal_vt_write(self.raw, output.as_ptr(), output.len()) };
    }

    /// Runs `write`, which writes to the terminal, with the viewport staying on the rows
    /// it shows. At the bottom it would otherwise follow the output.
    pub fn in_place<T>(&mut self, write: impl FnOnce(&mut Self) -> T) -> T {
        if !self.is_at_bottom() {
            return write(self);
        }
        let top = ffi::GhosttyPoint {
            tag: ffi::GHOSTTY_POINT_TAG_VIEWPORT,
            value: ffi::GhosttyPointValue {
                coordinate: ffi::GhosttyPointCoordinate { x: 0, y: 0 },
            },
        };
        let mut row = ptr::null_mut();
        // SAFETY: the terminal is live and has a row.
        expect(unsafe { ffi::ghostty_terminal_grid_ref_track(self.raw, top, &mut row) });
        let written = write(self);
        let mut at = ffi::GhosttyPointCoordinate::default();
        let screen = ffi::GHOSTTY_POINT_TAG_SCREEN;
        // SAFETY: the reference is live, and freed once.
        let kept = unsafe {
            let result = ffi::ghostty_tracked_grid_ref_point(row, screen, &mut at);
            ffi::ghostty_tracked_grid_ref_free(row);
            result
        };
        // The row can have scrolled out of the history altogether.
        self.scroll_to(if kept == ffi::GHOSTTY_SUCCESS {
            u64::from(at.y)
        } else {
            0
        });
        written
    }

    /// Resizes the grid, reflowing the primary screen. Ends a render hold.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), Error> {
        let (width, height) = self.cell.whole();
        // SAFETY: the handle is live.
        check(unsafe { ffi::ghostty_terminal_resize(self.raw, cols, rows, width, height) })
    }

    /// Says how large a cell is, which images are measured against. None shows
    /// before this is known. Ends a render hold.
    pub fn set_cell_size(&mut self, cell: CellSize) -> Result<(), Error> {
        if std::mem::replace(&mut self.cell, cell).whole() == cell.whole() {
            return Ok(());
        }
        self.resize(self.cols(), self.rows())
    }

    pub(crate) fn cell_size(&self) -> CellSize {
        self.cell
    }

    /// Changes [`TerminalOptions::scrollback_lines`]. Fewer lines drop the
    /// oldest output.
    pub fn set_scrollback_lines(&mut self, lines: usize) -> Result<(), Error> {
        let bytes = if lines == 0 { 0 } else { SCROLLBACK_BYTE_LIMIT };
        self.set(TerminalOption::SCROLLBACK_MAX_LINES, &lines)?;
        self.set(TerminalOption::SCROLLBACK_MAX_BYTES, &bytes)
    }

    /// Clears the screen, scrollback, modes and selection, keeping size,
    /// options and the search query.
    pub fn reset(&mut self) {
        self.selection().clear();
        self.tiles = Tiles::default();
        // SAFETY: the handle is live.
        unsafe { ffi::ghostty_terminal_reset(self.raw) };
    }

    pub fn set_palette(&mut self, palette: &Palette) -> Result<(), Error> {
        let mut colors = default_colors();
        for (slot, color) in colors.iter_mut().zip(palette.ansi) {
            *slot = color.into();
        }
        self.set(TerminalOption::COLOR_PALETTE, &colors)?;
        for (option, color) in [
            (TerminalOption::COLOR_FOREGROUND, palette.foreground),
            (TerminalOption::COLOR_BACKGROUND, palette.background),
            (TerminalOption::COLOR_CURSOR, palette.cursor),
        ] {
            self.set(option, &ffi::GhosttyColorRgb::from(color))?;
        }
        Ok(())
    }

    fn set_default_cursor(&mut self, style: CursorStyle, blink: bool) -> Result<(), Error> {
        self.set(TerminalOption::DEFAULT_CURSOR_STYLE, &style.raw())?;
        self.set(TerminalOption::DEFAULT_CURSOR_BLINK, &blink)?;
        // The defaults take effect when a program asks for them (DECSCUSR 0).
        self.feed(b"\x1b[0 q");
        Ok(())
    }

    /// Snapshots the viewport for painting. During a render hold this is the
    /// screen as it was when the hold began. Changes stay marked dirty until a
    /// frame clears them, however many frames are taken in between.
    pub fn frame(&mut self) -> Result<Frame<'_>, Error> {
        if self.render_hold().is_none() {
            // SAFETY: the terminal is live and exclusively borrowed.
            unsafe { self.render.update(self.raw) }?;
        }
        // SAFETY: as above.
        Ok(unsafe { self.render.captured(self.raw, &self.tiles) })
    }

    /// The hold the program has on painting while it draws a frame
    /// (synchronized output, DEC mode 2026). Each hold has its own number.
    ///
    /// Nothing here has a clock, so the caller releases a hold that lasts too
    /// long. [`Terminal::resize`] and [`Terminal::reset`] end one too.
    pub fn render_hold(&self) -> Option<u64> {
        // SAFETY: the library writes it only while `self` is borrowed mutably.
        let hold = unsafe { &(*self.reports).hold };
        hold.active.then_some(hold.count)
    }

    /// Ends the hold numbered `number`, if it is still the one in progress.
    pub fn release_render_hold(&mut self, number: u64) {
        if self.render_hold() != Some(number) {
            return;
        }
        let off = ffi::GhosttyTerminalModeConfig {
            mode: ffi::GHOSTTY_MODE_SYNCHRONIZED_OUTPUT,
            value: false,
        };
        self.set(TerminalOption::MODE, &off)
            .expect("turning synchronized output off");
        // Changing a mode from here does not report it.
        // SAFETY: the library is not running.
        unsafe { (*self.reports).hold.active = false };
    }

    /// The text a program put on the clipboard since the last call. Later
    /// writes replace earlier ones, as they would there.
    pub fn take_clipboard_write(&mut self) -> Option<String> {
        // SAFETY: the library is not running.
        unsafe { (*self.reports).clipboard.take() }
    }

    /// What to send programs that asked about their images, since the last call.
    pub fn take_replies(&mut self) -> Vec<u8> {
        // SAFETY: the library is not running.
        std::mem::take(unsafe { &mut (*self.reports).replies })
    }

    pub(crate) fn reply(&mut self, reply: &str) {
        // SAFETY: the library is not running.
        unsafe { &mut (*self.reports).replies }.extend_from_slice(reply.as_bytes());
    }

    /// Finding text on the screen and in the scrollback.
    pub fn search(&mut self) -> Search<'_> {
        Search { terminal: self }
    }

    /// Selecting text with the pointer and reading it back.
    pub fn selection(&mut self) -> Selection<'_> {
        Selection { terminal: self }
    }

    pub(crate) fn raw(&self) -> ffi::GhosttyTerminal {
        self.raw
    }

    pub(crate) fn selected(&self) -> Option<ffi::GhosttySelection> {
        let mut selection = ffi::GhosttySelection::default();
        present(self.get_into(TerminalData::SELECTION, &mut selection)).then_some(selection)
    }

    /// `selection` must come from the terminal as it is now. `None` clears it.
    pub(crate) fn select(&mut self, selection: Option<&ffi::GhosttySelection>) {
        let option = TerminalOption::SELECTION;
        match selection {
            Some(selection) => self.set(option, selection),
            None => self.unset(option),
        }
        .expect("setting the selection");
    }

    pub fn cols(&self) -> u16 {
        self.get(TerminalData::COLS)
    }

    pub fn rows(&self) -> u16 {
        self.get(TerminalData::ROWS)
    }

    pub fn input_modes(&self) -> InputModes {
        let mouse_tracking = [
            (ffi::GHOSTTY_MODE_MOUSE_EVENT_ANY, MouseTracking::Any),
            (ffi::GHOSTTY_MODE_MOUSE_EVENT_BUTTON, MouseTracking::Button),
            (ffi::GHOSTTY_MODE_MOUSE_EVENT_NORMAL, MouseTracking::Normal),
            (ffi::GHOSTTY_MODE_MOUSE_EVENT_X10, MouseTracking::X10),
        ];
        let formats = [
            (
                ffi::GHOSTTY_MODE_MOUSE_FORMAT_SGR_PIXELS,
                MouseFormat::SgrPixels,
            ),
            (ffi::GHOSTTY_MODE_MOUSE_FORMAT_SGR, MouseFormat::Sgr),
            (ffi::GHOSTTY_MODE_MOUSE_FORMAT_URXVT, MouseFormat::Urxvt),
            (ffi::GHOSTTY_MODE_MOUSE_FORMAT_UTF8, MouseFormat::Utf8),
        ];
        let screen: ffi::GhosttyTerminalScreen = self.get(TerminalData::ACTIVE_SCREEN);
        InputModes {
            bracketed_paste: self.mode(ffi::GHOSTTY_MODE_BRACKETED_PASTE),
            focus_reporting: self.mode(ffi::GHOSTTY_MODE_FOCUS_EVENT),
            mouse_tracking: self
                .first_enabled(&mouse_tracking)
                .unwrap_or(MouseTracking::None),
            mouse_format: self.first_enabled(&formats).unwrap_or(MouseFormat::X10),
            alternate_screen: screen == ffi::GHOSTTY_TERMINAL_SCREEN_ALTERNATE,
            alternate_scroll: self.mode(ffi::GHOSTTY_MODE_MOUSE_ALTERNATE_SCROLL),
            kitty_keyboard_flags: self.get(TerminalData::KITTY_KEYBOARD_FLAGS),
        }
    }

    /// Scrolls the viewport; negative is up, into the scrollback.
    pub fn scroll_delta(&mut self, rows: isize) {
        self.scroll(
            ffi::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA,
            ffi::GhosttyTerminalScrollViewportValue { delta: rows },
        );
    }

    /// Puts `row` of the scrollback at the top of the viewport, or as near as
    /// there is a screenful for. See [`Scrollbar::offset`].
    pub fn scroll_to(&mut self, row: u64) {
        self.scroll(
            ffi::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_ROW,
            ffi::GhosttyTerminalScrollViewportValue { row: row as usize },
        );
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll(
            ffi::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM,
            Default::default(),
        );
    }

    /// The row and column output goes to next, where the viewport is at the
    /// bottom.
    pub fn cursor_cell(&self) -> (u16, u16) {
        (
            self.get(TerminalData::CURSOR_Y),
            self.get(TerminalData::CURSOR_X),
        )
    }

    /// Whether the viewport follows new output.
    pub fn is_at_bottom(&self) -> bool {
        self.get(TerminalData::VIEWPORT_ACTIVE)
    }

    pub fn scrollbar(&self) -> Scrollbar {
        let scrollbar: ffi::GhosttyTerminalScrollbar = self.get(TerminalData::SCROLLBAR);
        Scrollbar {
            total: scrollbar.total,
            offset: scrollbar.offset,
            visible: scrollbar.len,
        }
    }

    /// The title the program set, or an empty string.
    pub fn title(&self) -> String {
        String::from_utf8_lossy(&self.string(TerminalData::TITLE)).into_owned()
    }

    /// The directory the shell last reported (OSC 7), with the host it named.
    pub fn working_directory(&self) -> Option<WorkingDirectory> {
        working_directory::decode(&self.string(TerminalData::PWD))
    }

    /// The value of the first listed mode that is on.
    fn first_enabled<T: Copy>(&self, modes: &[(u16, T)]) -> Option<T> {
        modes
            .iter()
            .find(|(mode, _)| self.mode(*mode))
            .map(|(_, value)| *value)
    }

    fn mode(&self, mode: u16) -> bool {
        let mut config = ffi::GhosttyTerminalModeConfig { mode, value: false };
        self.read(TerminalData::MODE, &mut config);
        config.value
    }

    fn watch_reports(&mut self) -> Result<(), Error> {
        let hold: unsafe extern "C" fn(ffi::GhosttyTerminal, *mut c_void, bool) = on_render_hold;
        let clipboard: unsafe extern "C" fn(
            ffi::GhosttyTerminal,
            *mut c_void,
            *const ffi::GhosttyClipboardWrite,
        ) = on_clipboard_write;
        let reply: unsafe extern "C" fn(ffi::GhosttyTerminal, *mut c_void, *const u8, usize) =
            on_reply;
        // Pointer options take the pointer itself, not a pointer to it.
        for (option, value) in [
            (
                ffi::GHOSTTY_TERMINAL_OPT_USERDATA,
                self.reports.cast_const().cast(),
            ),
            (ffi::GHOSTTY_TERMINAL_OPT_RENDER_HOLD, hold as *const c_void),
            (
                ffi::GHOSTTY_TERMINAL_OPT_CLIPBOARD_WRITE,
                clipboard as *const c_void,
            ),
            (ffi::GHOSTTY_TERMINAL_OPT_WRITE_PTY, reply as *const c_void),
        ] {
            // SAFETY: the pointers stay valid as long as the terminal.
            check(unsafe { ffi::ghostty_terminal_set(self.raw, option, value) })?;
        }
        Ok(())
    }

    fn scroll(
        &mut self,
        tag: ffi::GhosttyTerminalScrollViewportTag,
        value: ffi::GhosttyTerminalScrollViewportValue,
    ) {
        let behavior = ffi::GhosttyTerminalScrollViewport { tag, value };
        // SAFETY: the handle is live.
        unsafe { ffi::ghostty_terminal_scroll_viewport(self.raw, behavior) };
    }

    fn set<T>(&mut self, option: TerminalOption<T>, value: &T) -> Result<(), Error> {
        let value = ptr::from_ref(value).cast::<c_void>();
        // SAFETY: the selector fixes `T`, and the library copies the value.
        check(unsafe { ffi::ghostty_terminal_set(self.raw, option.raw(), value) })
    }

    fn unset<T>(&mut self, option: TerminalOption<T>) -> Result<(), Error> {
        // SAFETY: NULL clears an option.
        check(unsafe { ffi::ghostty_terminal_set(self.raw, option.raw(), ptr::null()) })
    }

    pub(crate) fn read<T>(&self, data: TerminalData<T>, out: &mut T) {
        expect(self.get_into(data, out));
    }

    fn get_into<T>(&self, data: TerminalData<T>, out: &mut T) -> ffi::GhosttyResult {
        let out = ptr::from_mut(out).cast();
        // SAFETY: the selector fixes `T`.
        unsafe { ffi::ghostty_terminal_get(self.raw, data.raw(), out) }
    }

    pub(crate) fn get<T: Default>(&self, data: TerminalData<T>) -> T {
        let mut value = T::default();
        self.read(data, &mut value);
        value
    }

    fn string(&self, data: TerminalData<ffi::GhosttyString>) -> Vec<u8> {
        let mut string = ffi::GhosttyString {
            ptr: ptr::null(),
            len: 0,
        };
        self.read(data, &mut string);
        if string.len == 0 {
            return Vec::new();
        }
        // SAFETY: borrowed until the next mutation, and copied right here.
        unsafe { std::slice::from_raw_parts(string.ptr, string.len) }.to_vec()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: the handle is live, and freeing it ends the only other use of
        // `reports`, which came from `Box::into_raw`.
        unsafe {
            ffi::ghostty_terminal_free(self.raw);
            drop(Box::from_raw(self.reports));
        }
    }
}
