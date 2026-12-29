//! Finding text on the screen and in the scrollback. Ghostty keeps the query and
//! its matches; the painter highlights [`SearchResults::viewport`].

use std::ptr;

use crate::error::{check, expect, present, Error};
use crate::ffi;
use crate::selectors::{SearchData, SearchOption};
use crate::terminal::Terminal;

/// The part of one match on one viewport row, both ends included. A cell is in
/// the span when its first column is: a wide character may end a span on either
/// of its columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchSpan {
    pub row: u16,
    pub start_column: u16,
    pub end_column: u16,
    /// Part of the match that navigation is on.
    pub selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub total: usize,
    /// Counts from the newest match: zero is the lowest on screen.
    pub selected: Option<usize>,
    /// What to highlight in the viewport.
    pub viewport: Vec<MatchSpan>,
}

/// Which way [`Search::find`] moves from the text that is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Up, to the match before it.
    Older,
    /// Down, to the match after it.
    Newer,
}

/// A match's ends as (row, column) from the top of the scrollback.
type ScreenRange = ((u32, u16), (u32, u16));

pub(crate) struct SearchHandle(ffi::GhosttySearch);

impl SearchHandle {
    pub(crate) fn empty() -> SearchHandle {
        SearchHandle(ptr::null_mut())
    }

    pub(crate) fn new(terminal: ffi::GhosttyTerminal) -> Result<SearchHandle, Error> {
        let mut search = SearchHandle::empty();
        // SAFETY: the terminal is live and not shared yet.
        check(unsafe { ffi::ghostty_search_new(ptr::null(), &mut search.0, terminal) })?;
        Ok(search)
    }
}

impl Drop for SearchHandle {
    fn drop(&mut self) {
        // SAFETY: owned here. NULL is a no-op, and the library detaches a
        // search whose terminal was freed first.
        unsafe { ffi::ghostty_search_free(self.0) };
    }
}

/// Matching ignores the case of ASCII letters only. Results catch up with output
/// written since the last call, which reads all new scrollback before returning.
pub struct Search<'a> {
    pub(crate) terminal: &'a mut Terminal,
}

impl Search<'_> {
    /// Searches for new text. An empty query clears the search.
    pub fn set_query(&mut self, query: &str) -> Result<(), Error> {
        let needle = ffi::GhosttyString {
            ptr: query.as_ptr(),
            len: query.len(),
        };
        self.set(SearchOption::NEEDLE, &needle)
    }

    /// Searches for `query` and selects one match, the way selecting its text
    /// would, or nothing if there is none. It is scrolled to the middle of the
    /// viewport if it is out of view.
    ///
    /// `direction` picks the match next to the selected text, wrapping around.
    /// Without one, which is how a query being typed searches, that is the match
    /// the selected text grows into, or else the nearest one above it. With no
    /// text selected the search starts from the newest output.
    pub fn find(&mut self, query: &str, direction: Option<Direction>) -> Result<(), Error> {
        let selected = self.terminal.selected();
        let from = selected.and_then(|selection| self.screen_range(&selection));
        self.set_query(query)?;
        // SAFETY: the terminal is exclusively borrowed.
        check(unsafe { ffi::ghostty_search_run(self.handle()) })?;
        let matches: Vec<ScreenRange> = self
            .selections(SearchData::MATCHES)
            .iter()
            .filter_map(|found| self.screen_range(found))
            .collect();
        let Some(index) = target(&matches, from, direction) else {
            self.terminal.select(None);
            return Ok(());
        };

        self.set(
            SearchOption::SELECT_SCROLL,
            &ffi::GHOSTTY_SEARCH_SCROLL_NONE,
        )?;
        let mut at = 0;
        let at = self.read(SearchData::SELECTED_INDEX, &mut at).then_some(at);
        match at {
            Some(at) if index < at => (index..at).for_each(|_| self.select_newer()),
            Some(at) => (at..index).for_each(|_| self.select_older()),
            None => (0..=index).for_each(|_| self.select_older()),
        }
        self.set(
            SearchOption::SELECT_SCROLL,
            &ffi::GHOSTTY_SEARCH_SCROLL_IF_NEEDED,
        )?;

        let mut found = ffi::GhosttySelection::default();
        if self.read(SearchData::SELECTED_MATCH, &mut found) {
            self.terminal.select(Some(&found));
        }
        let ((row, _), _) = matches[index];
        let scrollbar = self.terminal.scrollbar();
        let in_view = scrollbar.offset..scrollbar.offset + scrollbar.visible;
        if !in_view.contains(&u64::from(row)) {
            let top = u64::from(row).saturating_sub(scrollbar.visible / 2);
            self.terminal.scroll_to(top);
        }
        Ok(())
    }

    /// Every row that part of a match is on, once each, from the top of the
    /// scrollback.
    pub fn rows(&mut self) -> Vec<u32> {
        // SAFETY: the terminal is exclusively borrowed.
        expect(unsafe { ffi::ghostty_search_run(self.handle()) });
        let mut rows: Vec<u32> = self
            .selections(SearchData::MATCHES)
            .iter()
            .filter_map(|found| self.screen_range(found))
            .flat_map(|((first, _), (last, _))| first..=last)
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    /// Selects the next match up, wrapping around, and scrolls it into view.
    pub fn select_older(&mut self) {
        // SAFETY: the terminal is exclusively borrowed.
        present(unsafe { ffi::ghostty_search_select_next(self.handle()) });
    }

    /// Selects the next match down, wrapping around, and scrolls it into view.
    pub fn select_newer(&mut self) {
        // SAFETY: the terminal is exclusively borrowed.
        present(unsafe { ffi::ghostty_search_select_prev(self.handle()) });
    }

    pub fn results(&mut self) -> SearchResults {
        // SAFETY: the terminal is exclusively borrowed.
        expect(unsafe { ffi::ghostty_search_run(self.handle()) });
        let mut total = 0;
        self.read(SearchData::TOTAL_MATCHES, &mut total);
        let mut index = 0;
        let selected = self
            .read(SearchData::SELECTED_INDEX, &mut index)
            .then_some(index);
        SearchResults {
            total,
            selected,
            viewport: self.viewport_spans(),
        }
    }

    fn viewport_spans(&self) -> Vec<MatchSpan> {
        let matches = self.selections(SearchData::VIEWPORT_MATCHES);
        let mut selected = ffi::GhosttySelection::default();
        let selected = self
            .read(SearchData::SELECTED_MATCH, &mut selected)
            .then(|| self.screen_range(&selected))
            .flatten();

        let scrollbar = self.terminal.scrollbar();
        let top = scrollbar.offset;
        let bottom = top + scrollbar.visible;
        let last_column = self.terminal.cols() - 1;
        let mut spans = Vec::new();
        // Matches come a page at a time, so some lie outside the viewport.
        for range in matches.iter().filter_map(|found| self.screen_range(found)) {
            let ((start_row, start_column), (end_row, end_column)) = range;
            let (start_row, end_row) = (u64::from(start_row), u64::from(end_row));
            for row in start_row.max(top)..bottom.min(end_row + 1) {
                spans.push(MatchSpan {
                    row: (row - top) as u16,
                    start_column: if row == start_row { start_column } else { 0 },
                    end_column: if row == end_row {
                        end_column
                    } else {
                        last_column
                    },
                    selected: selected == Some(range),
                });
            }
        }
        spans
    }

    fn selections(
        &self,
        list: SearchData<ffi::GhosttySelectionBuffer>,
    ) -> Vec<ffi::GhosttySelection> {
        let mut buffer = ffi::GhosttySelectionBuffer {
            ptr: ptr::null_mut(),
            cap: 0,
            len: 0,
        };
        // A NULL buffer asks for the number of matches.
        let result = self.get(list, &mut buffer);
        if result != ffi::GHOSTTY_OUT_OF_SPACE {
            expect(result);
            return Vec::new();
        }
        let mut matches = vec![ffi::GhosttySelection::default(); buffer.len];
        buffer.ptr = matches.as_mut_ptr();
        buffer.cap = matches.len();
        self.read(list, &mut buffer);
        matches.truncate(buffer.len);
        matches
    }

    /// `selection` must have been read since the terminal last changed.
    fn screen_range(&self, selection: &ffi::GhosttySelection) -> Option<ScreenRange> {
        let point = |reference: &ffi::GhosttyGridRef| {
            let mut point = ffi::GhosttyPointCoordinate::default();
            // SAFETY: the reference is current, as the caller vouches.
            present(unsafe {
                ffi::ghostty_terminal_point_from_grid_ref(
                    self.terminal.raw(),
                    reference,
                    ffi::GHOSTTY_POINT_TAG_SCREEN,
                    &mut point,
                )
            })
            .then_some((point.y, point.x))
        };
        let start = point(&selection.start)?;
        let end = point(&selection.end)?;
        Some((start.min(end), start.max(end)))
    }

    fn handle(&self) -> ffi::GhosttySearch {
        self.terminal.search.0
    }

    fn set<T>(&mut self, option: SearchOption<T>, value: &T) -> Result<(), Error> {
        let value = ptr::from_ref(value).cast();
        // SAFETY: the selector fixes `T`, and the library copies what it holds.
        check(unsafe { ffi::ghostty_search_set(self.handle(), option.raw(), value) })
    }

    /// Returns false when there is no value.
    fn read<T>(&self, data: SearchData<T>, out: &mut T) -> bool {
        present(self.get(data, out))
    }

    fn get<T>(&self, data: SearchData<T>, out: &mut T) -> ffi::GhosttyResult {
        let out = ptr::from_mut(out).cast();
        // SAFETY: the selector fixes `T`.
        unsafe { ffi::ghostty_search_get(self.handle(), data.raw(), out) }
    }
}

/// Which of `matches`, newest first, to select. `from` is the text that is
/// selected now.
fn target(
    matches: &[ScreenRange],
    from: Option<ScreenRange>,
    direction: Option<Direction>,
) -> Option<usize> {
    let oldest = matches.len().checked_sub(1)?;
    let Some((start, end)) = from else {
        return Some(match direction {
            Some(Direction::Newer) => oldest,
            Some(Direction::Older) | None => 0,
        });
    };
    let near = match direction {
        Some(Direction::Newer) => {
            return Some(
                matches
                    .iter()
                    .rposition(|(first, _)| *first > end)
                    .unwrap_or(oldest),
            );
        }
        Some(Direction::Older) => matches.iter().position(|(_, last)| *last < start),
        None => matches
            .iter()
            .rposition(|(first, _)| first.0 == start.0 && first.1 >= start.1)
            .or_else(|| matches.iter().position(|(_, last)| *last <= end)),
    };
    Some(near.unwrap_or(0))
}
