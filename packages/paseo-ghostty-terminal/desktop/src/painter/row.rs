//! Lays out one row: what to fill, which glyphs to shape and where. A layout
//! does not know which line it is on, so it survives scrolling.

use std::ops::Range;
use std::slice;
use std::sync::Arc;

use gpui::{rgb, Hsla, LineLayout, Pixels, ShapedLine, ShapedRun, TextRun, WindowTextSystem};
use paseo_ghostty_vt::{CellWidth, Rgb, Underline};

use super::metrics::Metrics;
use super::sprites;
use crate::screen::{Row, ScreenCell};

/// Columns filled with one color.
#[derive(Debug, PartialEq)]
pub struct Fill {
    pub columns: Range<u16>,
    pub color: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DecorationKind {
    Underline(Underline),
    Strikethrough,
    Overline,
}

#[derive(Debug, PartialEq)]
pub struct Decoration {
    pub columns: Range<u16>,
    pub kind: DecorationKind,
    pub color: Rgb,
}

/// A cell drawn by [`super::sprites`] instead of the font.
#[derive(Debug, PartialEq)]
pub struct Sprite {
    pub column: u16,
    pub glyph: char,
    pub color: Rgb,
}

/// Glyphs shaped together, starting at `column`.
#[derive(Debug)]
pub struct Text {
    pub column: u16,
    pub line: ShapedLine,
}

/// A character that reaches the line under it, in the color of the cell, for
/// clearing the line around it.
#[derive(Debug)]
pub struct Parting {
    pub text: Text,
    pub curly: bool,
}

#[derive(Debug, Default)]
pub struct RowLayout {
    pub backgrounds: Vec<Fill>,
    pub sprites: Vec<Sprite>,
    pub text: Vec<Text>,
    pub partings: Vec<Parting>,
    pub decorations: Vec<Decoration>,
}

pub fn color(color: Rgb) -> Hsla {
    rgb(u32::from_be_bytes([0, color.r, color.g, color.b])).into()
}

/// The text color and fill of a cell, with inverse and faint applied.
pub fn cell_colors(cell: &ScreenCell<'_>, default_background: Rgb) -> (Rgb, Option<Rgb>) {
    let mut text = cell.foreground;
    let mut fill = cell.background;
    if cell.style.inverse {
        text = fill.unwrap_or(default_background);
        fill = Some(cell.foreground);
    }
    if cell.style.faint {
        let under = fill.unwrap_or(default_background);
        let mix = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
        text = Rgb {
            r: mix(text.r, under.r),
            g: mix(text.g, under.g),
            b: mix(text.b, under.b),
        };
    }
    (text, fill)
}

/// What a cell puts on top of its fill.
pub enum Content<'a> {
    /// Nothing: an empty cell, a space or invisible text.
    Blank,
    /// Drawn by [`super::sprites`].
    Sprite(char),
    /// Drawn by the font.
    Text(&'a str),
}

impl<'a> Content<'a> {
    pub fn of(cell: &ScreenCell<'a>) -> Content<'a> {
        if cell.style.invisible {
            return Content::Blank;
        }
        match cell.text {
            "" | " " => Content::Blank,
            text => only_character(text)
                .filter(|glyph| sprites::is_drawn(*glyph))
                .map_or(Content::Text(text), Content::Sprite),
        }
    }
}

fn only_character(text: &str) -> Option<char> {
    let mut characters = text.chars();
    characters.next().filter(|_| characters.next().is_none())
}

#[derive(Clone, Copy, PartialEq)]
struct TextStyle {
    bold: bool,
    italic: bool,
    /// The cell's own, which ends a batch even where both cells are drawn in one color.
    color: Rgb,
    /// What it is drawn in.
    ink: Rgb,
}

/// Narrow single-character cells of one style, waiting to be shaped together.
struct Batch {
    column: u16,
    text: String,
    style: TextStyle,
}

pub struct RowShaper<'a> {
    pub metrics: &'a Metrics,
    pub text_system: &'a WindowTextSystem,
    pub default_background: Rgb,
    /// Lays out selected text.
    pub selected: Option<Selected>,
}

/// The colors of selected cells, as in xterm.js.
#[derive(Clone, Copy)]
pub struct Selected {
    /// The color of every character, whatever its own. Cells are still batched
    /// by their own, so the glyphs come out where they would without it.
    pub text: Rgb,
    /// What a cell without a fill of its own is filled with.
    pub background: Rgb,
}

impl Selected {
    /// What becomes of a fill of the cell's own.
    fn fill(&self, own: Rgb) -> Rgb {
        let mix = |own: u8, over: u8| {
            let step = (f32::from(over) - f32::from(own)) * 128. / 255.;
            (f32::from(own) + (step + 0.5).floor()) as u8
        };
        Rgb {
            r: mix(own.r, self.background.r),
            g: mix(own.g, self.background.g),
            b: mix(own.b, self.background.b),
        }
    }

    fn ink(&self, cell: &ScreenCell<'_>) -> Rgb {
        if !only_character(cell.text).is_some_and(is_like_a_fill) {
            return self.text;
        }
        let own = if cell.style.inverse {
            cell.background
        } else {
            Some(cell.foreground)
        };
        own.map_or(self.background, |own| self.fill(own))
    }
}

/// Whether the character makes shapes with its neighbors, as the lines of a box
/// and the arrows of a prompt do.
fn is_like_a_fill(character: char) -> bool {
    matches!(character, '\u{2500}'..='\u{259f}' | '\u{e0a4}'..='\u{e0d6}')
}

impl RowShaper<'_> {
    pub fn layout(&self, row: &Row) -> RowLayout {
        let mut layout = RowLayout::default();
        let mut batch: Option<Batch> = None;
        for cell in row.cells() {
            if matches!(cell.width, CellWidth::SpacerTail) {
                continue;
            }
            let columns = cell.columns();
            let (own_color, fill) = cell_colors(&cell, self.default_background);
            let fill = match &self.selected {
                Some(selected) => fill.map(|own| selected.fill(own)),
                None => fill,
            };
            if let Some(fill) = fill {
                push_fill(&mut layout.backgrounds, columns.clone(), fill);
            }
            if cell.style.invisible {
                self.flush(batch.take(), &mut layout.text);
                continue;
            }
            let style = self.text_style(&cell, own_color);
            self.decorate(&cell, columns, style.ink, &mut layout.decorations);

            match Content::of(&cell) {
                // A blank keeps a batch going, so words shape as one run.
                Content::Blank => {
                    if let Some(batch) = &mut batch {
                        batch.text.push(' ');
                    }
                }
                Content::Sprite(glyph) => {
                    self.flush(batch.take(), &mut layout.text);
                    layout.sprites.push(Sprite {
                        column: cell.column,
                        glyph,
                        color: style.ink,
                    });
                }
                Content::Text(text) => {
                    if cell.style.underline != Underline::None && self.reaches_underline(&cell) {
                        let ink = fill.unwrap_or(self.background());
                        layout.partings.push(Parting {
                            text: Text {
                                column: cell.column,
                                line: self.shape(text.to_string(), TextStyle { ink, ..style }),
                            },
                            curly: cell.style.underline == Underline::Curly,
                        });
                    }
                    match only_character(text).filter(|_| cell.width == CellWidth::Narrow) {
                        Some(glyph) => match &mut batch {
                            Some(batch) if batch.style == style => batch.text.push(glyph),
                            _ => {
                                self.flush(batch.take(), &mut layout.text);
                                batch = Some(Batch {
                                    column: cell.column,
                                    text: glyph.to_string(),
                                    style,
                                });
                            }
                        },
                        // Wide characters and clusters sit at their own column,
                        // so whatever the font does with them moves nothing
                        // else.
                        None => {
                            self.flush(batch.take(), &mut layout.text);
                            layout.text.push(Text {
                                column: cell.column,
                                line: self.glyph(&cell, own_color),
                            });
                        }
                    }
                }
            }
        }
        self.flush(batch, &mut layout.text);
        layout
    }

    /// One cell's text shaped on its own.
    pub fn glyph(&self, cell: &ScreenCell<'_>, own_color: Rgb) -> ShapedLine {
        self.shape(cell.text.to_string(), self.text_style(cell, own_color))
    }

    fn text_style(&self, cell: &ScreenCell<'_>, color: Rgb) -> TextStyle {
        TextStyle {
            bold: cell.style.bold,
            italic: cell.style.italic,
            color,
            ink: self.selected.map_or(color, |selected| selected.ink(cell)),
        }
    }

    /// What is seen behind a cell without a fill of its own.
    fn background(&self) -> Rgb {
        self.selected
            .map_or(self.default_background, |selected| selected.background)
    }

    fn reaches_underline(&self, cell: &ScreenCell<'_>) -> bool {
        let Some(glyph) = only_character(cell.text) else {
            return false;
        };
        let metrics = self.metrics;
        let font = metrics.font_for(cell.style.bold, cell.style.italic);
        let font = self.text_system.resolve_font(&font);
        self.text_system
            .typographic_bounds(font, metrics.font_size, glyph)
            .is_ok_and(|bounds| -bounds.origin.y > metrics.free_descent())
    }

    fn decorate(
        &self,
        cell: &ScreenCell<'_>,
        columns: Range<u16>,
        ink: Rgb,
        decorations: &mut Vec<Decoration>,
    ) {
        let style = cell.style;
        let underline = (style.underline != Underline::None).then(|| {
            let color = style.underline_color.unwrap_or(ink);
            (DecorationKind::Underline(style.underline), color)
        });
        let strikethrough = style
            .strikethrough
            .then_some((DecorationKind::Strikethrough, ink));
        let overline = style.overline.then_some((DecorationKind::Overline, ink));
        for (kind, color) in [underline, strikethrough, overline].into_iter().flatten() {
            push_decoration(decorations, columns.clone(), kind, color);
        }
    }

    fn flush(&self, batch: Option<Batch>, text: &mut Vec<Text>) {
        let Some(mut batch) = batch else {
            return;
        };
        batch.text.truncate(batch.text.trim_end().len());
        let mut line = self.shape(batch.text.clone(), batch.style);
        if put_on_grid(&mut line, &batch.text, self.metrics.cell_width) {
            text.push(Text {
                column: batch.column,
                line,
            });
            return;
        }
        for (glyph, column) in batch.text.chars().zip(batch.column..) {
            if glyph != ' ' {
                text.push(Text {
                    column,
                    line: self.shape(glyph.to_string(), batch.style),
                });
            }
        }
    }

    fn shape(&self, text: String, style: TextStyle) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: self.metrics.font_for(style.bold, style.italic),
            color: color(style.ink),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = self.metrics.font_size;
        self.text_system
            .shape_line(text.into(), size, slice::from_ref(&run), None)
    }
}

fn has_emoji(line: &ShapedLine) -> bool {
    let mut glyphs = line.runs.iter().flat_map(|run| &run.glyphs);
    glyphs.any(|glyph| glyph.is_emoji)
}

/// Moves the glyphs of each character of `text` to its cell. A ligature starts
/// in the cell of its first character. Returns whether the characters are for
/// shaping together: not those that go from right to left, such as Arabic, nor
/// emoji, which have a size of their own.
fn put_on_grid(line: &mut ShapedLine, text: &str, cell_width: Pixels) -> bool {
    if has_emoji(line) {
        return false;
    }
    let mut runs = line.runs.clone();
    let mut characters = text.char_indices().enumerate().peekable();
    // The character last placed: where it is in the text, and what moves its
    // glyphs to its cell.
    let mut last: Option<(usize, Pixels)> = None;
    for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
        let shift = match last {
            Some((index, _)) if glyph.index < index => return false,
            Some((index, shift)) if glyph.index == index => shift,
            _ => {
                while characters
                    .next_if(|(_, (index, _))| *index < glyph.index)
                    .is_some()
                {}
                let Some((column, _)) = characters.peek() else {
                    return false;
                };
                cell_width * *column as f32 - glyph.position.x
            }
        };
        last = Some((glyph.index, shift));
        glyph.position.x += shift;
    }
    replace_runs(line, runs);
    true
}

fn replace_runs(line: &mut ShapedLine, runs: Vec<ShapedRun>) {
    let layout: &mut Arc<LineLayout> = line;
    *layout = Arc::new(LineLayout {
        font_size: layout.font_size,
        width: layout.width,
        ascent: layout.ascent,
        descent: layout.descent,
        runs,
        len: layout.len,
    });
}

fn push_fill(fills: &mut Vec<Fill>, columns: Range<u16>, color: Rgb) {
    match fills.last_mut() {
        Some(last) if last.columns.end == columns.start && last.color == color => {
            last.columns.end = columns.end;
        }
        _ => fills.push(Fill { columns, color }),
    }
}

/// Extends the decoration of the same kind and color that ends where this one
/// starts, past any of other kinds.
fn push_decoration(
    decorations: &mut Vec<Decoration>,
    columns: Range<u16>,
    kind: DecorationKind,
    color: Rgb,
) {
    let open = decorations.iter_mut().rev().find(|decoration| {
        decoration.kind == kind
            && decoration.color == color
            && decoration.columns.end == columns.start
    });
    match open {
        Some(open) => open.columns.end = columns.end,
        None => decorations.push(Decoration {
            columns,
            kind,
            color,
        }),
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, FontId, GlyphId, ShapedGlyph};

    use super::*;

    /// A shaped `text` of (index in it, x) glyphs.
    fn shaped(text: &str, glyphs: &[(usize, f32)]) -> ShapedLine {
        let glyphs = glyphs
            .iter()
            .map(|(index, x)| ShapedGlyph {
                id: GlyphId(0),
                position: point(px(*x), px(0.)),
                index: *index,
                is_emoji: false,
            })
            .collect();
        let mut line = ShapedLine::default();
        *line = Arc::new(LineLayout {
            len: text.len(),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            ..LineLayout::default()
        });
        line
    }

    /// The positions on a grid of cells 7 wide.
    fn placed(text: &str, glyphs: &[(usize, f32)]) -> Option<Vec<f32>> {
        let mut line = shaped(text, glyphs);
        put_on_grid(&mut line, text, px(7.)).then(|| {
            line.runs[0]
                .glyphs
                .iter()
                .map(|glyph| f32::from(glyph.position.x))
                .collect()
        })
    }

    #[test]
    fn every_character_starts_at_its_cell() {
        let glyphs = [(0, 0.), (1, 7.23), (3, 14.46), (4, 21.69)];

        assert_eq!(placed("aéb ", &glyphs), Some(vec![0., 7., 14., 21.]));
    }

    #[test]
    fn a_ligature_takes_the_cells_of_its_characters() {
        // One glyph for both characters of the arrow.
        assert_eq!(placed("=>x", &[(0, 0.), (2, 14.46)]), Some(vec![0., 14.]));
    }

    #[test]
    fn the_glyphs_of_one_character_stay_together() {
        assert_eq!(
            placed("abc", &[(0, 0.), (1, 7.5), (1, 9.), (2, 15.)]),
            Some(vec![0., 7., 8.5, 14.])
        );
    }

    #[test]
    fn text_from_right_to_left_is_not_put_on_the_grid() {
        assert_eq!(placed("abc", &[(2, 0.), (1, 7.), (0, 14.)]), None);
    }

    #[test]
    fn emoji_are_not_put_on_the_grid_with_text() {
        let mut line = shaped("ab", &[(0, 0.), (1, 7.23)]);
        let layout: &mut Arc<LineLayout> = &mut line;
        Arc::get_mut(layout).unwrap().runs[0].glyphs[1].is_emoji = true;

        assert!(!put_on_grid(&mut line, "ab", px(7.)));
    }
}
