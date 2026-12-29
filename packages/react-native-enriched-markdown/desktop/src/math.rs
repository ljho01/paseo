//! Formulas, laid out by the engine in `ratex` the way KaTeX and its style sheet
//! do, and drawn with KaTeX's fonts.

use crate::cache::TwoGenerations;
use crate::inline::{device_scale, Rect};
use gpui::{
    point, px, Bounds, FillOptions, FillRule, FontFallbacks, GlyphId, Hsla, PathBuilder, PathStyle,
    Pixels, Point, Window,
};
use ratex_font::{font_data, glyph, FontId};
use ratex_layout::{
    display_list, Base, DisplayItem, DisplayLine, FallbackFonts, FallbackText, LineBox, Page,
    Shape, Tag,
};
use ratex_types::{Color, PathCommand};
use react_native_gpui::host_component::TextFonts;
use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

/// KaTeX sets formulas this much larger than the text around them.
const FORMULA_SCALE: f64 = 1.21;

const FORMULA_CACHE_BYTES: usize = 2 * 1024 * 1024;

/// A formula at the size of one text. Its lengths are in physical pixels.
#[derive(Debug)]
pub struct Formula {
    pub lines: Vec<DisplayLine>,
    /// Stands at the right edge of the block.
    pub tag: Option<Tag>,
    /// How many equations it numbers.
    pub equations: u32,
    /// The line that text of this size makes, however low the formula is.
    pub row: LineBox,
    items: Vec<DisplayItem>,
    /// The glyphs of each [`Shape::Text`], by its place in `items`.
    texts: Vec<(usize, Vec<TextGlyph>)>,
    highlights: Vec<ratex_layout::Rect>,
}

impl PartialEq for Formula {
    /// One source at one size is one formula, so its address names it.
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

/// A glyph of a font that is not KaTeX's.
#[derive(Clone, Copy, Debug)]
struct TextGlyph {
    font: gpui::FontId,
    id: GlyphId,
    x: f32,
    y: f32,
    is_emoji: bool,
}

/// What shows instead of a formula.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// KaTeX cannot read it and shows its source in red.
    Error,
    /// KaTeX itself fails, and the source stays as it was written.
    Failure,
}

#[derive(PartialEq, Hash)]
struct FormulaKey<'a> {
    source: Cow<'a, str>,
    is_display: bool,
    size: u32,
    device_scale: u32,
    /// The equations with a number ahead of it.
    equations: u32,
}

type Outcome = Result<Arc<Formula>, Refusal>;

static FORMULAS: Mutex<TwoGenerations<FormulaKey<'static>, Outcome>> =
    Mutex::new(TwoGenerations::new(FORMULA_CACHE_BYTES));

/// The formula `source` writes, in display or text style, in text of `text_size`.
pub fn formula(source: &str, is_display: bool, text_size: f32, equations: u32) -> Outcome {
    let size = (f64::from(text_size) * FORMULA_SCALE) as f32;
    let device_scale = device_scale();
    let key = FormulaKey {
        source: Cow::Borrowed(source),
        is_display,
        size: size.to_bits(),
        device_scale: device_scale.to_bits(),
        equations,
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    let hash = hasher.finish();
    let lock = || FORMULAS.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(kept) = lock().get(hash, |kept| *kept == key) {
        return (*kept).clone();
    }
    let outcome = lay_out(&key, size, device_scale).map(Arc::new);
    let bytes = source.len() + outcome.as_ref().map_or(0, |formula| formula.bytes());
    let key = FormulaKey {
        source: Cow::Owned(source.to_string()),
        ..key
    };
    lock().insert(hash, key, Arc::new(outcome.clone()), bytes);
    outcome
}

fn lay_out(key: &FormulaKey, size: f32, device_scale: f32) -> Result<Formula, Refusal> {
    let fonts = OtherFonts {
        device_scale,
        system: OnceCell::new(),
        last: RefCell::default(),
    };
    let page = Page {
        font_size: f64::from(size),
        device_scale: f64::from(device_scale),
        fallback: &fonts,
        equations: Cell::new(key.equations),
    };
    let list = display_list(&key.source, key.is_display, &page).map_err(|error| {
        if error.is_internal {
            Refusal::Failure
        } else {
            Refusal::Error
        }
    })?;
    let texts = list.items.iter().enumerate();
    let texts = texts.filter_map(|(index, item)| match &item.shape {
        Shape::Text { text, size, .. } => Some((index, fonts.shape(text, *size).1)),
        _ => None,
    });
    Ok(Formula {
        texts: texts.collect(),
        lines: list.lines,
        tag: list.tag,
        equations: page.equations.get() - key.equations,
        row: LineBox::root(&page),
        items: list.items,
        highlights: list.texts,
    })
}

/// The fonts a browser takes for characters that KaTeX's lack.
struct OtherFonts {
    device_scale: f32,
    system: OnceCell<Option<gpui::WindowTextSystem>>,
    /// The last answer of [`Self::system_fonts`], and what it was for without its text.
    last: RefCell<Option<(FallbackText, Vec<gpui::FontId>)>>,
}

/// A glyph with the character it is for.
type Shaped = (char, gpui::FontId, gpui::ShapedGlyph);

impl OtherFonts {
    fn system(&self) -> Option<&gpui::WindowTextSystem> {
        let system = self.system.get_or_init(|| {
            let fonts = TextFonts::installed()?;
            // They come after KaTeX's own.
            katex_fonts(&fonts);
            Some(gpui::WindowTextSystem::new(fonts.system().clone()))
        });
        system.as_ref()
    }

    /// The width of `text` in a font size in physical pixels, and its glyphs from the start of its
    /// baseline.
    fn shape(&self, text: &FallbackText, size: f32) -> (Pixels, Vec<TextGlyph>) {
        let Some(system) = self.system() else {
            return (px(0.0), Vec::new());
        };
        let size = px(size / self.device_scale);
        let (line_width, glyphs) = shape_line(system, &text.text, text, size);
        let starts = glyphs.iter().map(|(_, _, glyph)| glyph.position.x);
        let ends = starts.skip(1).chain([line_width]);

        let mut x = px(0.0);
        let mut placed = Vec::with_capacity(glyphs.len());
        for (&(ch, mut font, ref glyph), end) in glyphs.iter().zip(ends) {
            let mut id = glyph.id;
            let mut width = end - glyph.position.x;
            if is_from_system(system, text, ch, glyph) {
                let fonts = self.system_fonts(system, text, size);
                let own = |font: &gpui::FontId| system.glyph_for_char(*font, ch);
                let first = fonts.iter().find_map(|font| Some((*font, own(font)?)));
                if let Some((first, own)) = first.filter(|(first, _)| *first != font) {
                    let advance = system.advance(first, size, ch);
                    width = advance.map_or(width, |advance| advance.width);
                    (font, id) = (first, own);
                }
            }
            // Chrome puts the stroke behind its sign, and not over it.
            let is_stroke = ch == '\u{338}';
            placed.push(TextGlyph {
                font,
                id,
                x: if is_stroke { x + width } else { x }.into(),
                y: glyph.position.y.into(),
                is_emoji: glyph.is_emoji,
            });
            x += width;
        }
        (x, placed)
    }

    /// The fonts for what none of the named ones has. Chrome asks the system for one at a time, by
    /// the first letter that is missing or else the first sign, and takes all from it that it has.
    fn system_fonts(
        &self,
        system: &gpui::WindowTextSystem,
        text: &FallbackText,
        size: Pixels,
    ) -> Vec<gpui::FontId> {
        let key = FallbackText {
            text: Default::default(),
            ..text.clone()
        };
        if let Some((last, fonts)) = &*self.last.borrow() {
            if *last == key {
                return fonts.clone();
            }
        }
        let (_, mut left) = shape_line(system, &text.missing, text, size);
        left.retain(|(ch, _, glyph)| is_from_system(system, text, *ch, glyph));
        // Chinese and Japanese punctuation counts as well.
        let is_letter = |ch: char| ch.is_alphabetic() || ('\u{3001}'..='\u{301F}').contains(&ch);
        let mut fonts = Vec::new();
        while let Some(&(_, font, _)) = left.iter().find(|(ch, ..)| is_letter(*ch)).or(left.first())
        {
            fonts.push(font);
            left.retain(|(ch, own, _)| *own != font && system.glyph_for_char(font, *ch).is_none());
        }
        *self.last.borrow_mut() = Some((key, fonts.clone()));
        fonts
    }
}

/// The fonts that the style sheet names after KaTeX's. Chrome ends any list with Times.
fn next_fonts(text: &FallbackText) -> &'static [&'static str] {
    if text.is_last_font {
        &["Times"]
    } else {
        &["Times New Roman", "Times"]
    }
}

fn next_font(text: &FallbackText, family: &'static str) -> gpui::Font {
    gpui::Font {
        family: family.into(),
        ..katex_font(text.font)
    }
}

/// Whether no named font has a character.
fn is_from_system(
    system: &gpui::WindowTextSystem,
    text: &FallbackText,
    ch: char,
    shaped: &gpui::ShapedGlyph,
) -> bool {
    let has = |family: &&'static str| {
        let font = system.resolve_font(&next_font(text, family));
        system.glyph_for_char(font, ch).is_some()
    };
    let is_named = glyph(text.font, ch).is_some() || next_fonts(text).iter().any(has);
    !is_named && !shaped.is_emoji
}

/// Shapes `line` in the fonts of `text`.
fn shape_line(
    system: &gpui::WindowTextSystem,
    line: &str,
    text: &FallbackText,
    size: Pixels,
) -> (Pixels, Vec<Shaped>) {
    let next = next_fonts(text);
    let mut font = katex_font(text.font);
    let names = next.iter().map(|family| family.to_string());
    font.fallbacks = Some(FontFallbacks::from_fonts(names.collect()));
    let next_font = next_font(text, next[0]);

    let mut shaped = String::with_capacity(line.len());
    let mut runs: Vec<gpui::TextRun> = Vec::new();
    for ch in line.chars() {
        let from = shaped.len();
        // The next font has only the parts of these, and Chrome puts them together.
        let sign = match ch {
            '≢' => Some('≡'),
            '≉' => Some('≈'),
            _ => None,
        };
        shaped.push(sign.unwrap_or(ch));
        shaped.extend(sign.map(|_| '\u{338}'));
        let font = if sign.is_some() { &next_font } else { &font };
        let len = shaped.len() - from;
        match runs.last_mut().filter(|run| run.font == *font) {
            Some(run) => run.len += len,
            None => runs.push(gpui::TextRun {
                len,
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }),
        }
    }
    let line = system.layout_line(&shaped, size, &runs, None);
    let glyphs = line.runs.iter().flat_map(|run| {
        run.glyphs.iter().map(|glyph| {
            let ch = shaped[glyph.index..].chars().next().unwrap_or_default();
            (ch, run.font_id, glyph.clone())
        })
    });
    (line.width, glyphs.collect())
}

impl FallbackFonts for OtherFonts {
    fn advance(&self, text: &FallbackText, size: f64) -> f64 {
        f64::from(self.shape(text, size as f32).0) * f64::from(self.device_scale)
    }
}

/// The font as KaTeX's style sheet asks for it.
fn katex_font(font: FontId) -> gpui::Font {
    let (family, style) = font.as_str().split_once('-').unwrap_or_default();
    let mut font = gpui::font(format!("KaTeX_{family}"));
    if style.contains("Bold") {
        font = font.bold();
    }
    if style.contains("Italic") {
        font = font.italic();
    }
    font
}

/// KaTeX's fonts in the text system, in the order of [`FontId`].
fn katex_fonts(fonts: &TextFonts) -> &'static [gpui::FontId] {
    static FONTS: OnceLock<Vec<gpui::FontId>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let bytes = FontId::ALL.map(|font| Cow::Borrowed(font_data(font)));
        if let Err(error) = fonts.system().add_fonts(bytes.into()) {
            log::warn!("could not add the formula fonts: {error:#}");
        }
        let resolve = |font| fonts.system().resolve_font(&katex_font(font));
        FontId::ALL.map(resolve).into()
    })
}

impl Formula {
    fn bytes(&self) -> usize {
        let glyphs = self.texts.iter().map(|(_, glyphs)| glyphs.len());
        std::mem::size_of::<Self>()
            + std::mem::size_of_val(&self.items[..])
            + std::mem::size_of_val(&self.highlights[..])
            + glyphs.sum::<usize>() * std::mem::size_of::<TextGlyph>()
    }

    /// What a browser highlights of a part, from the left end of its baseline: every text for
    /// itself, as high as the line it is in.
    pub fn highlights(&self, base: &Base) -> impl Iterator<Item = Rect> + '_ {
        let points = 1.0 / device_scale();
        self.highlights[base.texts.clone()]
            .iter()
            .map(move |text| Rect {
                x: text.x * points,
                y: text.y * points,
                width: text.width * points,
                height: text.height * points,
            })
    }

    /// Paints a part with the left end of its baseline at `origin`.
    pub fn paint(&self, base: &Base, origin: Point<Pixels>, color: Hsla, window: &mut Window) {
        let pen = Pen {
            formula: self,
            origin,
            color,
            device_scale: device_scale(),
            paths: RefCell::default(),
        };
        pen.paint(base.items.clone(), window);
    }
}

struct Pen<'a> {
    formula: &'a Formula,
    origin: Point<Pixels>,
    /// Of the text around the formula.
    color: Hsla,
    device_scale: f32,
    /// Where it painted paths.
    paths: RefCell<Vec<Bounds<Pixels>>>,
}

impl Pen<'_> {
    fn paint(&self, items: Range<usize>, window: &mut Window) {
        let Some(fonts) = TextFonts::installed() else {
            return;
        };
        let fonts = katex_fonts(&fonts);
        let first = items.start;
        let mut last_image: Option<(Bounds<Pixels>, Hsla)> = None;
        for (index, item) in self.formula.items[items].iter().enumerate() {
            let color = item.color.map_or(self.color, hsla);
            match &item.shape {
                Shape::Glyph {
                    x,
                    y,
                    rise,
                    size,
                    font,
                    id,
                    ..
                } => {
                    let glyph = TextGlyph {
                        font: fonts[*font as usize],
                        id: GlyphId(u32::from(*id)),
                        x: 0.0,
                        y: 0.0,
                        is_emoji: false,
                    };
                    self.glyph(&glyph, self.text_start(*x, *y, *rise), *size, color, window);
                }
                Shape::Text {
                    x, y, rise, size, ..
                } => {
                    let start = self.text_start(*x, *y, *rise);
                    let texts = &self.formula.texts;
                    let text = texts.binary_search_by_key(&(first + index), |text| text.0);
                    for glyph in text.map_or(&[][..], |text| &texts[text].1) {
                        self.glyph(glyph, start, *size, color, window);
                    }
                }
                Shape::Line {
                    x,
                    y,
                    width,
                    thickness,
                    is_dashed,
                } => {
                    let bounds = self.snapped(ratex_layout::Rect {
                        x: *x,
                        y: y - thickness,
                        width: *width,
                        height: *thickness,
                    });
                    self.line(bounds, *is_dashed, color, window);
                }
                Shape::Separator {
                    x,
                    top,
                    height,
                    thickness,
                    is_dashed,
                } => {
                    let bounds = self.snapped(ratex_layout::Rect {
                        x: x - thickness,
                        y: *top,
                        width: *thickness,
                        height: *height,
                    });
                    self.line(bounds, *is_dashed, color, window);
                }
                Shape::Rule(rect) => window.paint_quad(gpui::fill(self.snapped(*rect), color)),
                Shape::Frame {
                    rect,
                    background,
                    border,
                    is_angle,
                } => {
                    let border = self.points(*border);
                    let background = background.map_or(gpui::transparent_black(), hsla);
                    let mut frame = gpui::quad(
                        self.snapped(*rect),
                        px(0.0),
                        background,
                        border,
                        color,
                        Default::default(),
                    );
                    if *is_angle {
                        frame.border_widths.left = px(0.0);
                        frame.border_widths.bottom = px(0.0);
                    }
                    window.paint_quad(frame);
                }
                Shape::Strokes {
                    rect,
                    thickness,
                    rises,
                    falls,
                } => {
                    let room = self.snapped(*rect);
                    let size = gpui::size(self.points(rect.width), self.points(rect.height));
                    let image = Bounds::new(room.origin, size);
                    let mut stroke = PathBuilder::stroke(self.points(*thickness));
                    if *rises {
                        stroke.move_to(image.bottom_left());
                        stroke.line_to(image.top_right());
                    }
                    if *falls {
                        stroke.move_to(image.origin);
                        stroke.line_to(image.bottom_right());
                    }
                    self.path(stroke, room, color, window);
                }
                Shape::Image {
                    rect,
                    path,
                    view_box,
                    fit,
                } => {
                    let room = self.snapped(*rect);
                    let mut clip = room;
                    // The parts of a brace overlap by a part of a pixel, which gets no darker.
                    if let Some((last, last_color)) = last_image.replace((room, color)) {
                        let is_same_row = last.top() == room.top() && last_color == color;
                        if is_same_row && (room.left()..room.right()).contains(&last.right()) {
                            clip = Bounds::from_corners(last.top_right(), room.bottom_right());
                        }
                    }
                    // Chrome fits an image into its box before it moves that to a whole pixel.
                    let at_zero = ratex_layout::Rect {
                        x: 0.0,
                        y: 0.0,
                        ..*rect
                    };
                    let place = fit.place(*view_box, at_zero);
                    self.image(path, place, room.origin, clip, color, window);
                }
            }
        }
    }

    fn points(&self, pixels: f32) -> Pixels {
        px(pixels / self.device_scale)
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(self.points(x), self.points(y))
    }

    /// The nearest whole physical pixel, which is where Chrome puts the edges of a box.
    fn snap(&self, at: Point<Pixels>) -> Point<Pixels> {
        at.map(|at| {
            // All places are 64ths of a pixel. In points that is not exact at every zoom, and one
            // in the middle of a pixel would go to either side.
            let pixels = (f32::from(at) * self.device_scale * 64.0).round() / 64.0;
            px(pixels.round() / self.device_scale)
        })
    }

    /// Where text starts whose line has its top `rise` above y, at a whole pixel in Chrome.
    fn text_start(&self, x: f32, y: f32, rise: f32) -> Point<Pixels> {
        let line = self.at(x, y - rise);
        point(line.x, self.snap(line).y + self.points(rise))
    }

    fn snapped(&self, rect: ratex_layout::Rect) -> Bounds<Pixels> {
        let end = self.at(rect.x + rect.width, rect.y + rect.height);
        Bounds::from_corners(self.snap(self.at(rect.x, rect.y)), self.snap(end))
    }

    fn glyph(
        &self,
        glyph: &TextGlyph,
        start: Point<Pixels>,
        size: f32,
        color: Hsla,
        window: &mut Window,
    ) {
        let at = start + point(px(glyph.x), px(glyph.y));
        let size = self.points(size);
        let painted = if glyph.is_emoji {
            window.paint_emoji(at, glyph.font, glyph.id, size)
        } else {
            window.paint_glyph(at, glyph.font, glyph.id, size, color)
        };
        if let Err(error) = painted {
            log::warn!("could not paint a formula glyph: {error:#}");
        }
    }

    fn line(&self, bounds: Bounds<Pixels>, is_dashed: bool, color: Hsla, window: &mut Window) {
        if !is_dashed {
            window.paint_quad(gpui::fill(bounds, color));
            return;
        }
        let is_vertical = bounds.size.height > bounds.size.width;
        let pixels = bounds.size.map(|side| f32::from(side) * self.device_scale);
        let (length, thickness) = if is_vertical {
            (pixels.height, pixels.width)
        } else {
            (pixels.width, pixels.height)
        };
        let visible = window.content_mask().bounds;
        let mut fill = PathBuilder::fill();
        for dash in dashes(length, thickness) {
            let [from, to] = [dash.start, dash.end].map(|at| self.points(at));
            let mut dash = bounds;
            if is_vertical {
                dash.origin.y += from;
                dash.size.height = to - from;
            } else {
                dash.origin.x += from;
                dash.size.width = to - from;
            }
            // The time for a path grows with the square of the dashes beside each other.
            if !dash.intersects(&visible) {
                continue;
            }
            fill.move_to(dash.origin);
            fill.line_to(dash.top_right());
            fill.line_to(dash.bottom_right());
            fill.line_to(dash.bottom_left());
            fill.close();
        }
        self.path(fill, bounds, color, window);
    }

    /// Fills the path of an image that has its corner at `origin`.
    fn image(
        &self,
        path: &[PathCommand],
        ([scale_x, scale_y], [left, top]): ([f32; 2], [f32; 2]),
        origin: Point<Pixels>,
        clip: Bounds<Pixels>,
        color: Hsla,
        window: &mut Window,
    ) {
        // A sample can be less than a thousandth of a pixel from an edge, so the place of a point
        // is rounded once.
        let along = |start: Pixels, offset: f32, scale: f32, at: f32| {
            let pixels = f64::from(offset) + f64::from(at) * f64::from(scale);
            px((f64::from(start) + pixels / f64::from(self.device_scale)) as f32)
        };
        let place = |[x, y]: [f32; 2]| {
            let x = along(origin.x, left, scale_x, x);
            point(x, along(origin.y, top, scale_y, y))
        };
        let scale = scale_x.max(scale_y);
        // The curves are lines by then, and points move by as much as half of this.
        let options = FillOptions::tolerance(0.001).with_fill_rule(FillRule::NonZero);
        let mut fill = PathBuilder::fill().with_style(PathStyle::Fill(options));
        let mut last = [0.0; 2];
        for command in path {
            match *command {
                PathCommand::MoveTo { x, y } => {
                    last = [x, y];
                    fill.move_to(place(last));
                }
                PathCommand::LineTo { x, y } => {
                    last = [x, y];
                    fill.line_to(place(last));
                }
                PathCommand::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    let curve = [last, [x1, y1], [x2, y2], [x, y]];
                    flatten(curve, scale, |at| fill.line_to(place(at)));
                    last = curve[3];
                }
                PathCommand::Close => fill.close(),
            }
        }
        self.path(fill, clip, color, window);
    }

    /// Paints what of a path is in `room`, whose edges are at whole pixels.
    fn path(&self, path: PathBuilder, room: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        let Ok(mut path) = path.build() else {
            return;
        };
        // Only pixels whose middle is in these bounds are painted, which are those of its points.
        path.bounds = room;
        let paint = |window: &mut Window| {
            let mask = gpui::ContentMask { bounds: room };
            window.with_content_mask(Some(mask), |window| window.paint_path(path, color));
        };
        let mut paths = self.paths.borrow_mut();
        // GPUI paints the pixels that two paths of one layer share twice, as in a root in a root.
        if paths.iter().any(|other| other.intersects(&room)) {
            window.paint_layer(room, paint);
        } else {
            paint(window);
        }
        paths.push(room);
    }
}

/// Divides a curve into lines as Skia does, which shows at the size of an arrow head: by Wang's
/// formula for an error of a quarter of a pixel, rounded up to a power of two.
fn flatten(curve: [[f32; 2]; 4], scale: f32, mut line_to: impl FnMut([f32; 2])) {
    let [a, b, c, d] = curve;
    let bend = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (p[0] - 2.0 * q[0] + r[0]).hypot(p[1] - 2.0 * q[1] + r[1])
    };
    let most = bend(a, b, c).max(bend(b, c, d)) * scale;
    let count = ((3.0 * most).sqrt().ceil() as u32)
        .clamp(1, 1024)
        .next_power_of_two();
    for index in 1..=count {
        let t = index as f32 / count as f32;
        let mix = |p: [f32; 2], q: [f32; 2]| [0, 1].map(|axis| p[axis] + (q[axis] - p[axis]) * t);
        let (ab, bc, cd) = (mix(a, b), mix(b, c), mix(c, d));
        line_to(mix(mix(ab, bc), mix(bc, cd)));
    }
}

/// The dashes Chrome divides a dashed border into, in physical pixels.
fn dashes(length: f32, thickness: f32) -> impl Iterator<Item = Range<f32>> {
    let (dash, gap) = if thickness >= 3.0 {
        (2.0 * thickness, thickness)
    } else {
        (3.0 * thickness, 2.0 * thickness)
    };
    // As many as leave the gaps closest to what they should be.
    let fewest = ((length + gap) / (dash + gap)).floor();
    let gap_between = |count: f32| (length - count * dash) / (count - 1.0);
    let (wide, narrow) = (gap_between(fewest), gap_between(fewest + 1.0));
    let is_wide = narrow <= 0.0 || (wide - gap).abs() < (narrow - gap).abs();
    let (count, gap) = if thickness <= 0.0 {
        // The line beside an array without rows has no length, and its width is taken for that.
        (0.0, 0.0)
    } else if fewest < 1.0 {
        (1.0, 0.0)
    } else if is_wide {
        (fewest, wide)
    } else {
        (fewest + 1.0, narrow)
    };
    (0..count as u32).map(move |index| {
        let start = if index == 0 {
            0.0
        } else {
            index as f32 * (dash + gap)
        };
        start..(start + dash).min(length)
    })
}

fn hsla(color: Color) -> Hsla {
    gpui::rgba(u32::from_be_bytes([color.r, color.g, color.b, color.a])).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_out_a_formula_and_keeps_it() {
        let fraction = formula(r"\frac{a+b}{c}", false, 16.0, 0).expect("a formula");
        let line = &fraction.lines[0];
        assert!(line.bases[0].width > 0.5 && line.above > 0.5 && line.below > 0.1);
        let again = formula(r"\frac{a+b}{c}", false, 16.0, 0).expect("a formula");
        assert!(Arc::ptr_eq(&fraction, &again));
        let display = formula(r"\frac{a+b}{c}", true, 16.0, 0).expect("a formula");
        assert!(display.lines[0].above > line.above);
    }

    #[test]
    fn a_broken_formula_is_refused() {
        let refusal = formula(r"\frac{a", false, 16.0, 0).err();
        assert_eq!(refusal, Some(Refusal::Error));
    }

    #[test]
    fn an_unknown_command_is_red_in_its_formula() {
        let formula = formula(r"\ce{H}", false, 16.0, 0).expect("a formula");
        let red = Color::parse("#cc0000");
        let is_red: Vec<_> = formula.items.iter().map(|item| item.color == red).collect();
        assert_eq!(is_red, [true, true, true, false]);
    }

    #[test]
    fn a_dashed_line_has_a_dash_at_both_ends() {
        let short: Vec<_> = dashes(18.0, 1.0).collect();
        assert_eq!(short, [0.0..3.0, 5.0..8.0, 10.0..13.0, 15.0..18.0]);
        let wider: Vec<_> = dashes(16.5, 1.0).collect();
        assert_eq!(wider, [0.0..3.0, 4.5..7.5, 9.0..12.0, 13.5..16.5]);
        assert_eq!(dashes(2.0, 1.0).collect::<Vec<_>>(), [0.0..2.0]);
        assert_eq!(dashes(1.0, 0.0).count(), 0);
    }
}
