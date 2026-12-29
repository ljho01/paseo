//! The links in the line of output under the pointer. Hyperlinks (OSC 8) are
//! found here. JS finds the others in the line's text, since only the app knows
//! which words are its files.

use std::ops::Range;

use paseo_ghostty_vt::{CellWidth, Line};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// The address of a hyperlink.
    Uri(String),
    /// One that JS found: the line it was asked about and which of its links.
    Found { line: i32, index: i32 },
}

/// A link, and the cells it is on: each a row from the top of the viewport,
/// which may be outside it, and columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub target: LinkTarget,
    pub cells: Vec<(i64, Range<u16>)>,
}

#[derive(Default)]
pub struct Hover {
    /// The viewport row and column under the pointer.
    at: Option<(u16, u16)>,
    line: Line,
    /// The number of the question to JS about the line's text.
    asked: i32,
    /// Whether the question is still to be put.
    unasked: bool,
    /// Its answer, as UTF-16 offsets into the line's text.
    found: Vec<Range<usize>>,
    /// Those of the line, none over another.
    links: Vec<Link>,
}

impl Hover {
    pub fn at(&self) -> Option<(u16, u16)> {
        self.at
    }

    /// How many texts the pointer has been on.
    pub fn texts(&self) -> i32 {
        self.asked
    }

    /// The pointer is at `at`, on `line`.
    pub fn follow(&mut self, at: (u16, u16), line: Line) {
        self.at = Some(at);
        if line == self.line {
            return;
        }
        if line.text != self.line.text {
            self.found.clear();
            self.asked = self.asked.wrapping_add(1);
            self.unasked = !line.text.is_empty();
        }
        self.line = line;
        self.place();
    }

    /// A text to look for links in, and the number to give with [`Self::answer`].
    /// `None` once it has been taken, and while there is nothing to ask.
    pub fn question(&mut self) -> Option<(i32, &str)> {
        let asks = self.at.is_some() && std::mem::take(&mut self.unasked);
        asks.then_some((self.asked, self.line.text.as_str()))
    }

    /// The pointer is not over the terminal.
    pub fn leave(&mut self) {
        self.at = None;
    }

    /// Takes the links JS found in the text it was given as `line`. A late
    /// answer about an earlier line changes nothing.
    pub fn answer(&mut self, line: i32, starts: &[i32], ends: &[i32]) {
        if line != self.asked {
            return;
        }
        let offset = |offset: &i32| usize::try_from(*offset).unwrap_or(0);
        self.found = starts
            .iter()
            .zip(ends)
            .map(|(start, end)| offset(start)..offset(end))
            .collect();
        self.place();
    }

    /// The link under the pointer.
    pub fn link(&self) -> Option<&Link> {
        let (row, column) = self.at?;
        self.links.iter().find(|link| {
            link.cells
                .iter()
                .any(|(on, columns)| *on == i64::from(row) && columns.contains(&column))
        })
    }

    fn place(&mut self) {
        let mut taken = vec![false; self.line.cells.len()];
        self.links.clear();
        for (cells, uri) in hyperlinks(&self.line) {
            taken[cells.clone()].fill(true);
            if leads_to_a_site(uri) {
                self.links.push(Link {
                    target: LinkTarget::Uri(uri.to_string()),
                    cells: spans(&self.line, cells),
                });
            }
        }
        for (found, index) in self.found.iter().zip(0..) {
            let cells = cells_of(&self.line, found);
            // The more certain link wins.
            if cells.is_empty() || taken[cells.clone()].contains(&true) {
                continue;
            }
            taken[cells.clone()].fill(true);
            self.links.push(Link {
                target: LinkTarget::Found {
                    line: self.asked,
                    index,
                },
                cells: spans(&self.line, cells),
            });
        }
    }
}

/// The runs of cells that are one hyperlink, a row at a time.
fn hyperlinks(line: &Line) -> impl Iterator<Item = (Range<usize>, &str)> {
    let mut start = 0;
    line.cells
        .chunk_by(|a, b| (a.row, a.hyperlink) == (b.row, b.hyperlink))
        .filter_map(move |run| {
            let cells = start..start + run.len();
            start = cells.end;
            Some((cells, line.hyperlinks[run[0].hyperlink?].as_str()))
        })
}

/// A program can name any address, so only a web page is opened.
fn leads_to_a_site(uri: &str) -> bool {
    uri.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

/// The cells that hold any of `text`, which is in UTF-16 units.
fn cells_of(line: &Line, text: &Range<usize>) -> Range<usize> {
    let mut byte = 0;
    let mut unit = 0;
    let mut first = None;
    let mut last = 0;
    for (index, cell) in line.cells.iter().enumerate() {
        let start = unit;
        unit += line.text[byte..cell.text_end].encode_utf16().count();
        byte = cell.text_end;
        if start < text.end && unit > text.start {
            first.get_or_insert(index);
            last = index + 1;
        }
    }
    first.unwrap_or(last)..last
}

/// A run of cells as the columns of each row it is on.
fn spans(line: &Line, cells: Range<usize>) -> Vec<(i64, Range<u16>)> {
    line.cells[cells]
        .chunk_by(|a, b| a.row == b.row)
        .map(|row| {
            let last = row[row.len() - 1];
            let width = if last.width == CellWidth::Wide { 2 } else { 1 };
            (row[0].row, row[0].column..last.column + width)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use paseo_ghostty_vt::{Terminal, TerminalOptions};

    use super::*;
    use crate::session::tests::options;

    fn terminal(cols: u16, output: &str) -> Terminal {
        let size = TerminalOptions { cols, ..options() };
        let mut terminal = Terminal::new(size).unwrap();
        terminal.write(output.as_bytes());
        terminal
    }

    /// Moves the pointer. Returns the question that it raises.
    fn follow(hover: &mut Hover, at: (u16, u16), terminal: &Terminal) -> Option<(i32, String)> {
        hover.follow(at, terminal.line(at.0));
        let (line, text) = hover.question()?;
        Some((line, text.to_string()))
    }

    fn uri(hover: &Hover) -> Option<&str> {
        match &hover.link()?.target {
            LinkTarget::Uri(uri) => Some(uri),
            LinkTarget::Found { .. } => None,
        }
    }

    #[test]
    fn a_hyperlink_is_found_a_row_at_a_time() {
        let terminal = terminal(
            6,
            "ab\x1b]8;;https://a.test\x1b\\cdefgh\x1b]8;;file:///x\x1b\\ij\x1b]8;;\x1b\\",
        );
        let mut hover = Hover::default();

        assert_eq!(
            follow(&mut hover, (0, 1), &terminal),
            Some((1, "abcdefghij".to_string()))
        );
        assert_eq!(hover.link(), None);
        follow(&mut hover, (0, 2), &terminal);
        assert_eq!(uri(&hover), Some("https://a.test"));
        assert_eq!(hover.link().unwrap().cells, [(0, 2..6)]);
        follow(&mut hover, (1, 0), &terminal);
        assert_eq!(hover.link().unwrap().cells, [(1, 0..2)]);
        // Only a web page is offered.
        follow(&mut hover, (1, 2), &terminal);
        assert_eq!(hover.link(), None);

        follow(&mut hover, (0, 2), &terminal);
        hover.leave();
        assert_eq!(hover.link(), None);
    }

    #[test]
    fn a_found_link_is_placed_by_its_text() {
        let terminal = terminal(8, "🚀한 a/b.rs:1");
        let mut hover = Hover::default();
        let (line, text) = follow(&mut hover, (0, 6), &terminal).unwrap();
        assert_eq!(text, "🚀한 a/b.rs:1");
        assert_eq!(hover.link(), None);

        // The rocket is two units, and both it and the syllable two columns.
        hover.answer(line, &[4], &[12]);
        let link = hover.link().unwrap();
        assert_eq!(link.target, LinkTarget::Found { line, index: 0 });
        assert_eq!(link.cells, [(0, 5..8), (1, 0..5)]);
    }

    #[test]
    fn an_answer_lasts_as_long_as_the_text() {
        let mut terminal = terminal(20, "one two");
        let mut hover = Hover::default();
        let (line, _) = follow(&mut hover, (0, 0), &terminal).unwrap();
        hover.answer(line, &[0], &[3]);

        // The line moved down.
        terminal.write(b"\x1b[H\x1b[L");
        assert_eq!(follow(&mut hover, (1, 0), &terminal), None);
        assert_eq!(hover.link().unwrap().cells, [(1, 0..3)]);

        terminal.write(b"\x1b[2;1Hsix");
        let (later, _) = follow(&mut hover, (1, 0), &terminal).unwrap();
        assert_eq!(hover.link(), None);
        hover.answer(line, &[0], &[3]);
        assert_eq!(hover.link(), None);
        hover.answer(later, &[0], &[3]);
        assert!(hover.link().is_some());
    }

    #[test]
    fn a_hyperlink_wins_over_what_is_found_in_its_text() {
        let terminal = terminal(20, "\x1b]8;;https://a.test\x1b\\a.rs\x1b]8;;\x1b\\ b.rs");
        let mut hover = Hover::default();
        let (line, _) = follow(&mut hover, (0, 0), &terminal).unwrap();
        hover.answer(line, &[0, 5, 5], &[4, 9, 7]);

        assert_eq!(uri(&hover), Some("https://a.test"));
        follow(&mut hover, (0, 5), &terminal);
        let target = &hover.link().unwrap().target;
        assert_eq!(*target, LinkTarget::Found { line, index: 1 });
    }
}
