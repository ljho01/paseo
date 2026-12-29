//! What lies over the grid: the link under the pointer, what find has found and
//! the scrollbar.

use std::ops::Range;

use gpui::{fill, Bounds, ContentMask, Hsla, Pixels, Window};
use paseo_ghostty_vt::MatchSpan;

use super::draw::Grid;
use super::row::color;
use super::sprites::Rect;
use super::Prepared;
use crate::links::Link;
use crate::screen::Found;
use crate::scrollbar::{Slider, WIDTH};

/// The least and most a match's mark next to the scrollbar is tall, in logical
/// pixels.
const MARK: Range<f32> = 6. ..12.;

impl Prepared {
    pub fn grid(&self) -> (u16, u16) {
        let columns = self.screen.rows.first().map_or(0, |row| row.columns());
        (columns, self.screen.rows.len() as u16)
    }

    pub fn mouse_tracking(&self) -> bool {
        self.screen.viewport.mouse_tracking
    }

    /// The first row in view, from the top of the scrollback.
    pub fn offset(&self) -> Option<u64> {
        self.screen
            .viewport
            .scrollbar
            .map(|scrollbar| scrollbar.offset)
    }

    /// `None` when there is nothing to scroll.
    pub fn slider(&self) -> Option<Slider> {
        Slider::new(
            self.screen.viewport.scrollbar?,
            f32::from(self.metrics.line_height) * self.screen.rows.len() as f32,
        )
    }

    pub fn found(&self) -> Option<&Found> {
        self.screen.viewport.found.as_deref()
    }

    /// Whether the selected match is in the `width` by `height` at the top
    /// right of a view of `bounds`.
    pub fn match_is_in_corner(&self, bounds: Bounds<Pixels>, (width, height): (f32, f32)) -> bool {
        let Some(found) = self.found() else {
            return false;
        };
        let mut selected = found.spans.iter().filter(|span| span.selected);
        let Some(first) = selected.next() else {
            return false;
        };
        // A wrapped match reaches the right edge.
        let end = if selected.next().is_some() {
            self.grid().0
        } else {
            first.end_column + 1
        };
        let top = self.metrics.line_height * f32::from(first.row);
        let right = self.metrics.cell_width * f32::from(end);
        f32::from(top) < height && f32::from(right) > f32::from(bounds.size.width) - width
    }

    pub fn paint_link(&self, bounds: Bounds<Pixels>, link: &Link, window: &mut Window) {
        let grid = self.placed(bounds);
        let rows = 0..self.rows.len() as i64;
        let thickness = grid.metrics.scale.round().max(1.) as i32;
        let text = color(self.screen.foreground);
        for (row, columns) in &link.cells {
            if rows.contains(row) {
                let area = grid.cells(columns.clone(), *row as usize);
                let y0 = area.y1 - thickness - 1;
                let line = Rect {
                    y0,
                    y1: y0 + thickness,
                    ..area
                };
                window.paint_quad(fill(grid.bounds(line), text));
            }
        }
    }

    /// Outlines the matches in view, the selected one last.
    pub fn paint_found(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let Some(found) = self.found() else {
            return;
        };
        let grid = self.placed(bounds);
        let highlight = self.screen.viewport.highlight;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (selected, outline) in [(false, highlight.found), (true, highlight.found_selected)]
            {
                for span in found.spans.iter().filter(|span| span.selected == selected) {
                    paint_outline(&grid, span, color(outline), window);
                }
            }
        });
    }

    /// Paints the lane at the right: where the matches are in the scrollback,
    /// and over them the slider, with `strength` of the text color.
    pub fn paint_scrollbar(&self, bounds: Bounds<Pixels>, strength: f32, window: &mut Window) {
        let grid = self.placed(bounds);
        let scale = grid.metrics.scale;
        let device = |logical: f32| (logical * scale).round() as i32;
        let top = grid.cells(0..0, 0).y0;
        let height = grid.cells(0..0, self.rows.len()).y0 - top;
        let right = device(f32::from(bounds.right()));
        let left = right - device(WIDTH);

        let found = self.found().zip(self.screen.viewport.scrollbar);
        if let Some((found, scrollbar)) = found {
            // The middle third, inside a border.
            let third = f32::from((right - left - 1).max(0) as u16) / 3.;
            let x0 = left + 1 + third.floor() as i32;
            let per_row = height as f32 / scrollbar.total.max(1) as f32;
            // As Paseo's other terminals have it, which take a row's device
            // pixels for logical ones.
            let tall = per_row.clamp(MARK.start, MARK.end) * scale;
            let mark = color(self.screen.viewport.highlight.found);
            let mut drawn = None;
            for row in found.rows.iter() {
                let middle = (height - 1) as f32 * *row as f32 / scrollbar.total as f32;
                let y0 = top + (middle - tall / 2.).round() as i32;
                // Long scrollback puts many rows on one pixel.
                if drawn.replace(y0) == Some(y0) {
                    continue;
                }
                let rect = Rect {
                    x0,
                    y0,
                    x1: x0 + third.ceil() as i32,
                    y1: y0 + tall.round() as i32,
                };
                window.paint_quad(fill(grid.bounds(rect), mark));
            }
        }

        if let Some(slider) = self.slider().filter(|_| strength > 0.) {
            let span = slider.span();
            let rect = Rect {
                x0: left,
                y0: top + device(span.start),
                x1: right,
                y1: top + device(span.end),
            };
            let text = color(self.screen.foreground).opacity(strength);
            window.paint_quad(fill(grid.bounds(rect), text));
        }
    }

    fn placed(&self, bounds: Bounds<Pixels>) -> Grid<'_> {
        Grid {
            origin: bounds.origin,
            metrics: &self.metrics,
        }
    }
}

/// One logical pixel around the cells, not over them.
fn paint_outline(grid: &Grid, span: &MatchSpan, color: Hsla, window: &mut Window) {
    let inner = grid.cells(
        span.start_column..span.end_column + 1,
        usize::from(span.row),
    );
    let width = grid.metrics.scale.round().max(1.) as i32;
    let outer = Rect {
        x0: inner.x0 - width,
        y0: inner.y0 - width,
        x1: inner.x1 + width,
        y1: inner.y1 + width,
    };
    let sides = [
        Rect {
            y1: inner.y0,
            ..outer
        },
        Rect {
            y0: inner.y1,
            ..outer
        },
        Rect {
            x1: inner.x0,
            y0: inner.y0,
            y1: inner.y1,
            ..outer
        },
        Rect {
            x0: inner.x1,
            y0: inner.y0,
            y1: inner.y1,
            ..outer
        },
    ];
    for side in sides {
        window.paint_quad(fill(grid.bounds(side), color));
    }
}
