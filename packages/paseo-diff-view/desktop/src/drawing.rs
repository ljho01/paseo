//! What JS laid out, read from the `drawing` prop. `src/drawing.ts` documents
//! the fields.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;

use gpui::{ShapedLine, SharedString};
use serde::Deserialize;

use crate::text::Utf16Offsets;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drawing {
    pub width: f32,
    pub line_height: f32,
    pub code: CodeTypeface,
    pub header: HeaderTypeface,
    pub colors: Colors,
    pub files: Vec<File>,
    pub rows: Vec<Row>,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
pub struct CodeTypeface {
    pub family: String,
    pub size: f32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaderTypeface {
    pub family: String,
    pub size: f32,
    pub stat_size: f32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Colors {
    pub surface: u32,
    pub header_surface: u32,
    pub header_active_surface: u32,
    pub header_border: u32,
    pub border: u32,
    pub foreground: u32,
    pub foreground_muted: u32,
    pub added: u32,
    pub deleted: u32,
    pub modified: u32,
    pub selection: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Added,
    Deleted,
    Modified,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub path: String,
    pub name: String,
    pub directory: String,
    pub additions: String,
    pub deletions: String,
    pub change: Change,
    pub top: f32,
    pub bottom: f32,
    pub header_height: f32,
    pub collapsed: bool,
    pub gutter_width: f32,
    pub content_width: f32,
    pub offset: f32,
    #[serde(skip)]
    pub title: OnceCell<Title>,
}

/// The text of a file's header, cut to fit.
#[derive(Debug)]
pub struct Title {
    pub name: ShapedLine,
    pub directory: Option<ShapedLine>,
    pub additions: ShapedLine,
    pub deletions: ShapedLine,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub file: usize,
    pub top: f32,
    pub height: f32,
    pub review_height: f32,
    pub cells: Vec<Option<Cell>>,
    pub status: Option<String>,
    #[serde(skip)]
    pub label: OnceCell<ShapedLine>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub background: u32,
    pub number: Option<String>,
    pub number_color: u32,
    pub fragments: Vec<Fragment>,
    #[serde(skip)]
    pub label: OnceCell<ShapedLine>,
}

/// One visual line, in the pieces that it is shaped in.
#[derive(Debug, Deserialize)]
#[serde(from = "FragmentJson")]
pub struct Fragment {
    pub pieces: Vec<Piece>,
}

#[derive(Debug)]
pub struct Piece {
    pub x: f32,
    pub text: SharedString,
    /// Lengths in bytes that add up to all of `text`, and their colors.
    pub colors: Vec<(usize, u32)>,
    pub shaped: OnceCell<ShapedLine>,
}

#[derive(Deserialize)]
struct FragmentJson {
    text: String,
    colors: Vec<f64>,
    #[serde(default)]
    seams: Vec<f64>,
}

impl From<FragmentJson> for Fragment {
    fn from(json: FragmentJson) -> Fragment {
        let text = json.text.as_str();
        let mut offsets = Utf16Offsets::new(text);
        let mut starts = vec![(0, 0.)];
        for seam in json.seams.chunks_exact(2) {
            starts.push((offsets.byte(seam[0] as usize), seam[1] as f32));
        }

        let mut offsets = Utf16Offsets::new(text);
        let mut units = 0;
        let mut colors = json
            .colors
            .chunks_exact(2)
            .map(|pair| {
                units += pair[0] as usize;
                (offsets.byte(units), pair[1] as u32)
            })
            .peekable();

        let pieces = starts
            .iter()
            .enumerate()
            .map(|(index, &(start, x))| {
                let end = starts.get(index + 1).map_or(text.len(), |next| next.0);
                let mut runs = Vec::new();
                let mut from = start;
                while from < end {
                    let Some(&(color_end, color)) = colors.peek() else {
                        // Colors that stop short leave the rest invisible.
                        runs.push((end - from, 0));
                        break;
                    };
                    let to = color_end.min(end);
                    if to > from {
                        runs.push((to - from, color));
                        from = to;
                    }
                    if color_end <= end {
                        colors.next();
                    }
                }
                Piece {
                    x,
                    text: SharedString::from(text[start..end].to_string()),
                    colors: runs,
                    shaped: OnceCell::new(),
                }
            })
            .collect();
        Fragment { pieces }
    }
}

impl Fragment {
    /// The pieces that show between two x positions of the line.
    pub fn pieces_between(&self, left: f32, right: f32) -> &[Piece] {
        let start = self.pieces.partition_point(|piece| piece.x <= left);
        let end = self.pieces.partition_point(|piece| piece.x < right);
        let start = start.saturating_sub(1);
        &self.pieces[start..end.max(start)]
    }
}

impl File {
    /// How far the file scrolls sideways.
    pub fn overflow(&self, width: f32) -> f32 {
        (self.content_width - width).max(0.)
    }
}

impl Drawing {
    /// The files that show between two heights of the document.
    pub fn files_between(&self, top: f32, bottom: f32) -> Range<usize> {
        let start = self.files.partition_point(|file| file.bottom <= top);
        let end = self.files.partition_point(|file| file.top < bottom);
        start..end.max(start)
    }

    pub fn rows_between(&self, top: f32, bottom: f32) -> &[Row] {
        let start = self.rows.partition_point(|row| row.top + row.height <= top);
        let end = self.rows.partition_point(|row| row.top < bottom);
        &self.rows[start..end.max(start)]
    }

    pub fn file_at(&self, y: f32) -> Option<usize> {
        let index = self.files.partition_point(|file| file.bottom <= y);
        (self.files.get(index)?.top <= y).then_some(index)
    }

    /// The file whose header stays at the top of a viewport that starts at
    /// `top`, and where that header is: above `top` once the next file pushes
    /// it out.
    pub fn pinned_header(&self, top: f32) -> Option<(usize, f32)> {
        let index = self.file_at(top)?;
        let file = &self.files[index];
        let y = top.min(file.bottom - file.header_height);
        (y > file.top).then_some((index, y))
    }

    /// Takes over the text that `previous` shaped, which is what scrolling to
    /// new rows, a change of selection or of a comment leaves in place.
    pub fn reuse_shapes(&mut self, previous: Drawing) {
        if self.code != previous.code {
            return;
        }
        let mut shapes = HashMap::new();
        for piece in pieces(previous.rows) {
            if let Some(shaped) = piece.shaped.into_inner() {
                shapes.insert((piece.text, piece.colors), shaped);
            }
        }
        if shapes.is_empty() {
            return;
        }
        for row in &self.rows {
            for cell in row.cells.iter().flatten() {
                for piece in cell.fragments.iter().flat_map(|line| &line.pieces) {
                    let key = (piece.text.clone(), piece.colors.clone());
                    if let Some(shaped) = shapes.get(&key) {
                        let _ = piece.shaped.set(shaped.clone());
                    }
                }
            }
        }
    }
}

fn pieces(rows: Vec<Row>) -> impl Iterator<Item = Piece> {
    rows.into_iter()
        .flat_map(|row| row.cells.into_iter().flatten())
        .flat_map(|cell| cell.fragments)
        .flat_map(|fragment| fragment.pieces)
}

#[cfg(test)]
mod tests;
