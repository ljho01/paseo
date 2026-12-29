//! Draws the text an input method is composing over the cells it will go to, as
//! xterm.js does: its own box at the cursor, spaced as the font has it.

use gpui::{
    black, fill, point, px, size, white, App, Bounds, ContentMask, Pixels, ShapedLine, TextAlign,
    TextRun, Window,
};

use super::draw::Grid;
use super::metrics::baseline;
use super::Prepared;

impl Prepared {
    /// Where `text` goes when it is composed at the cursor of a grid painted at
    /// `bounds`. `None` while the cursor is out of view.
    pub fn preedit_bounds(
        &self,
        bounds: Bounds<Pixels>,
        text: &str,
        window: &Window,
    ) -> Option<Bounds<Pixels>> {
        let width = self.shape_preedit(text, window).width;
        self.preedit_box(bounds, width)
    }

    pub fn paint_preedit(
        &self,
        bounds: Bounds<Pixels>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line = self.shape_preedit(text, window);
        let Some(area) = self.preedit_box(bounds, line.width) else {
            return;
        };
        let metrics = &self.metrics;
        let drop = metrics.baseline - baseline(metrics.line_height, line.ascent, line.descent);
        // The end stays in sight when there is no room for all of it.
        let origin = point(area.right() - line.width, area.top() + drop);
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            window.paint_quad(fill(area, black()));
            let height = metrics.line_height;
            // Fails only for a glyph that cannot be rasterized.
            let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
        });
    }

    fn shape_preedit(&self, text: &str, window: &Window) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: self.metrics.font.clone(),
            color: white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = self.metrics.font_size;
        window
            .text_system()
            .shape_line(text.to_string().into(), size, &[run], None)
    }

    /// As wide as the text, but not past the right edge of the grid.
    fn preedit_box(&self, bounds: Bounds<Pixels>, width: Pixels) -> Option<Bounds<Pixels>> {
        let cursor = self.screen.cursor.position?;
        let row = self.screen.rows.get(usize::from(cursor.row))?;
        let columns = row.columns();
        let grid = Grid {
            origin: bounds.origin,
            metrics: &self.metrics,
        };
        let cell = grid.bounds(grid.cells(cursor.column..cursor.column + 1, cursor.row.into()));
        let end = grid
            .bounds(grid.cells(0..columns, cursor.row.into()))
            .right();
        let width = width.clamp(px(1.), (end - cell.left()).max(px(1.)));
        Some(Bounds::new(cell.origin, size(width, cell.size.height)))
    }
}
