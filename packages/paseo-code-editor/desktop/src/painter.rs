//! Paints what shows of a document, in the order that the web editor's layers are
//! in: the selection, marked text, the text, the cursor, and over them the line
//! numbers and the scrollbars.

use std::ops::Range;

use gpui::{
    fill, outline, point, px, size, App, BorderStyle, Bounds, ContentMask, Pixels, Point,
    ShapedLine, Window,
};

use react_native_gpui::host_component::border_width;
use react_native_gpui::thin_scroll_bar::hover_color;

use crate::document::{BlockCursor, Document, Rect};
use crate::text::{color, paint_text};

/// CodeMirror's cursor is a border that starts half its width before its place.
const CURSOR_WIDTH: f32 = 1.2;
const CURSOR_OFFSET: f32 = 0.6;

/// What the document does not know about how it looks right now.
pub struct Scene {
    pub focused: bool,
    /// The cursor is in the visible half of its blinking.
    pub cursor_on: bool,
    /// How visible the scrollbars are, between 0 and 1.
    pub bars: f32,
    /// Whether the scrollbar whose thumb is under the pointer is the vertical one.
    pub active_bar: Option<bool>,
    /// The scrollbar over the text that grows, and how far it has.
    pub growing_bar: Option<(bool, f32)>,
    /// The text that an input method is composing.
    pub marked: Option<Range<usize>>,
    /// How far past its rounded place the editor begins.
    pub offset: Point<Pixels>,
}

struct Canvas<'w> {
    origin: Point<Pixels>,
    window: &'w mut Window,
    cx: &'w mut App,
}

impl Canvas<'_> {
    fn bounds(&self, rect: &Rect) -> Bounds<Pixels> {
        let width = (rect.right - rect.left).max(0.);
        let height = (rect.bottom - rect.top).max(0.);
        Bounds {
            origin: self.origin + point(px(rect.left), px(rect.top)),
            size: size(px(width), px(height)),
        }
    }

    fn fill(&mut self, rect: &Rect, argb: u32) {
        let bounds = self.bounds(rect);
        self.window.paint_quad(fill(bounds, color(argb)));
    }

    /// A line of one pixel around a box.
    fn outline(&mut self, rect: &Rect, argb: u32) {
        let line = border_width(1.);
        let around = Rect {
            left: rect.left - line,
            top: rect.top - line,
            right: rect.right + line,
            bottom: rect.bottom + line,
        };
        let bounds = self.bounds(&around);
        self.window
            .paint_quad(outline(bounds, color(argb), BorderStyle::Solid).border_widths(px(line)));
    }

    fn text(&mut self, line: &ShapedLine, x: f32, baseline: f32) {
        let x = f32::from(self.origin.x) + x;
        let baseline = f32::from(self.origin.y) + baseline;
        paint_text(line, x, baseline, self.window, self.cx);
    }

    fn clipped(&mut self, rect: &Rect, paint: impl FnOnce(&mut Canvas<'_>)) {
        let bounds = self.bounds(rect);
        let origin = self.origin;
        let cx = &mut *self.cx;
        self.window
            .with_content_mask(Some(ContentMask { bounds }), |window| {
                paint(&mut Canvas { origin, window, cx });
            });
    }
}

pub fn paint(
    document: &mut Document,
    scene: &Scene,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if document.face().is_none() {
        return;
    }
    let geometry = *document.geometry();
    let mut canvas = Canvas { origin, window, cx };
    let all = Rect {
        left: 0.,
        top: 0.,
        right: geometry.width,
        bottom: geometry.height,
    };
    let view = Rect {
        right: geometry.client_width,
        bottom: geometry.client_height,
        ..all
    };
    canvas.fill(&all, document.config().colors.background);
    canvas.clipped(&view, |canvas| {
        canvas.origin += scene.offset;
        paint_behind(document, canvas);
        document.paint_rows(|row| canvas.text(row.line, row.x, row.baseline));
        if let Some(marked) = &scene.marked {
            paint_composed(document, marked, canvas);
        }
        paint_cursors(document, scene, canvas);
        paint_numbers(document, canvas);
    });
    canvas.clipped(&all, |canvas| paint_bars(document, scene, canvas));
}

fn paint_behind(document: &mut Document, canvas: &mut Canvas<'_>) {
    let selection = document.config().colors.selection;
    for selected in document.selection.clone() {
        let rectangles = if document.config().editable {
            document.rectangles(selected.range())
        } else {
            document.text_rectangles(selected.range())
        };
        for rect in rectangles {
            canvas.fill(&rect, selection);
        }
    }
    let end = document.shown_end();
    for mark in document.marks.clone() {
        if mark.range.start > end {
            continue;
        }
        let style = document.config().marks.get(mark.style).copied();
        let style = style.unwrap_or_default();
        for rect in document.spans(&mark.range) {
            canvas.fill(&rect, style.background);
            if style.outline != 0 {
                canvas.outline(&rect, style.outline);
            }
        }
    }
}

/// Chromium underlines text being composed, a pixel short of both its ends.
fn paint_composed(document: &mut Document, marked: &Range<usize>, canvas: &mut Canvas<'_>) {
    let ink = document.palette().colors.first().copied();
    for rect in document.spans(marked) {
        let line = Rect {
            left: rect.left + 1.,
            top: rect.bottom - border_width(1.),
            right: rect.right - 1.,
            bottom: rect.bottom,
        };
        canvas.fill(&line, ink.unwrap_or(0xff00_0000));
    }
}

fn paint_cursors(document: &mut Document, scene: &Scene, canvas: &mut Canvas<'_>) {
    if !document.block_cursors.is_empty() {
        for cursor in document.block_cursors.clone() {
            paint_block(document, &cursor, scene, canvas);
        }
        return;
    }
    if !(scene.focused && scene.cursor_on && document.config().editable) {
        return;
    }
    let ink = document.config().colors.cursor;
    for selected in document.selection.clone() {
        let side = if selected.assoc == 0 {
            1
        } else {
            selected.assoc
        };
        if let Some(at) = document.coords_at(selected.head, side) {
            let left = at.left - CURSOR_OFFSET;
            let line = Rect {
                left,
                right: left + border_width(CURSOR_WIDTH),
                ..at
            };
            canvas.fill(&line, ink);
        }
    }
}

/// Vim's cursor: the character once more, on a box. Without focus only the
/// outline of the box.
fn paint_block(
    document: &mut Document,
    cursor: &BlockCursor,
    scene: &Scene,
    canvas: &mut Canvas<'_>,
) {
    let Some((at, letter)) = document.character_at(cursor.at) else {
        return;
    };
    let height = at.bottom - at.top;
    let rect = Rect {
        top: at.top + height * (1. - cursor.height),
        ..at
    };
    if !scene.focused {
        canvas.outline(&rect, cursor.color);
        return;
    }
    if !scene.cursor_on {
        return;
    }
    canvas.fill(&rect, cursor.color);
    if let Some((letter, baseline)) = letter.filter(|_| cursor.height == 1.) {
        canvas.text(&letter, at.left, baseline);
    }
}

fn paint_numbers(document: &mut Document, canvas: &mut Canvas<'_>) {
    let geometry = *document.geometry();
    if geometry.gutter == 0. {
        return;
    }
    let colors = document.config().colors.clone();
    let gutter = Rect {
        left: 0.,
        top: 0.,
        right: geometry.gutter - border_width(1.),
        bottom: geometry.client_height,
    };
    canvas.fill(
        &Rect {
            right: geometry.gutter,
            ..gutter
        },
        colors.background,
    );
    canvas.fill(
        &Rect {
            left: gutter.right,
            right: geometry.gutter,
            ..gutter
        },
        colors.border,
    );
    for (number, baseline) in document.numbers() {
        if let Some((line, x)) = document.number(number, colors.gutter) {
            canvas.text(&line, x, baseline);
        }
    }
}

fn paint_bars(document: &Document, scene: &Scene, canvas: &mut Canvas<'_>) {
    if scene.bars <= 0. {
        return;
    }
    let resting = document.config().colors.scrollbar;
    for vertical in [true, false] {
        let Some(bar) = document.bar(vertical) else {
            continue;
        };
        let argb = if document.classic_scrollbars() && scene.active_bar == Some(vertical) {
            hover_color(resting)
        } else {
            resting
        };
        let mut ink = color(argb);
        ink.a *= scene.bars;
        let expansion = match scene.growing_bar {
            Some((growing, expansion)) if growing == vertical => expansion,
            _ => 0.,
        };
        let bounds = canvas.bounds(&bar.painted(expansion));
        let radius = bounds.size.width.min(bounds.size.height) / 2.;
        canvas
            .window
            .paint_quad(fill(bounds, ink).corner_radii(radius));
    }
}
