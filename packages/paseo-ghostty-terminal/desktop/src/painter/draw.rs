//! Draws a prepared frame. Every edge of a fill is snapped to a device pixel
//! from the same column or line number, so neighbors share it exactly.

use std::f32::consts::TAU;
use std::ops::Range;

use gpui::{
    fill, point, px, rgba, size, App, Bounds, ContentMask, Hsla, Pixels, Point, ShapedLine,
    TextAlign, TransformationMatrix, Window,
};
use paseo_ghostty_vt::{CursorStyle, ImageLayer, Underline};

use super::metrics::{baseline, Metrics, PARTING};
use super::row::{color, Content, Decoration, DecorationKind, Parting, RowLayout, RowShaper, Text};
use super::sprites::{Dither, Rect, Sprite, Sprites};
use super::{row, CursorMark, Prepared};

/// How far a curly underline starts above the bottom of the cell, in device pixels.
const CURL_RISE: i32 = 3;

impl Prepared {
    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        cursor: Option<CursorMark>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let grid = Grid {
            origin: bounds.origin,
            metrics: &self.metrics,
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(fill(bounds, color(self.screen.background)));
            self.paint_images(&grid, ImageLayer::BelowBackground, window);
            // All fills first, so none covers a glyph overhanging from above.
            for (line, row) in self.rows.iter().enumerate() {
                for background in &row.layout.backgrounds {
                    let rect = grid.cells(background.columns.clone(), line);
                    window.paint_quad(fill(grid.bounds(rect), color(background.color)));
                }
            }
            self.paint_images(&grid, ImageLayer::BelowText, window);
            let highlight = argb(self.screen.viewport.highlight.background);
            for (columns, line) in self.selection_quads() {
                let area = grid.cells(columns.clone(), line);
                window.paint_quad(fill(grid.bounds(area), highlight));
                let Some(selected) = &self.rows[line].selected else {
                    continue;
                };
                for background in &selected.backgrounds {
                    let start = background.columns.start.max(columns.start);
                    let end = background.columns.end.min(columns.end);
                    if start < end {
                        let area = grid.cells(start..end, line);
                        window.paint_quad(fill(grid.bounds(area), color(background.color)));
                    }
                }
            }
            for (line, row) in self.rows.iter().enumerate() {
                match (&self.screen.selected[line], &row.selected) {
                    (Some(columns), Some(recolored)) => {
                        // Each glyph is drawn in one color or the other by
                        // where it falls; neither layout depends on where the
                        // selection ends.
                        let inside = grid.bounds(grid.cells(columns.clone(), line));
                        for (area, layout) in grid
                            .outside(inside, bounds)
                            .into_iter()
                            .map(|area| (area, &row.layout))
                            .chain([(inside, recolored)])
                        {
                            let mask = ContentMask { bounds: area };
                            window.with_content_mask(Some(mask), |window| {
                                grid.paint_row(layout, line, &self.sprites, window, cx);
                            });
                        }
                    }
                    _ => grid.paint_row(&row.layout, line, &self.sprites, window, cx),
                }
            }
            if let Some(mark) = cursor {
                self.paint_cursor(&grid, mark, window, cx);
            }
            self.paint_images(&grid, ImageLayer::AboveText, window);
            self.paint_tiles(&grid, window);
        });
    }

    /// The columns painted as selected, and on which line.
    pub(super) fn selection_quads(&self) -> impl Iterator<Item = (Range<u16>, usize)> + '_ {
        self.screen
            .selected
            .iter()
            .enumerate()
            .filter_map(|(line, columns)| Some((columns.clone()?, line)))
    }

    fn paint_cursor(&self, grid: &Grid, mark: CursorMark, window: &mut Window, cx: &mut App) {
        let screen = &self.screen;
        let line = usize::from(mark.position.row);
        let column = mark.position.column - u16::from(mark.position.on_wide_tail);
        let Some(cell) = screen.rows.get(line).and_then(|row| row.cell(column)) else {
            return;
        };
        let area = grid.cells(cell.columns(), line);
        let stroke = grid.metrics.stroke();
        let cursor_color = color(screen.cursor_color.unwrap_or(screen.foreground));
        let mut paint = |rect: Rect| window.paint_quad(fill(grid.bounds(rect), cursor_color));
        match mark.style {
            CursorStyle::Block => paint(area),
            CursorStyle::Bar => paint(Rect {
                x1: area.x0 + stroke,
                ..area
            }),
            CursorStyle::Underline => paint(Rect {
                y0: area.y1 - stroke,
                ..area
            }),
            CursorStyle::HollowBlock => {
                paint(Rect {
                    y1: area.y0 + stroke,
                    ..area
                });
                paint(Rect {
                    y0: area.y1 - stroke,
                    ..area
                });
                paint(Rect {
                    x1: area.x0 + stroke,
                    ..area
                });
                paint(Rect {
                    x0: area.x1 - stroke,
                    ..area
                });
            }
        }
        if mark.style != CursorStyle::Block {
            return;
        }
        // The character under a block cursor, in the background color.
        match Content::of(&cell) {
            Content::Blank => {}
            Content::Sprite(glyph) => {
                let sprite = row::Sprite {
                    column,
                    glyph,
                    color: screen.background,
                };
                grid.paint_sprite(&sprite, line, &self.sprites, window, cx);
            }
            Content::Text(_) => {
                let shaper = RowShaper {
                    metrics: grid.metrics,
                    text_system: window.text_system(),
                    default_background: screen.background,
                    selected: None,
                };
                let glyph = shaper.glyph(&cell, screen.background);
                let mask = ContentMask {
                    bounds: grid.bounds(area),
                };
                window.with_content_mask(Some(mask), |window| {
                    grid.paint_text(&glyph, column, line, window, cx);
                });
            }
        }
    }
}

fn argb(color: u32) -> Hsla {
    rgba(color.rotate_left(8)).into()
}

/// Where cells fall. `x` and `y` are in device pixels.
pub(super) struct Grid<'a> {
    pub origin: Point<Pixels>,
    pub metrics: &'a Metrics,
}

impl Grid<'_> {
    fn x(&self, column: u16) -> i32 {
        let x = self.origin.x + self.metrics.cell_width * f32::from(column);
        (f32::from(x) * self.metrics.scale).round() as i32
    }

    fn y(&self, line: usize) -> i32 {
        let y = self.origin.y + self.metrics.line_height * line as f32;
        (f32::from(y) * self.metrics.scale).round() as i32
    }

    pub fn cells(&self, columns: Range<u16>, line: usize) -> Rect {
        Rect {
            x0: self.x(columns.start),
            y0: self.y(line),
            x1: self.x(columns.end),
            y1: self.y(line + 1),
        }
    }

    fn length(&self, device: i32) -> Pixels {
        px(device as f32 / self.metrics.scale)
    }

    pub fn bounds(&self, rect: Rect) -> Bounds<Pixels> {
        Bounds::new(
            point(self.length(rect.x0), self.length(rect.y0)),
            size(
                self.length(rect.x1 - rect.x0),
                self.length(rect.y1 - rect.y0),
            ),
        )
    }

    /// What `clip` holds left and right of `inside`.
    fn outside(&self, inside: Bounds<Pixels>, clip: Bounds<Pixels>) -> [Bounds<Pixels>; 2] {
        [
            Bounds::from_corners(clip.origin, point(inside.left(), clip.bottom())),
            Bounds::from_corners(point(inside.right(), clip.top()), clip.bottom_right()),
        ]
    }

    fn paint_row(
        &self,
        row: &RowLayout,
        line: usize,
        sprites: &Sprites,
        window: &mut Window,
        cx: &mut App,
    ) {
        for sprite in &row.sprites {
            self.paint_sprite(sprite, line, sprites, window, cx);
        }
        let crosses_text =
            |decoration: &&Decoration| decoration.kind == DecorationKind::Strikethrough;
        for decoration in row.decorations.iter().filter(|it| !crosses_text(it)) {
            self.paint_decoration(decoration, line, sprites, window, cx);
        }
        for parting in &row.partings {
            self.paint_parting(parting, line, window, cx);
        }
        for text in &row.text {
            self.paint_text(&text.line, text.column, line, window, cx);
        }
        for decoration in row.decorations.iter().filter(crosses_text) {
            self.paint_decoration(decoration, line, sprites, window, cx);
        }
    }

    /// Clears the underline around a character, by drawing the character all
    /// around where it goes, in the color of the cell.
    fn paint_parting(&self, parting: &Parting, line: usize, window: &mut Window, cx: &mut App) {
        const STEPS: u8 = 12;
        let Text { column, line: text } = &parting.text;
        let cell = self.cells(*column..column + 1, line);
        let (above, below) = if parting.curly {
            (CURL_RISE + 1, CURL_RISE)
        } else {
            let stroke = self.metrics.underline();
            (2 * stroke, 2 * stroke)
        };
        let mask = ContentMask {
            bounds: self.bounds(Rect {
                y0: cell.y1 - above,
                y1: cell.y1 + below,
                ..cell
            }),
        };
        let origin = self.text_origin(text, *column, line);
        window.with_content_mask(Some(mask), |window| {
            for step in 0..STEPS {
                let (y, x) = (f32::from(step) * TAU / f32::from(STEPS)).sin_cos();
                let around = point(px(x * PARTING), px(y * PARTING));
                self.paint_line(text, origin + around, window, cx);
            }
        });
    }

    fn paint_text(
        &self,
        text: &ShapedLine,
        column: u16,
        line: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_line(text, self.text_origin(text, column, line), window, cx);
    }

    fn text_origin(&self, text: &ShapedLine, column: u16, line: usize) -> Point<Pixels> {
        let metrics = self.metrics;
        // A fallback font has its own ascent; keep it on the row's baseline.
        let drop = metrics.baseline - baseline(metrics.line_height, text.ascent, text.descent);
        point(
            self.origin.x + metrics.cell_width * f32::from(column),
            self.length(self.y(line)) + drop,
        )
    }

    fn paint_line(
        &self,
        text: &ShapedLine,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Painting fails only for a glyph that cannot be rasterized; leave the
        // rest of the frame.
        let _ = text.paint(
            origin,
            self.metrics.line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }

    fn paint_sprite(
        &self,
        sprite: &row::Sprite,
        line: usize,
        sprites: &Sprites,
        window: &mut Window,
        cx: &App,
    ) {
        let &row::Sprite {
            column,
            glyph,
            color: tint,
        } = sprite;
        let cell = self.cells(column..column + 1, line);
        let start = self.cells(0..0, 0);
        let sprite = sprites.get(
            glyph,
            Dither::at(glyph, cell.x0 - start.x0, cell.y0 - start.y0),
        );
        self.paint_svg(cell, &sprite, color(tint), window, cx);
    }

    fn paint_svg(&self, rect: Rect, sprite: &Sprite, color: Hsla, window: &mut Window, cx: &App) {
        // Fails only for a drawing that is not one; leave the rest of the frame.
        let _ = window.paint_svg(
            self.bounds(rect),
            sprite.key.clone(),
            Some(sprite.svg.as_bytes()),
            TransformationMatrix::unit(),
            color,
            cx,
        );
    }

    fn paint_decoration(
        &self,
        decoration: &Decoration,
        line: usize,
        sprites: &Sprites,
        window: &mut Window,
        cx: &App,
    ) {
        let columns = decoration.columns.clone();
        let area = self.cells(columns.clone(), line);
        let color = color(decoration.color);
        let stroke = self.metrics.underline();
        let mut paint = |x0: i32, x1: i32, y0: i32, height: i32, color: Hsla| {
            let rect = Rect {
                x0,
                y0,
                x1,
                y1: y0 + height,
            };
            window.paint_quad(fill(self.bounds(rect), color));
        };
        // A line is centered on the bottom of the cell, so a thicker one is
        // partly over the row below.
        let under = area.y1 + self.metrics.underline_overhang() - stroke;
        match decoration.kind {
            DecorationKind::Overline => paint(area.x0, area.x1, area.y0, stroke, color),
            DecorationKind::Strikethrough => {
                let stroke = self.metrics.strikethrough();
                let y0 = area.y0 + (area.y1 - area.y0) / 2 - (stroke + 1) / 2;
                if stroke % 2 == 1 {
                    paint(area.x0, area.x1, y0, stroke, color);
                } else {
                    // xterm.js has it between two pixels.
                    let faint = color.opacity(0.5);
                    paint(area.x0, area.x1, y0 - 1, 1, faint);
                    paint(area.x0, area.x1, y0, stroke - 1, color);
                    paint(area.x0, area.x1, y0 + stroke - 1, 1, faint);
                }
            }
            DecorationKind::Underline(Underline::None) => {}
            DecorationKind::Underline(Underline::Single) => {
                paint(area.x0, area.x1, under, stroke, color);
            }
            DecorationKind::Underline(Underline::Double) => {
                paint(area.x0, area.x1, under, stroke, color);
                paint(area.x0, area.x1, under + 2 * stroke, stroke, color);
            }
            DecorationKind::Underline(Underline::Dotted) => {
                let mut x = area.x0;
                while x < area.x1 {
                    paint(x, (x + stroke).min(area.x1), under, stroke, color);
                    x += 2 * stroke;
                }
            }
            DecorationKind::Underline(Underline::Dashed) => {
                for column in columns {
                    let cell = self.cells(column..column + 1, line);
                    let width = cell.x1 - cell.x0;
                    let (dash, gap) = (width * 6 / 10, width * 3 / 10);
                    paint(cell.x0, cell.x0 + dash, under, stroke, color);
                    paint(cell.x0 + dash + gap, cell.x1, under, stroke, color);
                }
            }
            DecorationKind::Underline(Underline::Curly) => {
                let (sprite, height) = sprites.curl();
                for column in columns {
                    let cell = self.cells(column..column + 1, line);
                    let top = cell.y1 - CURL_RISE;
                    let rect = Rect {
                        y0: top,
                        y1: top + height,
                        ..cell
                    };
                    self.paint_svg(rect, &sprite, color, window, cx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::font;

    use super::*;

    #[test]
    fn neighboring_cells_share_their_edges_at_any_scale() {
        for scale in [1_f32, 1.25, 1.5, 2.] {
            let metrics = Metrics {
                font: font("Menlo"),
                font_size: px(13.),
                cell_width: px(7.8),
                line_height: px((17. * scale).ceil() / scale),
                baseline: px(13.),
                scale,
            };
            let grid = Grid {
                origin: point(px(10.4), px(3.3)),
                metrics: &metrics,
            };
            let heights: Vec<i32> = (0..50)
                .map(|line| {
                    let (cell, below) = (grid.cells(0..1, line), grid.cells(0..1, line + 1));
                    assert_eq!(cell.y1, below.y0);
                    cell.y1 - cell.y0
                })
                .collect();
            assert!(
                heights.iter().all(|height| *height == heights[0]),
                "{scale}"
            );
            for column in 0..200 {
                let cell = grid.cells(column..column + 1, 0);
                assert_eq!(cell.x1, grid.cells(column + 1..column + 2, 0).x0);
            }
        }
    }
}
