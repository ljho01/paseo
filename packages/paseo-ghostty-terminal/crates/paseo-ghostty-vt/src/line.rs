//! The whole line of output around a row of the viewport: what a program wrote
//! between two line breaks, however many rows that wrapped over. This is what to
//! look for links in.

use std::ops::Range;
use std::ptr;

use crate::error::{encode, expect};
use crate::ffi;
use crate::render::{read_cell, CellWidth};
use crate::selectors::{CellData, GridRowData};
use crate::terminal::Terminal;
use crate::tiles;

/// How many columns past the given row, each way, a line is read. Output with
/// no line breaks is one endless line.
const REACH: u32 = 2048;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// Blank cells are spaces, but for those after the last character.
    pub text: String,
    /// What `text` is made of, left to right and top to bottom.
    pub cells: Vec<LineCell>,
    /// The hyperlinks (OSC 8) in the line.
    pub hyperlinks: Vec<String>,
}

/// One character of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCell {
    /// From the top of the viewport, and negative above it.
    pub row: i64,
    pub column: u16,
    pub width: CellWidth,
    /// Where the character ends in [`Line::text`].
    pub text_end: usize,
    /// An index into [`Line::hyperlinks`].
    pub hyperlink: Option<usize>,
}

impl Terminal {
    /// The line that row `row` of the viewport is part of.
    pub fn line(&self, row: u16) -> Line {
        let scrollbar = self.scrollbar();
        let at = (scrollbar.offset as u32 + u32::from(row)).min(scrollbar.total as u32 - 1);
        let reach = REACH.div_ceil(u32::from(self.cols()));
        let mut first = at;
        while first > 0 && at - first < reach && self.row_flag(first, GridRowData::CONTINUES) {
            first -= 1;
        }
        let mut last = at;
        while last - at < reach && self.row_flag(last, GridRowData::WRAPS) {
            last += 1;
        }

        let mut line = Line::default();
        for screen_row in first..=last {
            for column in 0..self.cols() {
                self.read_line_cell(screen_row, column, scrollbar.offset, &mut line);
            }
        }
        line.text.truncate(line.text.trim_end_matches(' ').len());
        let end = line.text.len();
        line.cells.retain(|cell| cell.text_end <= end);
        line
    }

    /// How many characters `columns` of row `row` of the viewport hold, with a
    /// blank cell for one. A wide character is where its first column is.
    pub fn count_characters(&self, row: u16, columns: Range<u16>) -> usize {
        let row = self.scrollbar().offset as u32 + u32::from(row);
        columns
            .filter(|column| {
                let mut cell: ffi::GhosttyCell = 0;
                let reference = self.screen_ref(row, *column);
                // SAFETY: the reference is current: the terminal is borrowed.
                expect(unsafe { ffi::ghostty_grid_ref_cell(&reference, &mut cell) });
                matches!(CellWidth::of(cell), CellWidth::Narrow | CellWidth::Wide)
            })
            .count()
    }

    fn read_line_cell(&self, screen_row: u32, column: u16, top: u64, line: &mut Line) {
        let reference = self.screen_ref(screen_row, column);
        let mut cell: ffi::GhosttyCell = 0;
        // SAFETY: the reference is current: the terminal is borrowed.
        expect(unsafe { ffi::ghostty_grid_ref_cell(&reference, &mut cell) });
        let width = CellWidth::of(cell);
        if matches!(width, CellWidth::SpacerTail | CellWidth::SpacerHead) {
            return;
        }
        push_text(&reference, &mut line.text);
        let mut linked = false;
        read_cell(cell, CellData::HAS_HYPERLINK, &mut linked);
        let hyperlink = linked.then(|| {
            let uri = uri(&reference);
            // Usually the same link as the cell before.
            let known = line.hyperlinks.iter().rposition(|known| *known == uri);
            known.unwrap_or_else(|| {
                line.hyperlinks.push(uri);
                line.hyperlinks.len() - 1
            })
        });
        line.cells.push(LineCell {
            row: i64::from(screen_row) - top as i64,
            column,
            width,
            text_end: line.text.len(),
            hyperlink,
        });
    }

    /// `row` counts from the top of the scrollback and must exist.
    pub(crate) fn screen_ref(&self, row: u32, column: u16) -> ffi::GhosttyGridRef {
        let point = ffi::GhosttyPoint {
            tag: ffi::GHOSTTY_POINT_TAG_SCREEN,
            value: ffi::GhosttyPointValue {
                coordinate: ffi::GhosttyPointCoordinate { x: column, y: row },
            },
        };
        let mut reference = ffi::GhosttyGridRef::default();
        // SAFETY: the terminal is live.
        expect(unsafe { ffi::ghostty_terminal_grid_ref(self.raw(), point, &mut reference) });
        reference
    }

    fn row_flag(&self, row: u32, flag: GridRowData<bool>) -> bool {
        let reference = self.screen_ref(row, 0);
        let mut raw: ffi::GhosttyRow = 0;
        // SAFETY: the reference is current: the terminal is borrowed.
        expect(unsafe { ffi::ghostty_grid_ref_row(&reference, &mut raw) });
        let mut set = false;
        // SAFETY: the selector fixes the type.
        expect(unsafe { ffi::ghostty_row_get(raw, flag.raw(), ptr::from_mut(&mut set).cast()) });
        set
    }
}

/// Appends a cell's grapheme cluster, or a space for a blank one.
fn push_text(reference: &ffi::GhosttyGridRef, text: &mut String) {
    let mut short = [0; 8];
    let mut length = 0;
    // SAFETY: the reference is current, and the buffer as long as it says.
    let result = unsafe {
        ffi::ghostty_grid_ref_graphemes(reference, short.as_mut_ptr(), short.len(), &mut length)
    };
    let mut long = Vec::new();
    let cluster = if result == ffi::GHOSTTY_OUT_OF_SPACE {
        long.resize(length, 0);
        // SAFETY: as above.
        expect(unsafe {
            ffi::ghostty_grid_ref_graphemes(reference, long.as_mut_ptr(), long.len(), &mut length)
        });
        &long[..length]
    } else {
        expect(result);
        &short[..length]
    };
    let start = text.len();
    text.extend(
        cluster
            .iter()
            .filter_map(|codepoint| char::from_u32(*codepoint)),
    );
    let is_tile = text[start..].starts_with(tiles::is_tile);
    if is_tile {
        text.truncate(start);
    }
    if text.len() == start {
        text.push(' ');
    }
}

fn uri(reference: &ffi::GhosttyGridRef) -> String {
    let uri = encode(|buffer, len, written| {
        // SAFETY: the reference is current, and the buffer as long as it says.
        unsafe { ffi::ghostty_grid_ref_hyperlink_uri(reference, buffer, len, written) }
    });
    String::from_utf8_lossy(&uri.expect("reading a hyperlink")).into_owned()
}
