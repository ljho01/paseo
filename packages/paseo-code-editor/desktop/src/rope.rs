//! The text, as lines in chunks. Offsets count UTF-16 units, with one for each
//! line break, as CodeMirror's do. Finding a place walks the chunks, which even
//! a file of a million lines has only some thousands of.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gpui::SharedString;

const CHUNK: usize = 128;

/// Names one text of one line. A line that is edited gets another.
pub type LineId = u64;

/// So many units in a style. What a line's runs leave out has the default one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub units: usize,
    pub style: usize,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub id: LineId,
    pub text: SharedString,
    pub units: usize,
    /// How many rows it wraps to.
    pub rows: usize,
    pub runs: Arc<[Run]>,
}

impl Line {
    fn new(text: &str) -> Line {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Line {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            units: units(text),
            text: SharedString::from(text.to_string()),
            rows: 1,
            runs: Arc::from([]),
        }
    }

    /// The byte at a unit. Inside a surrogate pair, the one after it.
    pub fn byte(&self, unit: usize) -> usize {
        if self.text.len() == self.units {
            return unit.min(self.units);
        }
        byte_at(&self.text, unit)
    }

    pub fn style_at(&self, unit: usize) -> usize {
        let mut end = 0;
        let covers = |run: &&Run| {
            end += run.units;
            unit < end
        };
        self.runs.iter().find(covers).map_or(0, |run| run.style)
    }
}

pub fn units(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.chars().map(char::len_utf16).sum()
    }
}

pub fn byte_at(text: &str, unit: usize) -> usize {
    let mut seen = 0;
    for (byte, character) in text.char_indices() {
        if seen >= unit {
            return byte;
        }
        seen += character.len_utf16();
    }
    text.len()
}

#[derive(Debug, Default)]
struct Chunk {
    lines: Vec<Line>,
    /// With one for the break after each line.
    units: usize,
    rows: usize,
}

impl Chunk {
    fn of(lines: Vec<Line>) -> Chunk {
        let mut chunk = Chunk {
            lines,
            ..Chunk::default()
        };
        chunk.count();
        chunk
    }

    fn count(&mut self) {
        self.units = self.lines.iter().map(|line| line.units + 1).sum();
        self.rows = self.lines.iter().map(|line| line.rows).sum();
    }
}

/// A line, and what comes before it.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub line: &'a Line,
    pub index: usize,
    pub start: usize,
    pub row: usize,
}

impl Place<'_> {
    pub fn end(&self) -> usize {
        self.start + self.line.units
    }
}

/// Which lines a change replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    pub first: usize,
    pub removed: Vec<LineId>,
    pub added: usize,
}

#[derive(Debug)]
pub struct Rope {
    /// Never empty, and none of them is.
    chunks: Vec<Chunk>,
    lines: usize,
    units: usize,
    rows: usize,
}

impl Default for Rope {
    fn default() -> Self {
        Rope::new("")
    }
}

impl Rope {
    pub fn new(text: &str) -> Rope {
        let mut chunks = Vec::new();
        let mut lines = text.split('\n').map(Line::new);
        loop {
            let chunk: Vec<Line> = lines.by_ref().take(CHUNK).collect();
            if chunk.is_empty() {
                break;
            }
            chunks.push(Chunk::of(chunk));
        }
        let mut rope = Rope {
            chunks,
            lines: 0,
            units: 0,
            rows: 0,
        };
        rope.count();
        rope
    }

    fn count(&mut self) {
        self.lines = self.chunks.iter().map(|chunk| chunk.lines.len()).sum();
        self.units = self.chunks.iter().map(|chunk| chunk.units).sum();
        self.rows = self.chunks.iter().map(|chunk| chunk.rows).sum();
    }

    pub fn line_count(&self) -> usize {
        self.lines
    }

    /// The length of the text.
    pub fn len(&self) -> usize {
        self.units - 1
    }

    pub fn row_count(&self) -> usize {
        self.rows
    }

    /// The last line where `passed` says that it comes before what is sought.
    fn seek(&self, passed: impl Fn(usize, usize, usize) -> bool) -> Place<'_> {
        let (mut index, mut start, mut row) = (0, 0, 0);
        let last_chunk = self.chunks.len() - 1;
        for (at, chunk) in self.chunks.iter().enumerate() {
            let after = (
                index + chunk.lines.len(),
                start + chunk.units,
                row + chunk.rows,
            );
            if at < last_chunk && passed(after.0, after.1, after.2) {
                (index, start, row) = after;
                continue;
            }
            let last_line = chunk.lines.len() - 1;
            for (at, line) in chunk.lines.iter().enumerate() {
                let after = (index + 1, start + line.units + 1, row + line.rows);
                if at == last_line || !passed(after.0, after.1, after.2) {
                    return Place {
                        line,
                        index,
                        start,
                        row,
                    };
                }
                (index, start, row) = after;
            }
        }
        unreachable!("a rope has a line")
    }

    pub fn line(&self, index: usize) -> Place<'_> {
        self.seek(|line, _, _| line <= index)
    }

    /// The line that holds an offset, which may be its end.
    pub fn line_at(&self, offset: usize) -> Place<'_> {
        self.seek(|_, start, _| start <= offset)
    }

    pub fn line_at_row(&self, row: usize) -> Place<'_> {
        self.seek(|_, _, before| before <= row)
    }

    /// The lines from `index` on.
    pub fn lines_from(&self, index: usize) -> impl Iterator<Item = Place<'_>> {
        let first = self.line(index.min(self.lines - 1));
        let mut skip = first.index;
        let mut next = (first.index, first.start, first.row);
        self.chunks
            .iter()
            .flat_map(move |chunk| {
                let skipped = skip.min(chunk.lines.len());
                skip -= skipped;
                &chunk.lines[skipped..]
            })
            .map(move |line| {
                let (index, start, row) = next;
                next = (index + 1, start + line.units + 1, row + line.rows);
                Place {
                    line,
                    index,
                    start,
                    row,
                }
            })
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let mut text = String::new();
        for place in self.lines_from(self.line_at(range.start).index) {
            let from = place.line.byte(range.start.saturating_sub(place.start));
            let to = place.line.byte(range.end.saturating_sub(place.start));
            text.push_str(&place.line.text[from..to.max(from)]);
            if range.end <= place.end() {
                break;
            }
            text.push('\n');
        }
        text
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Replaced {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let first = self.line_at(range.start);
        let last = self.line_at(range.end);
        let (before, after) = (range.start - first.start, range.end - last.start);
        let joined = [
            &first.line.text[..first.line.byte(before)],
            text,
            &last.line.text[last.line.byte(after)..],
        ]
        .concat();
        let mut added: Vec<Line> = joined.split('\n').map(Line::new).collect();

        // Until JS colors the new lines, what was not touched keeps its colors.
        let head = cut(&first.line.runs, 0..before);
        let tail = cut(&last.line.runs, after..last.line.units);
        let end = added.len() - 1;
        let gap = added[end].units - (last.line.units - after);
        if end == 0 {
            added[0].runs = joined_runs(&head, before, gap - before, &tail);
        } else {
            added[0].runs = head.into();
            added[end].runs = joined_runs(&[], 0, gap, &tail);
        }

        let first = first.index;
        let count = last.index + 1 - first;
        let added_count = added.len();
        let removed = self.splice(first, count, added);
        Replaced {
            first,
            removed,
            added: added_count,
        }
    }

    fn splice(&mut self, first: usize, count: usize, added: Vec<Line>) -> Vec<LineId> {
        let (at, from) = self.find(first);
        let mut removed = Vec::new();
        let mut left = count;
        let mut chunk = at;
        while left > 0 {
            let start = if chunk == at { from } else { 0 };
            let lines = &mut self.chunks[chunk].lines;
            let end = (start + left).min(lines.len());
            left -= end - start;
            removed.extend(lines.drain(start..end).map(|line| line.id));
            chunk += 1;
        }
        self.chunks[at].lines.splice(from..from, added);
        for chunk in &mut self.chunks[at..chunk.max(at + 1)] {
            chunk.count();
        }
        if self.chunks[at].lines.len() > 2 * CHUNK {
            let mut lines = std::mem::take(&mut self.chunks[at].lines).into_iter();
            let mut parts = Vec::new();
            loop {
                let part: Vec<Line> = lines.by_ref().take(CHUNK).collect();
                if part.is_empty() {
                    break;
                }
                parts.push(Chunk::of(part));
            }
            self.chunks.splice(at..at + 1, parts);
        }
        self.chunks.retain(|chunk| !chunk.lines.is_empty());
        self.count();
        removed
    }

    /// The chunk of a line, and the line's place in it.
    fn find(&self, index: usize) -> (usize, usize) {
        let mut before = 0;
        for (at, chunk) in self.chunks.iter().enumerate() {
            if index < before + chunk.lines.len() {
                return (at, index - before);
            }
            before += chunk.lines.len();
        }
        let last = self.chunks.len() - 1;
        (last, self.chunks[last].lines.len() - 1)
    }

    /// Returns whether the line had other runs.
    pub fn set_runs(&mut self, index: usize, runs: Vec<Run>) -> bool {
        let (chunk, line) = self.find(index);
        let line = &mut self.chunks[chunk].lines[line];
        let changed = *line.runs != *runs;
        if changed {
            line.runs = runs.into();
        }
        changed
    }

    pub fn set_rows(&mut self, index: usize, rows: usize) {
        let (chunk, line) = self.find(index);
        let chunk = &mut self.chunks[chunk];
        let before = std::mem::replace(&mut chunk.lines[line].rows, rows);
        chunk.rows = chunk.rows - before + rows;
        self.rows = self.rows - before + rows;
    }

    pub fn set_all_rows(&mut self, mut rows: impl FnMut(&Line) -> usize) {
        for chunk in &mut self.chunks {
            for line in &mut chunk.lines {
                line.rows = rows(line);
            }
            chunk.count();
        }
        self.count();
    }
}

/// The runs of part of a line.
fn cut(runs: &[Run], range: Range<usize>) -> Vec<Run> {
    let mut at = 0;
    let mut cut = Vec::new();
    for run in runs {
        let (from, to) = (at.max(range.start), (at + run.units).min(range.end));
        if from < to {
            cut.push(Run {
                units: to - from,
                style: run.style,
            });
        }
        at += run.units;
    }
    cut
}

/// `head`, up to `before`, `gap` units in the default style, and `tail`.
fn joined_runs(head: &[Run], before: usize, gap: usize, tail: &[Run]) -> Arc<[Run]> {
    let styled: usize = head.iter().map(|run| run.units).sum();
    let plain = Run {
        units: before - styled.min(before) + gap,
        style: 0,
    };
    let mut runs = head.to_vec();
    if plain.units > 0 && !tail.is_empty() {
        runs.push(plain);
    }
    runs.extend(tail);
    runs.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rope: &Rope) -> String {
        rope.slice(0..rope.len())
    }

    fn numbered(count: usize) -> String {
        (0..count)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn places_are_found_by_line_offset_and_row() {
        let mut rope = Rope::new(&numbered(1000));
        assert_eq!(rope.line_count(), 1000);
        assert_eq!(rope.len(), numbered(1000).len());

        let place = rope.line(512);
        assert_eq!(place.line.text.as_ref(), "line 512");
        let (start, end) = (place.start, place.end());
        assert_eq!(rope.line_at(start).index, 512);
        assert_eq!(rope.line_at(end).index, 512);
        assert_eq!(rope.line_at(end + 1).index, 513);
        assert_eq!(rope.line_at(usize::MAX).index, 999);

        rope.set_rows(100, 3);
        assert_eq!(rope.row_count(), 1002);
        assert_eq!(rope.line_at_row(102).index, 100);
        assert_eq!(rope.line_at_row(103).index, 101);
        assert_eq!(rope.line(512).row, 514);
    }

    #[test]
    fn a_change_replaces_the_lines_it_touches() {
        let mut rope = Rope::new("one\ntwo\nthree");
        let ids: Vec<LineId> = rope.lines_from(0).map(|place| place.line.id).collect();

        let replaced = rope.replace(2..5, "X\nY");

        assert_eq!(text(&rope), "onX\nYwo\nthree");
        assert_eq!(
            replaced,
            Replaced {
                first: 0,
                removed: ids[..2].to_vec(),
                added: 2,
            }
        );
        assert_eq!(rope.line(2).line.id, ids[2]);
    }

    #[test]
    fn many_changes_agree_with_a_string() {
        let mut expected = numbered(700);
        let mut rope = Rope::new(&expected);
        let mut seed = 7usize;
        let mut random = |below: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695);
            (seed >> 33) % below.max(1)
        };
        for step in 0..400 {
            let from = random(expected.len() + 1);
            let to = (from + random(if step % 9 == 0 { 3000 } else { 12 })).min(expected.len());
            let insert = match step % 4 {
                0 => String::new(),
                1 => "a".into(),
                2 => "b\nc".into(),
                _ => numbered(random(600)),
            };
            expected.replace_range(from..to, &insert);
            rope.replace(from..to, &insert);
        }
        assert_eq!(text(&rope), expected);
        assert_eq!(rope.len(), expected.len());
        assert_eq!(rope.line_count(), expected.split('\n').count());
        assert_eq!(rope.row_count(), rope.line_count());
    }

    #[test]
    fn offsets_count_utf16_units() {
        let mut rope = Rope::new("가🚀b\nc");
        assert_eq!(rope.len(), 6);
        assert_eq!(rope.slice(1..3), "🚀");
        rope.replace(3..4, "나");
        assert_eq!(text(&rope), "가🚀나\nc");
    }

    #[test]
    fn untouched_text_keeps_its_style() {
        let run = |units, style| Run { units, style };
        let mut rope = Rope::new("const a = 1");
        rope.set_runs(0, vec![run(5, 1), run(5, 0), run(1, 2)]);

        rope.replace(6..7, "bc");
        assert_eq!(
            *rope.line(0).line.runs,
            [run(5, 1), run(1, 0), run(2, 0), run(3, 0), run(1, 2)]
        );

        rope.replace(5..6, "\n");
        assert_eq!(*rope.line(0).line.runs, [run(5, 1)]);
        assert_eq!(rope.line(1).line.runs.last(), Some(&run(1, 2)));
        let styled: usize = rope.line(1).line.runs.iter().map(|run| run.units).sum();
        assert_eq!(styled, rope.line(1).line.units);
    }
}
