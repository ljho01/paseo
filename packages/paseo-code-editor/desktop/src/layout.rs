//! Cuts a line into rows, and those into pieces that are shaped by themselves:
//! text shaped as one piece would make a very long line slow to show.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use gpui::{px, ShapedLine, SharedString};
use icu_segmenter::LineSegmenter;
use react_native_gpui::host_component::browser_width;

use crate::rope::{units, Line, Run};
use crate::text::{cells, closest_byte, Cell, Face};

const PIECE: usize = 256;

pub struct LineLayout {
    /// At least one.
    pub rows: Vec<Row>,
    /// How far the text of the longest row reaches.
    pub width: f32,
}

pub struct Row {
    /// The units of the line that it holds.
    pub units: Range<usize>,
    pub width: f32,
    pieces: Vec<Piece>,
}

struct Piece {
    units: Range<usize>,
    bytes: Range<usize>,
    x: f32,
    width: f32,
    kind: Kind,
    painted: Option<Painted>,
    /// Its characters, if some of them run from right to left.
    cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tab,
    /// ASCII in a font with fixed columns, which needs no shaping to be measured.
    Columns,
    Shaped,
}

/// A piece shaped in colors, which `runs` and `palette` stand for.
struct Painted {
    line: ShapedLine,
    /// The parts of `line` in one style each, and where they start.
    spans: Vec<(ShapedLine, f32)>,
    runs: Arc<[Run]>,
    palette: u64,
}

/// Part of a line without a tab, or a tab.
struct Segment {
    units: Range<usize>,
    bytes: Range<usize>,
    kind: Kind,
}

fn segments(line: &Line, range: Range<usize>, face: &Face) -> Vec<Segment> {
    let text = &line.text;
    let fixed = |text: &str| {
        face.column.is_some() && text.bytes().all(|byte| (b' '..=b'~').contains(&byte))
    };
    let mut segments = Vec::new();
    let mut unit = range.start;
    let (mut start, end) = (line.byte(range.start), line.byte(range.end));
    while start < end {
        let rest = &text[start..end];
        if rest.starts_with('\t') {
            segments.push(Segment {
                units: unit..unit + 1,
                bytes: start..start + 1,
                kind: Kind::Tab,
            });
            (unit, start) = (unit + 1, start + 1);
            continue;
        }
        let length = piece_end(rest);
        let piece = &rest[..length];
        let count = units(piece);
        segments.push(Segment {
            units: unit..unit + count,
            bytes: start..start + length,
            kind: if fixed(piece) {
                Kind::Columns
            } else {
                Kind::Shaped
            },
        });
        (unit, start) = (unit + count, start + length);
    }
    segments
}

/// Where the piece that `text` starts with ends: at a tab, or after about
/// [`PIECE`] characters. Then it ends before a plain one, which joins nothing.
fn piece_end(text: &str) -> usize {
    for (count, (byte, character)) in text.char_indices().enumerate() {
        let full = count >= PIECE && (character.is_ascii() || count >= 2 * PIECE);
        if character == '\t' || full {
            return byte;
        }
    }
    text.len()
}

/// How wide a tab at `x` is: up to the next stop, unless that is so near that
/// the tab would not be seen.
fn tab_width(x: f32, space: f32, tab_size: usize) -> f32 {
    let stop = space * tab_size as f32;
    let distance = stop - x % stop;
    if distance < space / 2. {
        distance + stop
    } else {
        distance
    }
}

/// `wrap` is the width that the rows have to fit in.
pub fn layout(line: &Line, face: &mut Face, tab_size: usize, wrap: Option<f32>) -> LineLayout {
    let rows = match wrap {
        Some(width) => break_rows(line, face, tab_size, width, true),
        None => vec![0..line.units],
    };
    let rows: Vec<Row> = rows
        .into_iter()
        .map(|units| lay_out_row(line, units, face, tab_size))
        .collect();
    let width = rows.iter().map(|row| row.width).fold(0., f32::max);
    LineLayout { rows, width }
}

/// How many rows a line wraps to. Unlike [`layout`] it shapes no text.
pub fn count_rows(line: &Line, face: &mut Face, tab_size: usize, width: f32) -> usize {
    if let Some(column) = face.column {
        let fits = line.units as f32 * column <= width;
        if fits && line.text.len() == line.units && !line.text.contains('\t') {
            return 1;
        }
    }
    break_rows(line, face, tab_size, width, false).len()
}

fn lay_out_row(line: &Line, range: Range<usize>, face: &mut Face, tab_size: usize) -> Row {
    let mut x = 0.;
    let pieces: Vec<Piece> = segments(line, range.clone(), face)
        .into_iter()
        .map(|segment| {
            let mut painted = None;
            let mut places = Vec::new();
            let width = match segment.kind {
                Kind::Tab => tab_width(x, face.space, tab_size),
                Kind::Columns => segment.units.len() as f32 * face.space,
                Kind::Shaped => {
                    let text = &line.text[segment.bytes.clone()];
                    let shaped = face.shape_plain(text.to_string(), 0);
                    let width = f32::from(shaped.width());
                    places = cells(&shaped, text);
                    painted = Some(Painted {
                        line: shaped,
                        spans: Vec::new(),
                        runs: Arc::from([]),
                        // No palette has this number, so the piece is not yet
                        // one to paint.
                        palette: 0,
                    });
                    width
                }
            };
            let piece = Piece {
                units: segment.units,
                bytes: segment.bytes,
                x,
                width,
                kind: segment.kind,
                painted,
                cells: places,
            };
            x += width;
            piece
        })
        .collect();
    Row {
        units: range,
        width: x,
        pieces,
    }
}

/// Where a line of text may break, by byte. Chromium asks Unicode's rules only
/// about characters outside ASCII, and has a table for the others.
fn line_breaks(text: &str) -> impl Iterator<Item = usize> + '_ {
    let brackets = quotes_as_brackets(text);
    let mut unicode = LineSegmenter::new_for_non_complex_scripts(Default::default())
        .segment_str(&brackets)
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    let (mut before, mut left) = (None, None);
    text.char_indices().filter_map(move |(at, right)| {
        let known = (before, left);
        (before, left) = (left, Some(right));
        let (before, Some(left)) = known else {
            return None;
        };
        while unicode.peek().is_some_and(|&next| next < at) {
            unicode.next();
        }
        let breaks = if matches!(left, ' ' | '\t') {
            true
        } else if left.is_ascii() && right.is_ascii() {
            breaks_ascii(before, left, right)
        } else {
            unicode.peek() == Some(&at)
        };
        breaks.then_some(at)
    })
}

/// The text with the quotes that stand between East Asian characters as brackets
/// of the same length. Since version 16 Unicode has text break outside of those,
/// which the segmenter does not know.
fn quotes_as_brackets(text: &str) -> Cow<'_, str> {
    if !text.contains(['“', '”', '‘', '’']) {
        return Cow::Borrowed(text);
    }
    let mut characters = text.chars().peekable();
    let mut before = None;
    let mut brackets = String::with_capacity(text.len());
    while let Some(character) = characters.next() {
        let between =
            before.is_some_and(is_wide) && characters.peek().copied().is_some_and(is_wide);
        brackets.push(match character {
            '“' | '‘' if between => '「',
            '”' | '’' if between => '」',
            _ => character,
        });
        before = Some(character);
    }
    Cow::Owned(brackets)
}

fn is_wide(character: char) -> bool {
    matches!(
        u32::from(character),
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0xA4CF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFFEF
            | 0x20000..=0x3FFFD
    )
}

/// Whether text may break between `left` and `right`. Fewer places than with
/// Unicode's rules, which would break a path after any slash.
fn breaks_ascii(before: Option<char>, left: char, right: char) -> bool {
    if !right.is_ascii_graphic() {
        return false;
    }
    let closes = matches!(
        right,
        '!' | ')' | ',' | '.' | '/' | ':' | ';' | '?' | ']' | '}'
    );
    match left {
        // A minus sign stays with its number.
        '-' if right.is_ascii_digit() => before.is_some_and(|c| c.is_ascii_alphanumeric()),
        '-' => !closes && right != '$',
        '?' => !closes && !matches!(right, '"' | '\''),
        '$' | '\'' | '(' | '/' | '<' | '@' | '[' | '^' | '_' | '`' | '{' => false,
        _ => !left.is_ascii_alphanumeric() && matches!(right, '(' | '<' | '[' | '{'),
    }
}

/// Breaks a line as `white-space: break-spaces` and `overflow-wrap: anywhere` do:
/// after any space, where text may break, and anywhere in a word too long for a
/// row.
fn break_rows(
    line: &Line,
    face: &mut Face,
    tab_size: usize,
    width: f32,
    exact: bool,
) -> Vec<Range<usize>> {
    let text: &str = &line.text;
    let mut breaks = line_breaks(text).peekable();
    let mut rows = Vec::new();
    // Where the row starts, and the last place it may break after that.
    let (mut start, mut allowed) = (0, None::<(usize, f32)>);
    let (mut unit, mut x) = (0, 0.);
    for segment in segments(line, 0..line.units, face) {
        let piece = &text[segment.bytes.clone()];
        let ends = (segment.kind == Kind::Shaped && exact).then(|| {
            let shaped = face.shape_plain(piece.to_string(), 0);
            let cells = cells(&shaped, piece);
            move |byte: usize| match cells.partition_point(|cell| cell.bytes.start < byte) {
                0 => f32::from(shaped.x_for_index(byte)),
                before => cells[..before]
                    .iter()
                    .map(|cell| cell.right - cell.left)
                    .sum(),
            }
        });
        for (byte, character) in piece.char_indices() {
            let at = segment.bytes.start + byte;
            while breaks.peek().is_some_and(|&next| next < at) {
                breaks.next();
            }
            if breaks.peek() == Some(&at) {
                allowed = Some((unit, x));
            }
            let advance = |x: f32, face: &mut Face| match (segment.kind, &ends) {
                (Kind::Tab, _) => tab_width(x, face.space, tab_size),
                (Kind::Columns, _) => face.space,
                (Kind::Shaped, Some(ends)) => ends(byte + character.len_utf8()) - ends(byte),
                (Kind::Shaped, None) => face.width(character),
            };
            let mut step = advance(x, face);
            // Lengths are kept in 64ths, so a hair too wide still fits.
            if x + step > width + 1. / 64. && unit > start {
                let (end, end_x) = allowed.filter(|&(at, _)| at > start).unwrap_or((unit, x));
                rows.push(start..end);
                start = end;
                x -= end_x;
                allowed = None;
                step = advance(x, face);
            }
            x += step;
            unit += character.len_utf16();
        }
    }
    rows.push(start..line.units);
    rows
}

impl LineLayout {
    /// The row that shows a unit. One where two rows meet is at the end of the
    /// first when `side` is negative.
    pub fn row_of(&self, unit: usize, side: i32) -> usize {
        let last = self.rows.len() - 1;
        let shows = |row: &Row| unit < row.units.end || (unit == row.units.end && side < 0);
        self.rows.iter().position(shows).unwrap_or(last)
    }
}

impl Row {
    /// From the start of the row to a unit. Where text from left to right meets such
    /// from right to left that is two places: at the unit before if `side` is negative.
    pub fn x(&self, line: &Line, unit: usize, side: i32) -> f32 {
        let holds = |end: usize, at: usize| at < end || (at == end && side < 0);
        let Some(piece) = self
            .pieces
            .iter()
            .find(|piece| holds(piece.units.end, unit))
            .or(self.pieces.last())
        else {
            return self.width;
        };
        if unit <= piece.units.start && piece.cells.is_empty() {
            return piece.x;
        }
        if unit == piece.units.end && piece.cells.is_empty() {
            return piece.x + piece.width;
        }
        let byte = line.byte(unit) - piece.bytes.start;
        let cell = piece.cells.iter().find(|cell| holds(cell.bytes.end, byte));
        if let Some(cell) = cell.or(piece.cells.last()) {
            return piece.x + cell.x(byte);
        }
        match (&piece.painted, piece.kind) {
            (_, Kind::Columns) => {
                let into = (unit - piece.units.start) as f32 / piece.units.len() as f32;
                piece.x + into * piece.width
            }
            (Some(painted), _) => piece.x + f32::from(painted.line.x_for_index(byte)),
            (None, _) => piece.x,
        }
    }

    /// The unit whose start or end is closest to `x`, and whether `x` is before it.
    pub fn unit_at(&self, line: &Line, x: f32) -> (usize, bool) {
        let piece = self.pieces.iter().find(|piece| x < piece.x + piece.width);
        if let Some(piece) = piece.or(self.pieces.last()) {
            let into = x - piece.x;
            let away = |cell: &Cell| (cell.left - into).max(into - cell.right).max(0.);
            let nearest = |a: &&Cell, b: &&Cell| away(a).total_cmp(&away(b));
            if let Some(cell) = piece.cells.iter().min_by(nearest) {
                let left = into < (cell.left + cell.right) / 2.;
                let at_end = left == cell.leftwards;
                let bytes = &cell.bytes;
                let byte = if at_end { bytes.end } else { bytes.start };
                let before = &line.text[piece.bytes.start..piece.bytes.start + byte];
                return (piece.units.start + units(before), at_end);
            }
        }
        if x <= 0. {
            return (self.units.start, false);
        }
        let Some(piece) = self.pieces.iter().find(|piece| x < piece.x + piece.width) else {
            return (self.units.end, true);
        };
        let into = x - piece.x;
        let unit = match (&piece.painted, piece.kind) {
            (_, Kind::Columns) => {
                let column = piece.width / piece.units.len() as f32;
                piece.units.start + (into / column).round() as usize
            }
            (Some(painted), Kind::Shaped) => {
                let byte = piece.bytes.start + closest_byte(&painted.line, px(into));
                piece.units.start + units(&line.text[piece.bytes.start..byte])
            }
            _ => piece.units.start + usize::from(into >= piece.width / 2.),
        };
        (unit, x < self.x(line, unit, 1))
    }

    /// The parts of the row that show some of its units, from left to right. There is more
    /// than one where text runs both ways.
    pub fn parts(&self, line: &Line, range: Range<usize>) -> Vec<Range<f32>> {
        let whole = self.x(line, range.start, 1)..self.x(line, range.end, -1);
        if self.pieces.iter().all(|piece| piece.cells.is_empty()) {
            return vec![whole];
        }
        let mut parts: Vec<Range<f32>> = Vec::new();
        for piece in &self.pieces {
            let (from, to) = (
                range.start.max(piece.units.start),
                range.end.min(piece.units.end),
            );
            if from >= to {
                continue;
            }
            if piece.cells.is_empty() {
                parts.push(self.x(line, from, 1)..self.x(line, to, -1));
                continue;
            }
            let (from, to) = (
                line.byte(from) - piece.bytes.start,
                line.byte(to) - piece.bytes.start,
            );
            for cell in &piece.cells {
                let (from, to) = (from.max(cell.bytes.start), to.min(cell.bytes.end));
                if from < to {
                    let (from, to) = (piece.x + cell.x(from), piece.x + cell.x(to));
                    parts.push(from.min(to)..from.max(to));
                }
            }
        }
        parts.sort_by(|a, b| a.start.total_cmp(&b.start));
        parts.dedup_by(|next, part| {
            let touches = next.start <= part.end + 0.01;
            if touches {
                part.end = part.end.max(next.end);
            }
            touches
        });
        if parts.is_empty() {
            parts.push(whole);
        }
        parts
    }

    /// Calls `paint` with every piece of text that shows between two points of
    /// the row, and where it starts.
    pub fn paint(
        &mut self,
        line: &Line,
        visible: Range<f32>,
        face: &mut Face,
        palette: &Palette,
        mut paint: impl FnMut(&ShapedLine, f32),
    ) {
        for piece in &mut self.pieces {
            let shows = piece.x < visible.end && piece.x + piece.width > visible.start;
            if !shows || piece.kind == Kind::Tab {
                continue;
            }
            let current = piece.painted.as_ref().is_some_and(|painted| {
                painted.palette == palette.id && *painted.runs == *line.runs
            });
            if !current {
                let text: SharedString = line.text[piece.bytes.clone()].to_string().into();
                let colors = colors(line, piece, palette);
                let shaped = face.shape(text, &colors);
                let before = self.units.start..piece.units.start;
                piece.painted = Some(Painted {
                    spans: spans(&shaped, &colors, rounded_up(line, before, face.space)),
                    line: shaped,
                    runs: line.runs.clone(),
                    palette: palette.id,
                });
            }
            for (span, x) in piece.painted.iter().flat_map(|painted| &painted.spans) {
                paint(span, piece.x + x);
            }
        }
    }
}

/// The color of each style. Style 0 is text without one.
#[derive(Clone, Debug, Default)]
pub struct Palette {
    /// Tells it from other palettes. Not 0.
    pub id: u64,
    pub colors: Vec<u32>,
}

impl Palette {
    pub fn color(&self, style: usize) -> u32 {
        let first = self.colors.first().copied().unwrap_or(0xff00_0000);
        self.colors.get(style).copied().unwrap_or(first)
    }
}

/// Splits a shaped piece where its style changes. Chromium rounds the width of each
/// span up, so every span of a line begins a little further on than its letters say.
/// `added` is what the pieces before this one add to that.
fn spans(line: &ShapedLine, colors: &[(usize, u32)], added: f32) -> Vec<(ShapedLine, f32)> {
    let (mut cursor, mut x, mut end) = (line.cursor(), added, 0);
    colors
        .iter()
        .map(|&(length, _)| {
            end += length;
            let span = cursor.take_until(end);
            let start = x;
            x += browser_width(f32::from(span.width()));
            (span, start)
        })
        .collect()
}

/// How much wider the spans that end in `units` of a row are for being rounded up, in
/// a font with columns as wide as `column`.
fn rounded_up(line: &Line, units: Range<usize>, column: f32) -> f32 {
    let (mut unit, mut added) = (0, 0.);
    for run in line.runs.iter() {
        let from = unit.max(units.start);
        unit += run.units;
        if unit > units.end {
            break;
        }
        if from < unit {
            let width = (unit - from) as f32 * column;
            added += browser_width(width) - width;
        }
    }
    added
}

/// How many bytes of the piece have which color. Neighbors can have the same one.
fn colors(line: &Line, piece: &Piece, palette: &Palette) -> Vec<(usize, u32)> {
    let ascii = line.text.len() == line.units;
    let mut colors: Vec<(usize, u32)> = Vec::new();
    let mut push = |length: usize, color: u32| {
        if length > 0 {
            colors.push((length, color));
        }
    };
    let (mut unit, mut byte) = (0, piece.bytes.start);
    for run in line.runs.iter() {
        let (from, to) = (
            unit.max(piece.units.start),
            (unit + run.units).min(piece.units.end),
        );
        unit += run.units;
        if from < to {
            let end = if ascii { to } else { line.byte(to) };
            push(end - byte.min(end), palette.color(run.style));
            byte = end.max(byte);
        }
        if unit >= piece.units.end {
            break;
        }
    }
    push(piece.bytes.end - byte, palette.color(0));
    colors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::cells_of;

    #[test]
    fn a_piece_starts_after_what_the_spans_before_it_were_rounded_up_by() {
        let line = Line {
            id: 1,
            text: "let x = 1".into(),
            units: 9,
            rows: 1,
            runs: Arc::from([2, 3, 4].map(|units| Run { units, style: 1 })),
        };
        // A column is 1/128 wider than a pixel, and spans are 1/64 or a multiple wide.
        let column = 1. + 1. / 128.;
        let half = 1. / 128.;
        let added = |units| rounded_up(&line, units, column);
        assert_eq!(added(0..0), 0.);
        assert_eq!(added(0..2), 0.);
        assert_eq!(added(0..5), half);
        // Only a span's end is rounded, and a row starts with a new span.
        assert_eq!(added(0..4), 0.);
        assert_eq!(added(1..5), 2. * half);
    }

    #[test]
    fn text_that_runs_both_ways_is_found_where_it_shows() {
        // It shows as "a 1 בא!", with every character 10 wide.
        let text = "a אב 1!";
        let glyphs = [0, 1, 7, 6, 4, 2, 8].iter().enumerate();
        let glyphs = glyphs.map(|(at, &byte)| (at as f32 * 10., byte)).collect();
        let line = Line {
            id: 1,
            text: text.into(),
            units: 7,
            rows: 1,
            runs: Arc::from([]),
        };
        let row = Row {
            units: 0..7,
            width: 70.,
            pieces: vec![Piece {
                units: 0..7,
                bytes: 0..text.len(),
                x: 0.,
                width: 70.,
                kind: Kind::Shaped,
                painted: None,
                cells: cells_of(glyphs, 70., text),
            }],
        };
        let after: Vec<f32> = (0..=7).map(|unit| row.x(&line, unit, 1)).collect();
        assert_eq!(after, [0., 10., 60., 50., 40., 20., 60., 70.]);
        let before: Vec<f32> = (0..=7).map(|unit| row.x(&line, unit, -1)).collect();
        assert_eq!(before, [0., 10., 20., 50., 40., 30., 30., 70.]);

        let ends = [-5., 3., 12., 22., 33., 48., 58., 62., 90.].map(|x| row.unit_at(&line, x));
        let expected = [
            (0, false),
            (0, false),
            (1, false),
            (5, false),
            (5, true),
            (3, false),
            (2, false),
            (6, false),
            (7, true),
        ];
        assert_eq!(ends, expected);

        assert_eq!(row.parts(&line, 0..7), [0. ..70.]);
        assert_eq!(row.parts(&line, 1..3), [10. ..20., 50. ..60.]);
        assert_eq!(row.parts(&line, 3..5), [30. ..50.]);
    }

    /// Each `|` is where Chromium breaks the text, given no width at all.
    #[test]
    fn text_breaks_where_chromium_breaks_it() {
        for expected in [
            "A1-|2 |x-|1 |-1 |1-|2 |(-1)",
            "https://paseo.sh/a/b?|c=d&e=f#g",
            "foo::bar-|>baz<T>|(x)|[0]|{y}",
            "긴 |한|국|어 |문|장|도, |줄|이 |바|뀌|고. |(괄|호) |\"따|옴|표\" |“둥|근” |끝…|말|—|줄",
            "日|本|語|の|テ|ス|ト、|句|読|点。|「か|ぎ|括|弧」|と|（丸|括|弧）|中|点",
            "中|文|测|试，|标|点。|“引|号”|《书|名》……|破|折|号|——|结|束！",
            "그|는|“둥|근”|은 |맞|‘다’|고 |“a”는 |말“b”c |끝”。 |말…”가",
            "🚀|👩‍💻|👨‍👩‍👧 |a|🚀|b |🇰🇷|🇯🇵 |👍🏽|x",
            "한|a|글|1|自|b|字 |a|한 |1|한",
            "é–|è|— |50% |$5 |€5 |5€ |5|円 |don’t |‘q’",
        ] {
            let text = expected.replace('|', "");
            let mut found = String::new();
            let mut from = 0;
            for at in line_breaks(&text) {
                found.push_str(&text[from..at]);
                found.push('|');
                from = at;
            }
            found.push_str(&text[from..]);
            assert_eq!(found, expected);
        }
    }
}
