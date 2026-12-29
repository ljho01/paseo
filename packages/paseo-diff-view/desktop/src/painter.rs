//! Paints the part of a drawing that shows. It keeps to what the web surface
//! paints on its canvas (`app/src/git/diff-document/paint.web.ts`).

use std::collections::HashMap;
use std::ops::Range;

use gpui::{
    fill, point, px, size, App, Bounds, ContentMask, Font, Pixels, Point, ShapedLine, SharedString,
    TransformationMatrix, Window, WindowTextSystem,
};

use crate::drawing::{Cell, Change, Drawing, File, Row, Title};
use crate::text::{code_font, color, interface_font, paint_text, shape, shape_plain};

/// From the line at the edge of the gutter to the code.
const CODE_INSET: f32 = 8.;
/// From the end of a line number to the line at the edge of the gutter.
const NUMBER_INSET: f32 = 7.;
/// Where a line of code has its baseline, in line heights from its top.
const BASELINE: f32 = 0.78;
const SELECTION_OPACITY: f32 = 0.45;

const HEADER_LEFT: f32 = 12.;
const HEADER_RIGHT: f32 = 8.;
/// A header's text and icon are centered in this much of it.
const HEADER_CONTENT_HEIGHT: f32 = 28.;
const HEADER_GAP: f32 = 4.;
const ICON_SIZE: f32 = 14.;
const ICON_GAP: f32 = 8.;
const ELLIPSIS: &str = "…";

/// A rectangle behind selected text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Highlight {
    pub file: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// What it is clipped to.
    pub left: f32,
    pub right: f32,
}

pub struct Fonts {
    pub code: Font,
    pub header: Font,
}

impl Fonts {
    pub fn of(drawing: &Drawing, system: &WindowTextSystem) -> Fonts {
        Fonts {
            code: code_font(&drawing.code.family, system),
            header: interface_font(&drawing.header.family, system),
        }
    }
}

pub struct Scene<'a> {
    pub drawing: &'a Drawing,
    pub fonts: &'a Fonts,
    /// How far each file is scrolled sideways, by its path.
    pub offsets: &'a HashMap<String, f32>,
    pub selection: &'a [Highlight],
    pub active_file: Option<usize>,
}

/// The document on the window's pixels.
struct Canvas<'w> {
    origin: Point<Pixels>,
    scale: f32,
    window: &'w mut Window,
    cx: &'w mut App,
}

impl Canvas<'_> {
    /// The nearest whole device pixel.
    fn y(&self, y: f32) -> Pixels {
        px(((f32::from(self.origin.y) + y) * self.scale).round() / self.scale)
    }

    fn x(&self, x: f32) -> Pixels {
        self.origin.x + px(x)
    }

    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(self.x(x), self.y(y)),
            size: size(px(width.max(0.)), px(height.max(0.))),
        }
    }

    fn fill(&mut self, bounds: Bounds<Pixels>, argb: u32) {
        self.window.paint_quad(fill(bounds, color(argb)));
    }

    fn text(&mut self, line: &ShapedLine, x: f32, baseline: f32) {
        let (x, baseline) = (self.x(x), self.y(baseline));
        paint_text(line, x, baseline, self.window, self.cx);
    }

    fn clipped(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Canvas)) {
        let (origin, scale) = (self.origin, self.scale);
        let cx = &mut *self.cx;
        self.window
            .with_content_mask(Some(ContentMask { bounds }), |window| {
                paint(&mut Canvas {
                    origin,
                    scale,
                    window,
                    cx,
                })
            });
    }
}

impl Scene<'_> {
    /// Paints with the document's top left corner at the origin of `bounds`.
    pub fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let shown = window.content_mask().bounds.intersect(&bounds);
        if shown.is_empty() {
            return;
        }
        let top = f32::from(shown.top() - bounds.top());
        let bottom = f32::from(shown.bottom() - bounds.top());
        let mut canvas = Canvas {
            origin: bounds.origin,
            scale: window.scale_factor(),
            window,
            cx,
        };
        canvas.clipped(shown, |canvas| {
            canvas.fill(shown, self.drawing.colors.surface);
            for row in self.drawing.rows_between(top, bottom) {
                self.paint_row(row, canvas);
            }
            let files = self.drawing.files_between(top, bottom);
            for file in &self.drawing.files[files.clone()] {
                if !file.collapsed {
                    let edge = canvas.rect(0., file.bottom - 1., self.drawing.width, 1.);
                    canvas.fill(edge, self.drawing.colors.border);
                }
            }
            for index in files {
                self.paint_header(index, self.drawing.files[index].top, canvas);
            }
            self.paint_selection(top..bottom, canvas);
            if let Some((index, y)) = self.drawing.pinned_header(top) {
                self.paint_header(index, y, canvas);
            }
        });
    }

    fn offset(&self, file: &File) -> f32 {
        self.offsets.get(&file.path).copied().unwrap_or(0.)
    }

    fn paint_row(&self, row: &Row, canvas: &mut Canvas) {
        let drawing = self.drawing;
        if let Some(status) = &row.status {
            let label = row.label.get_or_init(|| {
                self.code(
                    status.clone(),
                    drawing.colors.foreground_muted,
                    canvas.window,
                )
            });
            canvas.text(label, HEADER_LEFT, row.top + drawing.line_height + 6.);
            return;
        }
        let Some(file) = drawing.files.get(row.file) else {
            return;
        };
        let width = drawing.width / row.cells.len().max(1) as f32;
        for (index, cell) in row.cells.iter().enumerate() {
            let x = index as f32 * width;
            let background = cell
                .as_ref()
                .map_or(drawing.colors.surface, |cell| cell.background);
            let text_height = row.height - row.review_height;
            canvas.fill(canvas.rect(x, row.top, width, text_height), background);
            if let Some(cell) = cell {
                self.paint_cell(cell, row, file, x, width, canvas);
            }
        }
    }

    fn paint_cell(
        &self,
        cell: &Cell,
        row: &Row,
        file: &File,
        x: f32,
        width: f32,
        canvas: &mut Canvas,
    ) {
        let drawing = self.drawing;
        let gutter = x + file.gutter_width;
        canvas.fill(
            canvas.rect(gutter, row.top, 1., row.height),
            drawing.colors.border,
        );
        let first_baseline = row.top + drawing.line_height * BASELINE;
        if let Some(number) = &cell.number {
            let label = cell
                .label
                .get_or_init(|| self.code(number.clone(), cell.number_color, canvas.window));
            let label_x = gutter - NUMBER_INSET - f32::from(label.width());
            canvas.text(label, label_x, first_baseline);
        }

        let left = gutter + CODE_INSET;
        let code_width = x + width - left;
        let offset = self.offset(file);
        let area = canvas.rect(left, row.top, code_width, row.height - row.review_height);
        canvas.clipped(area, |canvas| {
            for (index, fragment) in cell.fragments.iter().enumerate() {
                let baseline = first_baseline + index as f32 * drawing.line_height;
                for piece in fragment.pieces_between(offset, offset + code_width) {
                    let line = piece.shaped.get_or_init(|| {
                        shape(
                            piece.text.clone(),
                            &self.fonts.code,
                            drawing.code.size,
                            &piece.colors,
                            canvas.window.text_system(),
                        )
                    });
                    canvas.text(line, left + piece.x - offset, baseline);
                }
            }
        });
    }

    fn code(&self, text: String, argb: u32, window: &Window) -> ShapedLine {
        let size = self.drawing.code.size;
        shape_plain(text, &self.fonts.code, size, argb, window.text_system())
    }

    fn paint_selection(&self, shown: Range<f32>, canvas: &mut Canvas) {
        let height = self.drawing.line_height;
        let tint = color(self.drawing.colors.selection).opacity(SELECTION_OPACITY);
        for highlight in self.selection {
            let below = highlight.y >= shown.end;
            if below || highlight.y + height <= shown.start {
                continue;
            }
            let Some(file) = self.drawing.files.get(highlight.file) else {
                continue;
            };
            let x = highlight.x - self.offset(file);
            let left = x.max(highlight.left);
            let right = (x + highlight.width).min(highlight.right);
            if right > left {
                let bounds = canvas.rect(left, highlight.y, right - left, height);
                canvas.window.paint_quad(fill(bounds, tint));
            }
        }
    }

    /// Paints a file's header with its top at `y`.
    fn paint_header(&self, index: usize, y: f32, canvas: &mut Canvas) {
        let drawing = self.drawing;
        let colors = &drawing.colors;
        let file = &drawing.files[index];
        if file.header_height <= 0. {
            return;
        }
        let surface = if self.active_file == Some(index) {
            colors.header_active_surface
        } else {
            colors.header_surface
        };
        canvas.fill(
            canvas.rect(0., y, drawing.width, file.header_height),
            surface,
        );
        canvas.fill(
            canvas.rect(0., y + file.header_height - 1., drawing.width, 1.),
            colors.header_border,
        );

        let icon_x = drawing.width - HEADER_RIGHT - ICON_SIZE;
        let icon_y = y + (HEADER_CONTENT_HEIGHT - ICON_SIZE) / 2.;
        let icon = canvas.rect(icon_x, icon_y, ICON_SIZE, ICON_SIZE);
        paint_icon(file.change, icon, drawing, canvas);

        let title = file
            .title
            .get_or_init(|| self.title(file, canvas.window.text_system()));
        let center = y + HEADER_CONTENT_HEIGHT / 2.;
        let stats = self.centered_baseline(center, drawing.header.stat_size, canvas.window);
        let deletions_x = icon_x - ICON_GAP - f32::from(title.deletions.width());
        let additions_x = deletions_x - HEADER_GAP - f32::from(title.additions.width());
        canvas.text(&title.additions, additions_x, stats);
        canvas.text(&title.deletions, deletions_x, stats);

        let baseline = self.centered_baseline(center, drawing.header.size, canvas.window);
        canvas.text(&title.name, HEADER_LEFT, baseline);
        if let Some(directory) = &title.directory {
            let x = HEADER_LEFT + f32::from(title.name.width()) + HEADER_GAP;
            canvas.text(directory, x, baseline);
        }
    }

    fn title(&self, file: &File, system: &WindowTextSystem) -> Title {
        let header = &self.drawing.header;
        let colors = &self.drawing.colors;
        let font = &self.fonts.header;
        let stat =
            |text: &str, argb| shape_plain(text.to_string(), font, header.stat_size, argb, system);
        let additions = stat(&file.additions, colors.added);
        let deletions = stat(&file.deletions, colors.deleted);
        let stats = f32::from(additions.width()) + HEADER_GAP + f32::from(deletions.width());
        let right = self.drawing.width - HEADER_RIGHT - ICON_SIZE - ICON_GAP - stats;
        let available = (right - HEADER_LEFT).max(0.);

        let fitted = |text: &str, argb, room| fit(text, font, header.size, argb, room, system);
        // The name comes first; the directory gets what is left.
        let name = fitted(&file.name, colors.foreground, available);
        let room = available - f32::from(name.width()) - HEADER_GAP;
        let directory = (!file.directory.is_empty() && room > 0.)
            .then(|| fitted(&file.directory, colors.foreground_muted, room));
        Title {
            name,
            directory,
            additions,
            deletions,
        }
    }

    /// The baseline that centers the ink of a capital and a descender.
    fn centered_baseline(&self, center: f32, size: f32, window: &Window) -> f32 {
        let system = window.text_system();
        let font = system.resolve_font(&self.fonts.header);
        let (mut ascent, mut descent) = (0_f32, 0_f32);
        for character in ['M', 'g'] {
            if let Ok(ink) = system.typographic_bounds(font, px(size), character) {
                ascent = ascent.max(f32::from(ink.bottom()));
                descent = descent.max(-f32::from(ink.top()));
            }
        }
        center + (ascent - descent) / 2. + 1.
    }
}

/// `text`, or as much of its start as fits in `room` with an ellipsis.
fn fit(
    text: &str,
    font: &Font,
    size: f32,
    argb: u32,
    room: f32,
    system: &WindowTextSystem,
) -> ShapedLine {
    let shaped = |text: String| shape_plain(text, font, size, argb, system);
    let fits = |line: &ShapedLine| f32::from(line.width()) <= room;
    let whole = shaped(text.to_string());
    if fits(&whole) {
        return whole;
    }
    let ends: Vec<usize> = text.char_indices().map(|(index, _)| index).collect();
    let cut = |characters: usize| shaped(format!("{}{ELLIPSIS}", &text[..ends[characters]]));
    let mut best = cut(0);
    if !fits(&best) {
        return shaped(String::new());
    }
    let (mut low, mut high) = (0, ends.len() - 1);
    while low < high {
        let middle = (low + high).div_ceil(2);
        let line = cut(middle);
        if fits(&line) {
            low = middle;
            best = line;
        } else {
            high = middle - 1;
        }
    }
    best
}

fn paint_icon(change: Change, bounds: Bounds<Pixels>, drawing: &Drawing, canvas: &mut Canvas) {
    let colors = &drawing.colors;
    let (name, argb, mark) = match change {
        Change::Added => ("added", colors.added, "M8 12h8M12 8v8"),
        Change::Deleted => ("deleted", colors.deleted, "M8 12h8"),
        Change::Modified => ("modified", colors.modified, "M12 12h.01"),
    };
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' \
         stroke='#000' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'>\
         <rect x='3' y='3' width='18' height='18' rx='2'/><path d='{mark}'/></svg>"
    );
    // The renderer keeps the picture under this name.
    let path = SharedString::from(format!("paseo-diff-view/{name}.svg"));
    let _ = canvas.window.paint_svg(
        bounds,
        path,
        Some(svg.as_bytes()),
        TransformationMatrix::unit(),
        color(argb),
        canvas.cx,
    );
}
