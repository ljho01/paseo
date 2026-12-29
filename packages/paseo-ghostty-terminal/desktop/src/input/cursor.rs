//! The arrow keys that bring a program's cursor to a cell that was clicked, for
//! programs that do not track the mouse.

use paseo_ghostty_vt::Terminal;

/// How often to press which arrow, in order.
type Presses = Vec<(&'static str, usize)>;

/// `to` is a row and a column. A shell edits one line, so on the normal screen
/// the cursor only goes left and right, through the rows in between. A program
/// that took the whole screen gets the rows first.
///
/// Characters are counted, not cells: an arrow key moves over a wide one whole.
pub fn arrows_to(terminal: &Terminal, to: (u16, u16)) -> Presses {
    let from = terminal.cursor_cell();
    if !terminal.input_modes().alternate_screen {
        return vec![sideways(terminal, from, to)];
    }

    // Up and down go by lines, however many rows they wrap over.
    let first_row = |row: u16| {
        let line = terminal.line(row);
        let first = line.cells.first().map_or(i64::from(row), |cell| cell.row);
        first.clamp(0, i64::from(row)) as u16
    };
    let (start, end) = (first_row(from.0), first_row(to.0));
    if start == end {
        return vec![sideways(terminal, from, to)];
    }
    let lines = (start.min(end)..start.max(end))
        .filter(|row| first_row(*row) == *row)
        .count();
    let arrow = if start > end { "up" } else { "down" };
    vec![
        sideways(terminal, from, (start, from.1)),
        (arrow, lines),
        sideways(terminal, (end, from.1), to),
    ]
}

fn sideways(terminal: &Terminal, from: (u16, u16), to: (u16, u16)) -> (&'static str, usize) {
    let (first, last) = (from.min(to), from.max(to));
    let count = (first.0..=last.0)
        .map(|row| {
            let start = if row == first.0 { first.1 } else { 0 };
            let end = if row == last.0 {
                last.1
            } else {
                terminal.cols()
            };
            terminal.count_characters(row, start..end)
        })
        .sum();
    (if from > to { "left" } else { "right" }, count)
}

#[cfg(test)]
mod tests {
    use paseo_ghostty_vt::TerminalOptions;

    use super::*;
    use crate::session::tests::options;

    fn arrows(output: &str, to: (u16, u16)) -> Presses {
        let size = TerminalOptions {
            cols: 10,
            ..options()
        };
        let mut terminal = Terminal::new(size).unwrap();
        terminal.write(output.as_bytes());
        let mut presses = arrows_to(&terminal, to);
        presses.retain(|(_, count)| *count > 0);
        presses
    }

    #[test]
    fn a_shell_cursor_goes_along_its_line() {
        assert_eq!(arrows("$ hello", (0, 3)), [("left", 4)]);
        assert_eq!(arrows("$ hello\x1b[4D", (0, 6)), [("right", 3)]);
        // Six columns, three characters.
        assert_eq!(arrows("$ 한국어", (0, 2)), [("left", 3)]);
        // The command wrapped onto a second row.
        assert_eq!(arrows("$ hello world!!", (0, 4)), [("left", 11)]);
        assert_eq!(arrows("$ hello", (0, 7)), []);
    }

    #[test]
    fn an_editor_cursor_goes_by_line_and_then_column() {
        let editor = "\x1b[?1049h\x1b[Hone\r\ntwo\r\nlong long line\r\nend";
        assert_eq!(arrows(editor, (0, 1)), [("up", 3), ("left", 2)]);
        assert_eq!(arrows(editor, (3, 2)), [("up", 1), ("right", 9)]);
        assert_eq!(arrows(editor, (4, 1)), [("left", 2)]);
    }
}
