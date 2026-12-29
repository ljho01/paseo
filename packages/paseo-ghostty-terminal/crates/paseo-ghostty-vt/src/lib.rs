//! A safe terminal engine over the official `libghostty-vt`.
//!
//! [`Terminal`] owns the VT state, and [`Terminal::frame`] turns it into rows
//! and cells to paint. [`KeyEncoder`], [`MouseEncoder`],
//! [`Terminal::encode_paste`] and [`Terminal::encode_focus`] turn input into the
//! bytes the program asked for.
//!
//! This is a view of a terminal whose pty lives elsewhere, so it does not reply
//! to queries such as DA1, DSR or OSC 10. Only what the other end cannot answer,
//! about inline images and sizes in pixels, is there to send
//! ([`Terminal::take_replies`]).

mod error;
mod ffi;
mod images;
mod input;
mod line;
mod render;
mod search;
mod selection;
mod selectors;
mod surface;
mod terminal;
mod tiles;
mod working_directory;

#[cfg(test)]
mod abi_test;

pub use error::Error;
pub use images::{ImageLayer, Picture, PictureId, Placement, IMAGE_BYTE_LIMIT};
pub use input::{
    Key, KeyAction, KeyEncoder, KeyEvent, Mods, MouseAction, MouseButton, MouseEncoder, MouseEvent,
    WheelDirection,
};
pub use line::{Line, LineCell};
pub use render::{
    Cell, CellStyle, CellWidth, Cells, Colors, Cursor, CursorPosition, CursorStyle, Dirty, Frame,
    Row, RowId, Rows, Underline,
};
pub use search::{Direction, MatchSpan, Search, SearchResults};
pub use selection::{Autoscroll, Click, Selection, Shown};
pub use surface::{Pointer, SurfaceGeometry};
pub use terminal::{
    CellSize, CharacterWidths, InputModes, MouseFormat, MouseTracking, Palette, Rgb, Scrollbar,
    Terminal, TerminalOptions, SCROLLBACK_BYTE_LIMIT,
};
pub use tiles::{DecodedImage, EncodedImage, Tile, TiledPicture};
pub use working_directory::WorkingDirectory;

/// The version of the linked `libghostty-vt`.
pub fn library_version() -> &'static str {
    // SAFETY: returns a static, NUL-terminated string.
    let version = unsafe { std::ffi::CStr::from_ptr(ffi::ghostty_version()) };
    version.to_str().expect("the version is ASCII")
}
