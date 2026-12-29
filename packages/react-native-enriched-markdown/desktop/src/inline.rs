//! The text of one block, set the way a browser sets it.
//!
//! The renderer's own paragraphs give every row of a text one height and paint a
//! background over whole rows. Markdown needs what CSS does instead: a row is as
//! tall as the inline boxes on it ask for, an inline code chip has padding and
//! corners and is sliced where it wraps, and a picture or a formula sits on the
//! baseline between words. This module shapes text with the renderer's fonts and
//! does the rest itself: where a row may break, how tall it is, what is painted
//! where, and which character a point is on.
//!
//! Offsets are bytes into [`InlineText::text`]. Lengths are in DIPs; ascents,
//! descents and half leadings are rounded to device pixels, as Blink rounds them.

use crate::cache::TwoGenerations;
use crate::image_source::ImageSource;
use crate::line_break::break_offsets;
use crate::math::Formula;
use crate::model::AstNode;
use gpui::{FontId, GlyphId, Pixels, TextRun};
use ratex_layout::Base;
use react_native_gpui::host_component::{
    border_width, browser_length, browser_width, decoration_thickness, descender_reach,
    device_font_size, underline_offset, visual_order, TextFonts, TextLevels,
};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use unicode_segmentation::UnicodeSegmentation as _;

/// Holds the place of an [`Atom`] in the text.
pub const ATOM: char = '\u{fffc}';

/// Columns between tab stops, the CSS default.
const TAB_SIZE: f32 = 8.0;

/// Shaped text kept for the next layout, by the bytes it takes.
const SHAPE_CACHE_BYTES: usize = 8 * 1024 * 1024;
const LAYOUT_CACHE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// The box inline code is drawn in. It has a border one point wide.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// Tells one code span from the next one it touches.
    pub id: u32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub radius: f32,
    pub background: u32,
    pub border_color: u32,
}

impl Chip {
    /// The room between the text and the ends of the chip, its border included.
    fn inset_x(&self) -> f32 {
        browser_length(self.pad_x) + border_width(1.0)
    }

    fn inset_y(&self) -> f32 {
        browser_length(self.pad_y) + border_width(1.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InlineStyle {
    pub family: Arc<str>,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    /// Digits of one width, as list numbers have.
    pub tabular: bool,
    pub color: u32,
    /// Zero for the height of the fonts themselves.
    pub line_height: f32,
    /// How far the text sits above the baseline.
    pub raise: f32,
    /// ARGB behind the text, `0` for none.
    pub mark: u32,
    pub chip: Option<Chip>,
    /// ARGB of each decoration, `0` for none.
    pub underline: u32,
    pub strikethrough: u32,
    /// The index of the link this text belongs to.
    pub link: Option<u32>,
    /// Breaks a word that is longer than its row, `overflow-wrap: anywhere`.
    pub break_anywhere: bool,
    /// The browser makes a box of the inline element this text is in.
    pub is_boxed: bool,
}

impl InlineStyle {
    /// The style of an element with these in it. The browser makes a box of one that has text of
    /// another font directly in it.
    pub fn boxed_around(&self, children: &[AstNode]) -> Self {
        let has_other_font = |child: &AstNode| {
            matches!(
                child.node_type.as_str(),
                "Code" | "Superscript" | "Subscript"
            )
        };
        Self {
            is_boxed: self.is_boxed || children.iter().any(has_other_font),
            ..self.clone()
        }
    }

    fn same_font(&self, other: &Self) -> bool {
        self.size == other.size
            && self.weight == other.weight
            && self.italic == other.italic
            && self.tabular == other.tabular
            && self.raise == other.raise
            && self.family == other.family
            && self.chip == other.chip
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineRun {
    pub len: usize,
    pub style: InlineStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AtomKind {
    Image {
        source: ImageSource,
        url: String,
        alt_text: String,
        title: Option<String>,
        /// A press on it opens the picture. A picture in a link follows the link.
        pressable: bool,
    },
    Formula {
        formula: Arc<Formula>,
        /// The part of it that is here. A row may end between two.
        base: Base,
        color: u32,
        /// The space above its row, which a `\\[1em]` asks for.
        space: f32,
    },
    /// The box of the task at this index.
    Checkbox(usize),
}

/// Something other than text on a line of text.
#[derive(Clone, Debug, PartialEq)]
pub struct Atom {
    pub offset: usize,
    pub width: f32,
    /// Its own height, which may differ from the room it asks of the row.
    pub height: f32,
    /// From its top to the row's baseline.
    pub baseline: f32,
    /// The room it asks of the row, above and below the baseline.
    pub above: f32,
    pub below: f32,
    /// What copying writes in its place.
    pub label: String,
    pub kind: AtomKind,
}

/// Text ready to be set: runs cover `text` in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InlineText {
    pub text: String,
    pub runs: Vec<InlineRun>,
    pub atoms: Vec<Atom>,
    /// The block's own font, which gives every row its least height.
    pub strut: InlineStyle,
    pub align: Align,
}

impl InlineText {
    pub fn new(strut: InlineStyle, align: Align) -> Self {
        Self {
            strut,
            align,
            ..Default::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn push(&mut self, text: &str, style: &InlineStyle) {
        if text.is_empty() {
            return;
        }
        self.text.push_str(text);
        match self.runs.last_mut() {
            Some(last) if last.style == *style => last.len += text.len(),
            _ => self.runs.push(InlineRun {
                len: text.len(),
                style: style.clone(),
            }),
        }
    }

    /// Drops a space the text ends with.
    pub fn trim_space(&mut self) {
        if !self.text.ends_with(' ') {
            return;
        }
        self.text.pop();
        if let Some(last) = self.runs.last_mut() {
            last.len -= 1;
            if last.len == 0 {
                self.runs.pop();
            }
        }
    }

    pub fn push_atom(&mut self, mut atom: Atom, style: &InlineStyle) {
        atom.offset = self.text.len();
        self.atoms.push(atom);
        let mut buffer = [0; 4];
        self.push(ATOM.encode_utf8(&mut buffer), style);
    }

    /// The text of `range` without its atoms, as a browser copies it: a formula is
    /// its source, also where only a part of it is in `range`, and a picture or a
    /// box to tick is nothing.
    pub fn visible(&self, range: Range<usize>) -> String {
        let mut out = String::with_capacity(range.len());
        let mut cursor = range.start;
        let mut source = "";
        for atom in self.atoms.iter().take_while(|atom| atom.offset < range.end) {
            let is_formula = matches!(atom.kind, AtomKind::Formula { .. });
            let is_later_part = is_formula && atom.label.is_empty();
            if is_formula && !is_later_part {
                source = &atom.label;
            }
            if atom.offset < cursor {
                continue;
            }
            if !is_later_part {
                out.push_str(&self.text[cursor..atom.offset]);
            }
            if is_formula {
                out.push_str(std::mem::take(&mut source));
            }
            cursor = atom.offset + ATOM.len_utf8();
        }
        out.push_str(&self.text[cursor..range.end]);
        out
    }

    fn fingerprint(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.text.hash(&mut hasher);
        (self.align as u8).hash(&mut hasher);
        for run in std::iter::once((&0, &self.strut))
            .chain(self.runs.iter().map(|run| (&run.len, &run.style)))
        {
            let (len, style) = run;
            len.hash(&mut hasher);
            style.color.hash(&mut hasher);
            style.size.to_bits().hash(&mut hasher);
            style.weight.hash(&mut hasher);
            style.line_height.to_bits().hash(&mut hasher);
        }
        for atom in &self.atoms {
            atom.width.to_bits().hash(&mut hasher);
        }
        hasher.finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The part of `other` that is in this one.
    pub fn part_of(&self, other: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let width = self.right().min(other.right()) - x;
        let height = self.bottom().min(other.bottom()) - y;
        (width > 0.0 && height > 0.0).then_some(Rect {
            x,
            y,
            width,
            height,
        })
    }

    pub fn moved(&self, x: f32, y: f32) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..*self
        }
    }
}

/// How far text reaches from the baseline, each side a whole number of device
/// pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Extent {
    pub above: f32,
    pub below: f32,
}

impl From<(f32, f32)> for Extent {
    fn from((above, below): (f32, f32)) -> Self {
        Self { above, below }
    }
}

impl Extent {
    pub fn rounded(ascent: f32, descent: f32) -> Self {
        let scale = TextFonts::device_scale();
        Self {
            above: (ascent * scale).round() / scale,
            below: (descent * scale).round() / scale,
        }
    }

    fn cover(self, other: Self) -> Self {
        Self {
            above: self.above.max(other.above),
            below: self.below.max(other.below),
        }
    }

    /// In whole device pixels, for which the browser counts in 64ths of them.
    fn half_leading(self, line_height: f32, scale: f32) -> f32 {
        let units = |points: f32| (points * scale * 64.0).round();
        let free = units(line_height) - units(self.above) - units(self.below);
        ((free / 2.0).trunc() / 64.0).floor() / scale
    }

    /// The inline box this text makes with `line_height`: the half leading goes
    /// above the ascent rounded down, and the rest below the descent.
    pub fn line_box(self, line_height: f32, raise: f32) -> Self {
        let boxed = if line_height > 0.0 {
            let above = self.above + self.half_leading(line_height, TextFonts::device_scale());
            Self {
                above,
                below: line_height - above,
            }
        } else {
            self
        };
        Self {
            above: boxed.above + raise,
            below: boxed.below - raise,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Glyph {
    id: GlyphId,
    x: f32,
    y: f32,
    offset: u32,
    is_emoji: bool,
}

/// A character, or several that are drawn as one.
#[derive(Clone, Copy, Debug)]
struct Cluster {
    offset: u32,
    left: f32,
    width: f32,
}

#[derive(Debug)]
struct GlyphRun {
    font: FontId,
    extent: Extent,
    glyphs: Vec<Glyph>,
}

/// A stretch of text in one font.
#[derive(Debug)]
struct Shape {
    runs: Vec<GlyphRun>,
    /// In text order.
    clusters: Vec<Cluster>,
    left_to_right: bool,
}

impl Shape {
    fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.clusters.len() * std::mem::size_of::<Cluster>()
            + self
                .runs
                .iter()
                .map(|run| {
                    std::mem::size_of::<GlyphRun>()
                        + run.glyphs.len() * std::mem::size_of::<Glyph>()
                })
                .sum::<usize>()
    }

    fn cluster_at(&self, offset: usize) -> usize {
        self.clusters
            .partition_point(|cluster| (cluster.offset as usize) < offset)
    }

    /// The tallest fallback fonts between two offsets.
    fn extent(&self, range: Range<usize>) -> Extent {
        self.runs
            .iter()
            .filter(|run| {
                run.glyphs
                    .iter()
                    .any(|glyph| range.contains(&(glyph.offset as usize)))
            })
            .fold(Extent::default(), |extent, run| extent.cover(run.extent))
    }

    /// The glyphs of `line`, which shows `text` after its first `skipped` bytes.
    fn from_line(
        fonts: &TextFonts,
        line: &gpui::LineLayout,
        skipped: usize,
        text: &str,
        right_to_left: bool,
    ) -> Self {
        let size = f32::from(line.font_size);
        // A browser spaces text for its size and draws it in the one it cuts that to.
        let drawn_scale = device_font_size(size) / size;
        let width = f32::from(line.width) * drawn_scale;
        // CoreText sets the space at the end of text from right to left left of zero.
        let first = line.runs.iter().flat_map(|run| &run.glyphs).next();
        let lead = first.map_or(0.0, |glyph| f32::from(glyph.position.x).min(0.0));
        let lead = lead * drawn_scale;
        let mut runs = Vec::with_capacity(line.runs.len());
        let mut drawn: Vec<Cluster> = Vec::new();
        for run in &line.runs {
            let mut glyphs = Vec::with_capacity(run.glyphs.len());
            for glyph in &run.glyphs {
                let x = f32::from(glyph.position.x) * drawn_scale - lead;
                let Some(index) = glyph.index.checked_sub(skipped) else {
                    continue;
                };
                drawn.push(Cluster {
                    offset: index as u32,
                    left: x,
                    width: 0.0,
                });
                glyphs.push(Glyph {
                    id: glyph.id,
                    x,
                    y: f32::from(glyph.position.y) * drawn_scale,
                    offset: index as u32,
                    is_emoji: glyph.is_emoji,
                });
            }
            if glyphs.is_empty() {
                continue;
            }
            runs.push(GlyphRun {
                font: run.font_id,
                extent: Extent::from(fonts.line_extent(run.font_id, size)),
                glyphs,
            });
        }
        set_widths(&mut drawn, width);
        let left_to_right = !right_to_left
            && drawn
                .windows(2)
                .all(|pair| pair[0].offset <= pair[1].offset);
        let clusters = merge_clusters(drawn, left_to_right);
        Self {
            runs,
            clusters: split_ligatures(clusters, text, left_to_right),
            left_to_right,
        }
    }

    /// Text without fonts, for tests: every character is half its size wide.
    fn without_fonts(text: &str, size: f32, right_to_left: bool) -> Self {
        let advance = size * 0.5;
        let count = text.chars().count();
        let cluster = |(index, (offset, _)): (usize, (usize, char))| Cluster {
            offset: offset as u32,
            left: advance
                * if right_to_left {
                    count - 1 - index
                } else {
                    index
                } as f32,
            width: advance,
        };
        Self {
            runs: Vec::new(),
            clusters: text.char_indices().enumerate().map(cluster).collect(),
            left_to_right: !right_to_left,
        }
    }
}

/// Gives each glyph, from left to right, the room up to the next one, and the last one
/// that up to `right`. A mark is drawn off its place, so one that stands right of what
/// follows it has no room of its own.
fn set_widths(drawn: &mut [Cluster], mut right: f32) {
    for cluster in drawn.iter_mut().rev() {
        cluster.left = cluster.left.min(right);
        cluster.width = right - cluster.left;
        right = cluster.left;
    }
}

/// Joins the glyphs of each character, and marks drawn over the character before
/// them.
fn merge_clusters(mut drawn: Vec<Cluster>, left_to_right: bool) -> Vec<Cluster> {
    if !left_to_right {
        drawn.sort_by_key(|cluster| cluster.offset);
    }
    let mut merged: Vec<Cluster> = Vec::with_capacity(drawn.len());
    for cluster in drawn {
        match merged.last_mut() {
            Some(last) if last.offset == cluster.offset || cluster.width <= 0.0 => {
                let right = (last.left + last.width).max(cluster.left + cluster.width);
                last.left = last.left.min(cluster.left);
                last.width = right - last.left;
            }
            _ => merged.push(cluster),
        }
    }
    merged
}

/// Gives each letter of a ligature the same part of its glyph, as a browser does.
fn split_ligatures(clusters: Vec<Cluster>, text: &str, left_to_right: bool) -> Vec<Cluster> {
    let mut split = Vec::with_capacity(clusters.len());
    for (index, cluster) in clusters.iter().enumerate() {
        let start = cluster.offset as usize;
        let end = clusters
            .get(index + 1)
            .map_or(text.len(), |next| next.offset as usize);
        let covered = text.get(start..end).unwrap_or_default();
        if covered.chars().nth(1).is_none() {
            split.push(*cluster);
            continue;
        }
        // Marks, and signs without a width, are no letters of their own.
        let letters = covered
            .grapheme_indices(true)
            .skip(1)
            .filter(|(_, letter)| letter.starts_with(char::is_alphanumeric));
        let width = cluster.width / (1 + letters.clone().count()) as f32;
        let last = cluster.left + cluster.width - width;
        let offsets = std::iter::once(0).chain(letters.map(|(offset, _)| offset));
        split.extend(offsets.enumerate().map(|(at, offset)| {
            let along = width * at as f32;
            Cluster {
                offset: cluster.offset + offset as u32,
                left: if left_to_right {
                    cluster.left + along
                } else {
                    last - along
                },
                width,
            }
        }));
    }
    split
}

struct ShapeKey {
    font: FontId,
    size: f32,
    scale: f32,
    tabular: bool,
    right_to_left: bool,
    text: Box<str>,
}

static SHAPES: Mutex<TwoGenerations<ShapeKey, Shape>> =
    Mutex::new(TwoGenerations::new(SHAPE_CACHE_BYTES));

/// A text, its width and the device scale, which the height of a row depends on.
type LayoutKey = (InlineText, Option<u32>, u32);

static LAYOUTS: Mutex<TwoGenerations<LayoutKey, InlineLayout>> =
    Mutex::new(TwoGenerations::new(LAYOUT_CACHE_BYTES));

/// The fonts of one block's text, looked up once each.
struct Shaper {
    fonts: Option<TextFonts>,
    system: Option<gpui::WindowTextSystem>,
    known: Vec<(InlineStyle, gpui::Font, FontId, Extent)>,
}

impl Shaper {
    fn new() -> Self {
        let fonts = TextFonts::installed();
        Self {
            system: fonts
                .as_ref()
                .map(|fonts| gpui::WindowTextSystem::new(fonts.system().clone())),
            fonts,
            known: Vec::new(),
        }
    }

    fn font(&mut self, style: &InlineStyle) -> usize {
        if let Some(index) = self.known.iter().position(|(known, ..)| {
            known.size == style.size
                && known.weight == style.weight
                && known.italic == style.italic
                && known.tabular == style.tabular
                && known.family == style.family
        }) {
            return index;
        }
        let (font, id, extent) = match &self.fonts {
            Some(fonts) => {
                let mut font = fonts.font(&style.family, style.weight, style.italic);
                if style.tabular {
                    font.features = gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
                }
                let id = fonts.system().resolve_font(&font);
                let size = gpui::px(device_font_size(style.size));
                let extent = Extent::rounded(
                    f32::from(fonts.system().ascent(id, size)),
                    f32::from(fonts.system().descent(id, size)).abs(),
                );
                (font, id, extent)
            }
            None => (
                gpui::font(""),
                FontId(0),
                Extent::rounded(style.size, style.size * 0.25),
            ),
        };
        self.known.push((style.clone(), font, id, extent));
        self.known.len() - 1
    }

    fn extent(&mut self, style: &InlineStyle) -> Extent {
        let font = self.font(style);
        self.known[font].3
    }

    /// The box of a row that has only text of `style`, or none.
    fn strut(&mut self, style: &InlineStyle) -> Extent {
        let font = self.font(style);
        let (_, _, id, extent) = self.known[font];
        match &self.fonts {
            Some(fonts) if style.line_height <= 0.0 => fonts.line_extent(id, style.size).into(),
            _ => extent.line_box(style.line_height, 0.0),
        }
    }

    fn shape(&mut self, text: &str, style: &InlineStyle, right_to_left: bool) -> Arc<Shape> {
        let font = self.font(style);
        let (_, font, id, _) = &self.known[font];
        let (Some(fonts), Some(system)) = (&self.fonts, &self.system) else {
            return Arc::new(Shape::without_fonts(text, style.size, right_to_left));
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let (size, scale) = (style.size.to_bits(), device_scale());
        (
            id.0,
            size,
            scale.to_bits(),
            style.tabular,
            right_to_left,
            text,
        )
            .hash(&mut hasher);
        let hash = hasher.finish();
        let is_same = |key: &ShapeKey| {
            key.font == *id
                && key.size == style.size
                && key.scale == scale
                && key.tabular == style.tabular
                && key.right_to_left == right_to_left
                && *key.text == *text
        };
        if let Some(shape) = lock(&SHAPES).get(hash, is_same) {
            return shape;
        }
        // A line runs as its first letter does. Where that is not one from right to left,
        // as in a comma between Hebrew words, a mark without a width says so.
        const MARK: &str = "\u{200F}";
        let is_marked = right_to_left && !text.starts_with(is_right_to_left);
        let marked = is_marked.then(|| format!("{MARK}{text}"));
        let shaped = marked.as_deref().unwrap_or(text);
        let line = system.layout_line(
            shaped,
            gpui::px(style.size),
            &[TextRun {
                len: shaped.len(),
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        let skipped = if is_marked { MARK.len() } else { 0 };
        let shape = Arc::new(Shape::from_line(fonts, &line, skipped, text, right_to_left));
        let key = ShapeKey {
            font: *id,
            size: style.size,
            scale,
            tabular: style.tabular,
            right_to_left,
            text: text.into(),
        };
        let bytes = text.len() + shape.bytes();
        lock(&SHAPES).insert(hash, key, shape.clone(), bytes);
        shape
    }
}

pub fn device_scale() -> f32 {
    TextFonts::device_scale()
}

/// Half the height of an `x`, which is how far above the baseline CSS puts the
/// middle of a line.
pub fn middle_of(style: &InlineStyle) -> f32 {
    let mut shaper = Shaper::new();
    let font = shaper.font(style);
    match &shaper.fonts {
        Some(fonts) => {
            f32::from(
                fonts
                    .system()
                    .x_height(shaper.known[font].2, gpui::px(style.size)),
            ) / 2.0
        }
        None => style.size * 0.25,
    }
}

/// How far the font of `style` reaches above the baseline.
pub fn ascent_of(style: &InlineStyle) -> f32 {
    Shaper::new().extent(style).above
}

/// [`descender_reach`] in a chip: that of the code font at 12 points, over the line of
/// text of 15.
fn code_descender_reach(ch: char) -> Option<(f32, f32)> {
    Some(match ch {
        'g' => (0.18, 0.8),
        'j' => (0.16, 0.64),
        'p' => (0.13, 0.34),
        'q' => (0.73, 0.87),
        'y' => (0.16, 0.5),
        'Q' => (0.69, 0.82),
        ',' => (0.25, 0.52),
        ';' => (0.29, 0.5),
        '|' => (0.48, 0.61),
        '@' => (0.32, 0.94),
        '$' => (0.5, 0.57),
        _ => return None,
    })
}

fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}')
}

/// The scripts whose letters move closer to the signs around them, and all others.
#[derive(Clone, Copy, PartialEq)]
enum Script {
    Latin,
    Greek,
    Cyrillic,
    Other,
}

/// The script of a letter. Digits and signs are of the script that is before them.
fn script(c: char) -> Option<Script> {
    c.is_alphabetic().then_some(match c {
        ..='\u{24F}' | '\u{1E00}'..='\u{1EFF}' => Script::Latin,
        '\u{370}'..='\u{3FF}' | '\u{1F00}'..='\u{1FFF}' => Script::Greek,
        '\u{400}'..='\u{52F}' => Script::Cyrillic,
        _ => Script::Other,
    })
}

/// Where the text that a browser shapes as one from the start of `range` ends: before a letter of
/// another script than the last one. That only shows after a sign, which the letter does not move
/// closer to then.
fn script_end(text: &str, range: Range<usize>) -> usize {
    if text.is_ascii() {
        return range.end;
    }
    let mut last = text[..range.start].chars().rev().find_map(script);
    let mut before = ' ';
    for (index, c) in text[range.clone()].char_indices() {
        let own = script(c);
        if own.is_some() {
            let is_after_sign = before != ' ' && script(before).is_none();
            let is_other = last.is_some() && own != last;
            if is_after_sign && is_other && own != Some(Script::Other) {
                return range.start + index;
            }
            last = own;
        }
        before = c;
    }
    range.end
}

/// Whether what is on both sides of an offset can have moved closer to each other.
fn cuts_pair(text: &str, at: usize) -> bool {
    let sides = [text[..at].chars().next_back(), text[at..].chars().next()];
    let moves = |c: char| c != ' ' && script(c) != Some(Script::Other);
    sides.into_iter().all(|side| side.is_some_and(moves))
}

/// Whether `c` stays with what is after it when a browser looks for the least width of a text.
/// A row may still end there.
fn holds_next(c: char) -> bool {
    const OPENING: &str = "([{\"'“”‘’«»‹›（［｛「『【〈《\u{A0}";
    OPENING.contains(c)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// What a hard line is made of, in text order.
enum Item {
    Text {
        range: Range<usize>,
        run: usize,
        level: u8,
        shape: Arc<Shape>,
        /// The padding at each end of this text's chip, zero without one.
        open: f32,
        close: f32,
    },
    Tab {
        offset: usize,
        run: usize,
    },
    Atom {
        offset: usize,
        run: usize,
        atom: usize,
    },
}

/// One place a row may be cut at.
#[derive(Clone, Copy)]
struct Step {
    offset: u32,
    item: u32,
    /// The padding before it, its own width, and the padding after it.
    open: f32,
    width: f32,
    close: f32,
    /// White space at the end of a row takes no room.
    hangs: bool,
    is_tab: bool,
    breaks: bool,
    /// Whether a word that is longer than its row may be cut here.
    cuts: bool,
}

#[derive(Debug)]
enum PieceKind {
    Text {
        shape: Arc<Shape>,
        /// Where the shape starts in the text.
        base: usize,
        /// The left edge of the piece inside the shape.
        left: f32,
    },
    Tab,
    Atom(usize),
}

/// Text of one style, a tab or an atom, on one row.
#[derive(Debug)]
struct Piece {
    range: Range<usize>,
    run: usize,
    x: f32,
    width: f32,
    kind: PieceKind,
}

/// The part of an inline code chip or a mark on one row.
#[derive(Debug)]
struct Slice {
    run: usize,
    x: f32,
    width: f32,
    is_first: bool,
    is_last: bool,
}

#[derive(Debug)]
struct Row {
    range: Range<usize>,
    top: f32,
    height: f32,
    /// From the top of the row.
    baseline: f32,
    x: f32,
    width: f32,
    pieces: Vec<Piece>,
    slices: Vec<Slice>,
}

impl Row {
    /// Where to paint what is `offset` below the top. A browser paints a line from a whole
    /// device pixel, so the fractions of its top and of what is in it round apart.
    fn at(&self, offset: f32) -> f32 {
        let scale = TextFonts::device_scale();
        self.top + (offset * scale).round() / scale
    }

    /// The same for text of `style`. In a box the browser paints from the pixel of that.
    fn text_at(&self, offset: f32, style: &InlineStyle) -> f32 {
        if style.is_boxed || style.chip.is_some() {
            self.top + offset
        } else {
            self.at(offset)
        }
    }
}

/// A part of a row, from the row's left edge.
struct Boxed {
    left: f32,
    right: f32,
    /// The run at its right end.
    run: usize,
}

impl Row {
    /// Where the text of `range` is, from left to right, in the pieces that `is_wanted`
    /// takes. What touches is one box.
    fn boxes(&self, range: Range<usize>, is_wanted: impl Fn(&Piece) -> bool) -> Vec<Boxed> {
        let edges = |piece: &Piece| {
            let from = piece.range.start.max(range.start);
            let to = piece.range.end.min(range.end);
            let (left, right) = (from < to).then(|| piece.edges(from..to))??;
            Some(Boxed {
                left,
                right,
                run: piece.run,
            })
        };
        let mut boxes: Vec<Boxed> = self
            .pieces
            .iter()
            .filter(|piece| is_wanted(piece))
            .filter_map(edges)
            .collect();
        boxes.sort_by(|a, b| a.left.total_cmp(&b.left));
        boxes.dedup_by(|next, last| {
            let touches = next.left <= last.right + 0.01;
            if touches && next.right >= last.right {
                last.right = next.right;
                last.run = next.run;
            }
            touches
        });
        boxes
    }
}

/// Text broken into rows.
#[derive(Debug)]
pub struct InlineLayout {
    pub text: InlineText,
    /// The room each run's font takes, by run.
    extents: Vec<Extent>,
    /// The room the font of the text around the runs takes.
    strut: Extent,
    rows: Vec<Row>,
    /// The width rows are aligned in.
    pub width: f32,
    /// The width of the widest row.
    pub content_width: f32,
    /// A line needed more than one row.
    pub is_wrapped: bool,
    pub height: f32,
}

/// Sets `text` in `width`, or on as few rows as it has lines.
pub fn layout_text(text: InlineText, width: Option<f32>) -> Arc<InlineLayout> {
    let hash = text.fingerprint();
    let width_key = width.map(f32::to_bits);
    let scale_key = device_scale().to_bits();
    if let Some(kept) = lock(&LAYOUTS).get(hash, |(kept, kept_width, kept_scale)| {
        *kept_width == width_key && *kept_scale == scale_key && *kept == text
    }) {
        return kept;
    }
    let key = (text.clone(), width_key, scale_key);
    let layout = Arc::new(Setter::new(text).set(width));
    let bytes = layout.bytes();
    lock(&LAYOUTS).insert(hash, key, layout.clone(), bytes);
    layout
}

/// The least and the most room `text` can use: its longest word, and all of it on
/// one row.
pub fn text_widths(text: &InlineText) -> (f32, f32) {
    let mut setter = Setter::new(text.clone());
    let (mut least, mut most) = (0.0f32, 0.0f32);
    for line in hard_lines(&setter.text.text) {
        let items = setter.items(line.clone());
        let steps = setter.steps(&items, line);
        let (mut word, mut row, mut hanging) = (0.0f32, 0.0f32, 0.0f32);
        for step in &steps {
            let width = step.open + step.width + step.close;
            let is_held = matches!(items[step.item as usize], Item::Atom { .. })
                && setter.text.text[..step.offset as usize].ends_with(holds_next);
            if step.cuts || step.breaks && !is_held {
                word = 0.0;
            }
            if step.hangs {
                hanging += width;
                continue;
            }
            row += hanging + width;
            hanging = 0.0;
            word += width;
            least = least.max(word);
        }
        most = most.max(row);
    }
    (least, most)
}

/// The byte ranges between newlines. A newline that ends the text starts no row.
fn hard_lines(text: &str) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (offset, _) in text.match_indices('\n') {
        lines.push(start..offset);
        start = offset + 1;
    }
    if start < text.len() || lines.is_empty() {
        lines.push(start..text.len());
    }
    lines
}

impl Item {
    fn run(&self) -> usize {
        match self {
            Self::Text { run, .. } | Self::Tab { run, .. } | Self::Atom { run, .. } => *run,
        }
    }
}

struct Setter {
    text: InlineText,
    shaper: Shaper,
    /// Of text with letters from right to left.
    levels: Option<TextLevels>,
    /// Where each run starts.
    starts: Vec<usize>,
    extents: Vec<Extent>,
}

impl Setter {
    fn new(text: InlineText) -> Self {
        let mut shaper = Shaper::new();
        let mut start = 0;
        let mut starts = Vec::with_capacity(text.runs.len());
        let mut extents = Vec::with_capacity(text.runs.len());
        for run in &text.runs {
            starts.push(start);
            start += run.len;
            extents.push(shaper.extent(&run.style));
        }
        debug_assert_eq!(start, text.text.len(), "runs cover the text");
        // A document runs from left to right, whatever a paragraph starts with.
        let levels = TextLevels::of(&text.text, Some(false));
        Self {
            text,
            shaper,
            levels,
            starts,
            extents,
        }
    }

    fn run_at(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
    }

    fn chip_at(&self, run: Option<usize>) -> Option<&Chip> {
        self.text.runs.get(run?)?.style.chip.as_ref()
    }

    /// Cuts a hard line where the font, the chip or the direction changes and around
    /// what is not text. Colours do not cut, so letters join across them.
    fn items(&mut self, line: Range<usize>) -> Vec<Item> {
        let mut items = Vec::new();
        let mut start = line.start;
        while start < line.end {
            let run = self.run_at(start);
            let first = self.text.text[start..].chars().next().unwrap_or(' ');
            if first == ATOM {
                if let Some(atom) = self.atom_at(start) {
                    items.push(Item::Atom {
                        offset: start,
                        run,
                        atom,
                    });
                    start += ATOM.len_utf8();
                    continue;
                }
            }
            if first == '\t' {
                items.push(Item::Tab { offset: start, run });
                start += 1;
                continue;
            }
            let mut last_run = run;
            while last_run + 1 < self.text.runs.len()
                && self.starts[last_run + 1] < line.end
                && self.text.runs[last_run + 1]
                    .style
                    .same_font(&self.text.runs[run].style)
            {
                last_run += 1;
            }
            let limit = self
                .starts
                .get(last_run + 1)
                .copied()
                .unwrap_or(line.end)
                .min(line.end);
            let (level, limit) = match &self.levels {
                Some(levels) => (levels.at(start), levels.stretch_end(start, limit)),
                None => (0, limit),
            };
            let after_first = start + first.len_utf8();
            let end = self.text.text[after_first..limit]
                .find(|c| c == '\t' || c == ATOM)
                .map_or(limit, |found| after_first + found);
            let end = script_end(&self.text.text, start..end);
            let chip = self.chip_at(Some(run));
            let pad = chip.map_or(0.0, Chip::inset_x);
            let neighbour = |offset: Option<usize>| {
                offset.is_some_and(|offset| self.chip_at(Some(self.run_at(offset))) == chip)
            };
            let opens = chip.is_some() && !neighbour(start.checked_sub(1));
            let closes =
                chip.is_some() && !neighbour(Some(end).filter(|end| *end < self.text.text.len()));
            let shape = self.shaper.shape(
                &self.text.text[start..end],
                &self.text.runs[run].style,
                level % 2 == 1,
            );
            items.push(Item::Text {
                range: start..end,
                run,
                level,
                shape,
                open: if opens { pad } else { 0.0 },
                close: if closes { pad } else { 0.0 },
            });
            start = end;
        }
        items
    }

    fn atom_at(&self, offset: usize) -> Option<usize> {
        self.text
            .atoms
            .binary_search_by_key(&offset, |atom| atom.offset)
            .ok()
    }

    fn steps(&self, items: &[Item], line: Range<usize>) -> Vec<Step> {
        let text = &self.text.text;
        let mut steps: Vec<Step> = Vec::new();
        let breaks = break_offsets(&text[line.clone()]);
        let has_cuts = self.text.runs.iter().any(|run| run.style.break_anywhere);
        let cuts = |offset| has_cuts && self.text.runs[self.run_at(offset)].style.break_anywhere;
        for (index, item) in items.iter().enumerate() {
            let mut add = |offset: usize, open: f32, width: f32, close: f32| {
                let first = text[offset..].chars().next().unwrap_or(' ');
                steps.push(Step {
                    offset: offset as u32,
                    item: index as u32,
                    open,
                    width,
                    close,
                    hangs: first == ' ' || first == '\t',
                    is_tab: first == '\t',
                    breaks: breaks.binary_search(&(offset - line.start)).is_ok(),
                    cuts: offset > line.start && cuts(offset - 1) && cuts(offset),
                });
            };
            match item {
                Item::Text {
                    range,
                    shape,
                    open,
                    close,
                    ..
                } => {
                    let last = shape.clusters.len().saturating_sub(1);
                    for (at, cluster) in shape.clusters.iter().enumerate() {
                        add(
                            range.start + cluster.offset as usize,
                            if at == 0 { *open } else { 0.0 },
                            cluster.width,
                            if at == last { *close } else { 0.0 },
                        );
                    }
                }
                Item::Tab { offset, .. } => add(*offset, 0.0, 0.0, 0.0),
                Item::Atom { offset, atom, .. } => {
                    add(*offset, 0.0, self.text.atoms[*atom].width, 0.0)
                }
            }
        }
        steps
    }

    /// Fills in the width of each tab of a row that starts at `from`.
    fn tab_stop(&mut self, run: usize, x: f32) -> f32 {
        let style = self.text.runs[run].style.clone();
        let space = self
            .shaper
            .shape(" ", &style, false)
            .clusters
            .first()
            .map_or(style.size * 0.5, |cluster| cluster.width);
        let stop = space * TAB_SIZE;
        let next = ((x / stop).floor() + 1.0) * stop;
        // A stop closer than half a space is too close to see.
        if next - x < space * 0.5 {
            next - x + stop
        } else {
            next - x
        }
    }

    fn set(mut self, width: Option<f32>) -> InlineLayout {
        let limit = width.filter(|width| width.is_finite());
        let mut rows = Vec::new();
        let mut is_wrapped = false;
        let mut top = 0.0;
        if !self.text.text.is_empty() {
            for line in hard_lines(&self.text.text) {
                let items = self.items(line.clone());
                let mut steps = self.steps(&items, line.clone());
                let ranges = self.break_rows(&items, &mut steps, limit);
                is_wrapped |= ranges.len() > 1;
                for steps_range in ranges {
                    let range = steps
                        .get(steps_range.start)
                        .map_or(line.start, |step| step.offset as usize)
                        ..steps
                            .get(steps_range.end)
                            .map_or(line.end, |step| step.offset as usize);
                    let row = self.row(&items, &steps[steps_range], range, top);
                    top = row.top + row.height;
                    rows.push(row);
                }
            }
        }
        let content_width = rows.iter().map(|row| row.x + row.width).fold(0.0, f32::max);
        let width = limit.unwrap_or(content_width);
        if self.text.align != Align::Start {
            for row in &mut rows {
                let free = (width - row.width - row.x).max(0.0);
                row.x += match self.text.align {
                    Align::Center => browser_length(free / 2.0),
                    _ => free,
                };
            }
        }
        let strut = self.shaper.extent(&self.text.strut);
        InlineLayout {
            text: self.text,
            extents: self.extents,
            strut,
            rows,
            width,
            content_width,
            is_wrapped,
            height: top,
        }
    }

    /// The steps of each row. A row breaks at the last place that allows it, and
    /// inside a word that is longer than the row only where its style lets it. Any
    /// other such word sticks out of the row.
    fn break_rows(
        &mut self,
        items: &[Item],
        steps: &mut [Step],
        limit: Option<f32>,
    ) -> Vec<Range<usize>> {
        let has_tabs = steps.iter().any(|step| step.is_tab);
        if limit.is_none() && !has_tabs {
            return vec![0..steps.len()];
        }
        // Sums of sixteenths and thirds of a pixel must not break a row that fits. A
        // browser breaks one that is 1/64 of a device pixel too long.
        let limit = limit.map_or(f32::INFINITY, |limit| limit + 0.002);
        let mut rows = Vec::new();
        let (mut start, mut index) = (0, 0);
        let mut x = 0.0;
        let mut last_break = None;
        let mut last_cut = None;
        while index < steps.len() {
            if steps[index].is_tab {
                steps[index].width = self.tab_stop(items[steps[index].item as usize].run(), x);
            }
            let step = steps[index];
            if index > start && step.breaks {
                last_break = Some(index);
            }
            if index > start && step.cuts {
                last_cut = Some(index);
            }
            let width = step.open + step.width + step.close;
            if !step.hangs && x + width > limit {
                if let Some(at) = last_break.or(last_cut) {
                    (last_break, last_cut) = (None, None);
                    rows.push(start..at);
                    start = at;
                    index = at;
                    x = 0.0;
                    continue;
                }
            }
            x += width;
            index += 1;
        }
        rows.push(start..steps.len());
        rows
    }

    fn row(&mut self, items: &[Item], steps: &[Step], range: Range<usize>, top: f32) -> Row {
        let strut = self.text.strut.clone();
        let mut extent = self.shaper.strut(&strut);
        let mut pieces: Vec<Piece> = Vec::new();
        let mut slices: Vec<Slice> = Vec::new();
        let mut stretches: Vec<Stretch> = Vec::new();
        let (mut x, mut visible, mut space) = (0.0, 0.0, 0.0f32);
        let mut at = 0;
        // The spaces a row ends in are at its right end, also after Hebrew.
        let shown = steps.len() - steps.iter().rev().take_while(|step| step.hangs).count();
        while at < steps.len() {
            let item = steps[at].item as usize;
            let mut last = at + steps[at..].partition_point(|step| step.item as usize == item);
            let mut level = match &items[item] {
                Item::Text { level, .. } => *level,
                Item::Tab { .. } => 0,
                Item::Atom { offset, .. } => {
                    self.levels.as_ref().map_or(0, |levels| levels.at(*offset))
                }
            };
            if level > 0 && at < shown {
                last = last.min(shown);
            } else if at >= shown {
                level = 0;
            }
            if self.levels.is_some() {
                stretches.push(Stretch {
                    level,
                    x,
                    pieces: pieces.len(),
                    slices: slices.len(),
                });
            }
            let part = &steps[at..last];
            let end = steps
                .get(last)
                .map_or(range.end, |step| step.offset as usize);
            at = last;
            match &items[item] {
                Item::Text {
                    range: whole,
                    run,
                    shape,
                    open,
                    close,
                    ..
                } => {
                    let start = part[0].offset as usize;
                    let is_whole = start == whole.start && end == whole.end;
                    let style = &self.text.runs[*run].style;
                    let text = &self.text.text;
                    let cuts_pair = (start > whole.start && cuts_pair(text, start))
                        || (end < whole.end && cuts_pair(text, end));
                    let (shape, base) = if is_whole || shape.left_to_right && !cuts_pair {
                        (shape.clone(), whole.start)
                    } else {
                        // Right to left text is drawn from the end of the row, and no letter moves
                        // closer to one on another row.
                        let cut = text[start..end].to_string();
                        let shape = self.shaper.shape(&cut, &style.clone(), level % 2 == 1);
                        (shape, start)
                    };
                    let left = shape
                        .clusters
                        .get(shape.cluster_at(start - base))
                        .filter(|_| shape.left_to_right)
                        .map_or(0.0, |cluster| cluster.left);
                    let style = &self.text.runs[*run].style;
                    let mut text_extent = self.extents[*run];
                    if style.line_height <= 0.0 {
                        text_extent = text_extent.cover(shape.extent(start - base..end - base));
                    }
                    extent = extent.cover(text_extent.line_box(style.line_height, style.raise));
                    let is_first = start == whole.start;
                    let is_last = end == whole.end;
                    let opened = if is_first { *open } else { 0.0 };
                    let closed = if is_last { *close } else { 0.0 };
                    let origin = x + opened;
                    let mut advance = 0.0;
                    let mut inner = 0.0;
                    for step in part {
                        advance += step.width;
                        if !step.hangs {
                            inner = advance;
                        }
                    }
                    if base != whole.start || cuts_pair {
                        let cut: f32 = shape.clusters.iter().map(|cluster| cluster.width).sum();
                        inner += cut - advance;
                        advance = cut;
                    }
                    let room =
                        self.push_pieces(&mut pieces, &shape, base, start..end, origin, left);
                    inner += if inner > 0.0 { room - advance } else { 0.0 };
                    advance = room;
                    let text = inner.max(if last < steps.len() { advance } else { 0.0 });
                    if style.chip.is_some() || style.mark >> 24 != 0 {
                        slices.push(Slice {
                            run: *run,
                            x,
                            width: opened + text + closed,
                            is_first: *open > 0.0 && is_first,
                            is_last: *close > 0.0 && is_last,
                        });
                    }
                    x = origin + room + closed;
                    if inner > 0.0 || closed > 0.0 {
                        visible = origin + inner + closed;
                    }
                }
                Item::Tab { offset, run } => {
                    pieces.push(Piece {
                        range: *offset..offset + 1,
                        run: *run,
                        x,
                        width: part[0].width,
                        kind: PieceKind::Tab,
                    });
                    x += part[0].width;
                }
                Item::Atom { offset, run, atom } => {
                    let placed = &self.text.atoms[*atom];
                    if let AtomKind::Formula { space: above, .. } = placed.kind {
                        space = space.max(above);
                    }
                    extent = extent.cover(Extent {
                        above: placed.above,
                        below: placed.below,
                    });
                    pieces.push(Piece {
                        range: *offset..offset + ATOM.len_utf8(),
                        run: *run,
                        x,
                        width: placed.width,
                        kind: PieceKind::Atom(*atom),
                    });
                    x += placed.width;
                    visible = x;
                }
            }
        }
        if stretches.iter().any(|stretch| stretch.level > 0) {
            put_in_visual_order(&stretches, x, &mut pieces, &mut slices);
        }
        Row {
            range,
            top: top + space,
            height: extent.above + extent.below,
            baseline: extent.above,
            x: 0.0,
            width: visible,
            pieces,
            slices,
        }
    }

    /// One piece for each style the text goes through, and the room of all of them. Though they
    /// are shaped as one, each has its own.
    fn push_pieces(
        &self,
        pieces: &mut Vec<Piece>,
        shape: &Arc<Shape>,
        base: usize,
        range: Range<usize>,
        origin: f32,
        left: f32,
    ) -> f32 {
        let mut start = range.start;
        let (mut room, mut total) = (0.0, 0.0);
        while start < range.end {
            let run = self.run_at(start);
            let end = (self.starts[run] + self.text.runs[run].len).min(range.end);
            let clusters =
                &shape.clusters[shape.cluster_at(start - base)..shape.cluster_at(end - base)];
            if let (Some(first), Some(last)) = (
                clusters.iter().min_by(|a, b| a.left.total_cmp(&b.left)),
                clusters
                    .iter()
                    .max_by(|a, b| (a.left + a.width).total_cmp(&(b.left + b.width))),
            ) {
                let width = last.left + last.width - first.left;
                let moved = if shape.left_to_right {
                    room - total
                } else {
                    0.0
                };
                total += width;
                room += browser_width(width);
                pieces.push(Piece {
                    range: start..end,
                    run,
                    x: origin + first.left - left + moved,
                    width,
                    kind: PieceKind::Text {
                        shape: shape.clone(),
                        base,
                        left: first.left,
                    },
                });
            }
            start = end;
        }
        room
    }
}

/// A part of a row whose text runs one way, with where it and its pieces and slices start
/// as long as the row is in text order.
struct Stretch {
    level: u8,
    x: f32,
    pieces: usize,
    slices: usize,
}

/// Moves the parts of a row, `width` wide with the spaces at its end, to where they are
/// drawn.
fn put_in_visual_order(
    stretches: &[Stretch],
    width: f32,
    pieces: &mut [Piece],
    slices: &mut [Slice],
) {
    let levels: Vec<u8> = stretches.iter().map(|stretch| stretch.level).collect();
    let mut x = 0.0;
    for index in visual_order(&levels) {
        let stretch = &stretches[index];
        let next = stretches.get(index + 1);
        let moved = x - stretch.x;
        let pieces_end = next.map_or(pieces.len(), |next| next.pieces);
        for piece in &mut pieces[stretch.pieces..pieces_end] {
            piece.x += moved;
        }
        let slices_end = next.map_or(slices.len(), |next| next.slices);
        for slice in &mut slices[stretch.slices..slices_end] {
            slice.x += moved;
        }
        x += next.map_or(width, |next| next.x) - stretch.x;
    }
}

/// A slice of a chip or a mark, ready to paint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Background<'a> {
    pub rect: Rect,
    pub chip: Option<&'a Chip>,
    pub mark: u32,
    pub is_first: bool,
    pub is_last: bool,
}

/// A line drawn under or through text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoration {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub thickness: f32,
    pub color: u32,
}

impl Decoration {
    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.thickness,
        }
    }
}

pub struct PaintedGlyph {
    pub font: FontId,
    pub id: GlyphId,
    pub size: Pixels,
    pub x: f32,
    /// The baseline.
    pub y: f32,
    pub color: u32,
    pub is_emoji: bool,
}

impl InlineLayout {
    fn bytes(&self) -> usize {
        let pieces: usize = self.rows.iter().map(|row| row.pieces.len()).sum();
        std::mem::size_of::<Self>()
            + self.text.text.len()
            + self.text.runs.len() * std::mem::size_of::<InlineRun>()
            + self.rows.len() * std::mem::size_of::<Row>()
            + pieces * std::mem::size_of::<Piece>()
    }

    pub fn len(&self) -> usize {
        self.text.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.text.is_empty()
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// The baseline of the first row, from the top of the text.
    pub fn first_baseline(&self) -> f32 {
        self.rows.first().map_or(0.0, |row| row.baseline)
    }

    /// The rows that reach into `top..bottom`.
    fn rows_in(&self, top: f32, bottom: f32) -> &[Row] {
        let start = self.rows.partition_point(|row| row.top + row.height <= top);
        let end = self.rows.partition_point(|row| row.top < bottom);
        &self.rows[start.min(end)..end]
    }

    fn slice_rect(&self, row: &Row, slice: &Slice) -> Rect {
        let style = &self.text.runs[slice.run].style;
        let extent = self.extents[slice.run];
        let pad = style.chip.as_ref().map_or(0.0, Chip::inset_y);
        Rect {
            x: row.x + slice.x,
            y: row.text_at(row.baseline - style.raise - extent.above - pad, style),
            width: slice.width,
            height: extent.above + extent.below + pad * 2.0,
        }
    }

    /// The boxes behind the text of the rows in `top..bottom`.
    pub fn backgrounds(&self, top: f32, bottom: f32) -> impl Iterator<Item = Background<'_>> {
        self.rows_in(top, bottom).iter().flat_map(move |row| {
            row.slices.iter().map(move |slice| {
                let style = &self.text.runs[slice.run].style;
                Background {
                    rect: self.slice_rect(row, slice),
                    chip: style.chip.as_ref(),
                    mark: style.mark,
                    is_first: slice.is_first,
                    is_last: slice.is_last,
                }
            })
        })
    }

    /// The glyphs of the rows in `top..bottom`.
    pub fn for_each_glyph(&self, top: f32, bottom: f32, mut paint: impl FnMut(PaintedGlyph)) {
        for row in self.rows_in(top, bottom) {
            for piece in &row.pieces {
                let PieceKind::Text { shape, base, left } = &piece.kind else {
                    continue;
                };
                let style = &self.text.runs[piece.run].style;
                let baseline = row.text_at(row.baseline - style.raise, style);
                let origin = row.x + piece.x - left;
                let range = (piece.range.start - base) as u32..(piece.range.end - base) as u32;
                for run in &shape.runs {
                    let glyphs = if shape.left_to_right {
                        let start = run
                            .glyphs
                            .partition_point(|glyph| glyph.offset < range.start);
                        let end = run.glyphs.partition_point(|glyph| glyph.offset < range.end);
                        &run.glyphs[start..end]
                    } else {
                        &run.glyphs[..]
                    };
                    for glyph in glyphs {
                        if !range.contains(&glyph.offset) {
                            continue;
                        }
                        paint(PaintedGlyph {
                            font: run.font,
                            id: glyph.id,
                            size: gpui::px(device_font_size(style.size)),
                            x: origin + glyph.x,
                            y: baseline + glyph.y,
                            color: style.color,
                            is_emoji: glyph.is_emoji,
                        });
                    }
                }
            }
        }
    }

    /// The lines under the text: what is underlined, and the link under the
    /// pointer. Each breaks where a letter reaches down through it.
    pub fn underlines(&self, top: f32, bottom: f32, hovered: Option<u32>) -> Vec<Decoration> {
        let mut lines = Vec::new();
        for row in self.rows_in(top, bottom) {
            for piece in &row.pieces {
                let style = &self.text.runs[piece.run].style;
                let is_hovered = hovered.is_some() && style.link == hovered;
                let color = match (style.underline >> 24, is_hovered) {
                    (0, false) => continue,
                    (0, true) => style.color,
                    _ => style.underline,
                };
                // The line is that of the link around a chip, which is in the font beside it.
                let size = match style.chip {
                    Some(_) => self.text.strut.size,
                    None => style.size,
                };
                let thickness = decoration_thickness(size);
                let y = row.text_at(row.baseline - style.raise + underline_offset(size), style);
                let mut start = row.x + piece.x;
                let end = start + piece.width;
                for gap in self.descenders(piece, thickness) {
                    let (from, to) = (row.x + gap.start, row.x + gap.end);
                    if from > start {
                        lines.push(Decoration {
                            x: start,
                            y,
                            width: from.min(end) - start,
                            thickness,
                            color,
                        });
                    }
                    start = start.max(to);
                }
                if start < end {
                    lines.push(Decoration {
                        x: start,
                        y,
                        width: end - start,
                        thickness,
                        color,
                    });
                }
            }
        }
        lines
    }

    /// Where letters of `piece` cross its underline, with room on each side.
    fn descenders(&self, piece: &Piece, thickness: f32) -> Vec<Range<f32>> {
        let PieceKind::Text { shape, base, left } = &piece.kind else {
            return Vec::new();
        };
        let reach = match self.text.runs[piece.run].style.chip {
            Some(_) => code_descender_reach,
            None => descender_reach,
        };
        let mut gaps: Vec<Range<f32>> = Vec::new();
        for (offset, ch) in self.text.text[piece.range.clone()].char_indices() {
            let Some((from, to)) = reach(ch) else {
                continue;
            };
            let at = piece.range.start + offset - base;
            let Some(cluster) = shape.clusters.get(shape.cluster_at(at)) else {
                continue;
            };
            let x = piece.x + cluster.left - left;
            let gap = x + cluster.width * from - thickness..x + cluster.width * to + thickness;
            match gaps.last_mut() {
                Some(last) if gap.start <= last.end => last.end = last.end.max(gap.end),
                _ => gaps.push(gap),
            }
        }
        gaps
    }

    /// The lines through the text, or what they are in a selection: as in a browser,
    /// of the color of the text.
    pub fn strikethroughs(&self, top: f32, bottom: f32, is_selected: bool) -> Vec<Decoration> {
        let mut lines: Vec<Decoration> = Vec::new();
        for row in self.rows_in(top, bottom) {
            for piece in &row.pieces {
                let style = &self.text.runs[piece.run].style;
                if style.strikethrough >> 24 == 0 {
                    continue;
                }
                let thickness = decoration_thickness(style.size);
                let extent = self.extents[piece.run];
                let middle = 2.0 * extent.above / 3.0;
                let above = extent.above - middle + style.size / 10.0 / 2.0;
                let y = row.text_at(row.baseline - style.raise - above, style);
                let line = Decoration {
                    x: row.x + piece.x,
                    y,
                    width: piece.width,
                    thickness,
                    color: if is_selected {
                        style.color
                    } else {
                        style.strikethrough
                    },
                };
                match lines.last_mut() {
                    Some(last)
                        if last.y == line.y
                            && last.color == line.color
                            && last.thickness == line.thickness
                            && (last.x + last.width - line.x).abs() < 0.01 =>
                    {
                        last.width += line.width;
                    }
                    _ => lines.push(line),
                }
            }
        }
        lines
    }

    /// Every atom with the box it is drawn in.
    pub fn atoms(&self) -> impl Iterator<Item = (&Atom, Rect)> {
        self.rows.iter().flat_map(move |row| {
            row.pieces.iter().filter_map(move |piece| {
                let PieceKind::Atom(index) = piece.kind else {
                    return None;
                };
                let atom = &self.text.atoms[index];
                let top = row.baseline - atom.baseline;
                Some((
                    atom,
                    Rect {
                        x: row.x + piece.x,
                        y: match atom.kind {
                            // KaTeX positions its parts, which takes them out of the line.
                            AtomKind::Formula { .. } => row.top + top,
                            _ => row.at(top),
                        },
                        width: atom.width,
                        height: atom.height,
                    },
                ))
            })
        })
    }

    /// The link of the text or atom under a point.
    pub fn link_at(&self, x: f32, y: f32) -> Option<u32> {
        let row = self.rows_in(y, y + f32::EPSILON).first()?;
        // A chip is wider and higher than its text, and the link around it as high as
        // the text beside it.
        let from_baseline = y - row.top - row.baseline;
        let beside = from_baseline >= -self.strut.above && from_baseline < self.strut.below;
        let link_of_chip = row
            .slices
            .iter()
            .filter(|slice| {
                let rect = self.slice_rect(row, slice);
                let across = x >= rect.x && x < rect.x + rect.width;
                across && (beside || (y >= rect.y && y < rect.y + rect.height))
            })
            .find_map(|slice| self.text.runs[slice.run].style.link);
        if link_of_chip.is_some() {
            return link_of_chip;
        }
        row.pieces
            .iter()
            .find(|piece| {
                let left = row.x + piece.x;
                let raise = self.text.runs[piece.run].style.raise;
                let (above, below) = match piece.kind {
                    PieceKind::Atom(index) => {
                        let atom = &self.text.atoms[index];
                        (atom.baseline, atom.height - atom.baseline)
                    }
                    _ => {
                        let extent = self.extents[piece.run];
                        (extent.above + raise, extent.below - raise)
                    }
                };
                x >= left
                    && x < left + piece.width
                    && from_baseline >= -above
                    && from_baseline < below
            })
            .and_then(|piece| self.text.runs[piece.run].style.link)
    }

    /// The box of each row of a link's text, without the space the row breaks at. Around
    /// a chip it is as wide as that, and as high as the text beside it.
    pub fn link_rects(&self, link: u32) -> Vec<Rect> {
        let mut rects: Vec<Rect> = Vec::new();
        let in_link = |run: usize, in_chip: bool| {
            let style = &self.text.runs[run].style;
            style.link == Some(link) && style.chip.is_some() == in_chip
        };
        for row in &self.rows {
            let chips = row.slices.iter().filter(|slice| in_link(slice.run, true));
            let texts = row.pieces.iter().filter(|piece| in_link(piece.run, false));
            let boxes = chips
                .map(|chip| (chip.run, chip.x, chip.width, self.strut))
                .chain(texts.map(|text| (text.run, text.x, text.width, self.extents[text.run])));
            let mut bounds: Option<(f32, f32, Extent)> = None;
            for (run, x, width, mut extent) in boxes {
                let raise = self.text.runs[run].style.raise;
                extent.above += raise;
                extent.below -= raise;
                let left = row.x + x;
                let right = (left + width).min(row.x + row.width);
                bounds = Some(match bounds {
                    None => (left, right, extent),
                    Some((from, to, covered)) => {
                        (from.min(left), to.max(right), covered.cover(extent))
                    }
                });
            }
            if let Some((left, right, extent)) = bounds {
                rects.push(Rect {
                    x: left,
                    y: row.top + row.baseline - extent.above,
                    width: right - left,
                    height: extent.above + extent.below,
                });
            }
        }
        rects
    }

    /// The character boundary nearest a point. A point above or below the text is
    /// on its first or last row.
    pub fn index_at(&self, x: f32, y: f32) -> usize {
        let Some(row) = self
            .rows
            .iter()
            .find(|row| y < row.top + row.height)
            .or(self.rows.last())
        else {
            return 0;
        };
        let x = x - row.x;
        let mut nearest = (f32::INFINITY, row.range.start);
        // Where the direction changes, one place in a row is two in the text.
        let under = row
            .pieces
            .iter()
            .find(|piece| (piece.x..piece.x + piece.width).contains(&x));
        let pieces = under.map_or(&row.pieces[..], std::slice::from_ref);
        for piece in pieces {
            let mut consider = |at: f32, offset: usize| {
                let distance = (at - x).abs();
                if distance < nearest.0 {
                    nearest = (distance, offset);
                }
            };
            match &piece.kind {
                PieceKind::Text { shape, base, left } => {
                    let from = shape.cluster_at(piece.range.start - base);
                    let to = shape.cluster_at(piece.range.end - base);
                    for index in from..to {
                        let cluster = shape.clusters[index];
                        let near = piece.x + cluster.left - left;
                        let far = near + cluster.width;
                        let end = shape
                            .clusters
                            .get(index + 1)
                            .map_or(piece.range.end, |next| base + next.offset as usize);
                        let start = base + cluster.offset as usize;
                        if shape.left_to_right {
                            consider(near, start);
                            consider(far, end);
                        } else {
                            consider(far, start);
                            consider(near, end);
                        }
                    }
                }
                PieceKind::Tab | PieceKind::Atom(_) => {
                    consider(piece.x, piece.range.start);
                    consider(piece.x + piece.width, piece.range.end);
                }
            }
        }
        // The space a row wraps at ends it: past the text is before that space.
        if nearest.1 == row.range.end && self.rows_after(row) {
            let trimmed = self.text.text[row.range.clone()].trim_end_matches(' ');
            if trimmed.len() < row.range.len() {
                return row.range.start + trimmed.len();
            }
        }
        nearest.1
    }

    fn rows_after(&self, row: &Row) -> bool {
        self.rows.last().is_some_and(|last| last.top > row.top)
    }

    /// The boxes a browser highlights for a selected `range`: the text on each row as
    /// tall as the row, without the padding of code chips, and a space more where the
    /// selection goes on past a row. `goes_on` is whether it does so after the last
    /// one. A formula is highlighted text by text, and a box to tick not at all.
    pub fn selection_rects(&self, range: Range<usize>, goes_on: bool) -> Vec<Rect> {
        let mut rects = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let next = self.rows.get(index + 1).map(|next| next.range.start);
            let passes_end = next.map_or(goes_on, |next| range.end >= next);
            let end_of_starts = next.unwrap_or(row.range.end);
            if range.start >= end_of_starts || !passes_end && range.end <= row.range.start {
                continue;
            }
            let text = &self.text.text[row.range.clone()];
            let end = match next.filter(|_| passes_end) {
                // The space a row broke at is the one it goes on with.
                Some(_) => row.range.start + text.trim_end_matches(' ').len(),
                None => row.range.end.min(range.end),
            };
            let selected = range.start.max(row.range.start)..end;
            let atom = |piece: &Piece| self.atom_of(piece);
            for piece in &row.pieces {
                let Some(AtomKind::Formula { formula, base, .. }) = atom(piece) else {
                    continue;
                };
                if selected.contains(&piece.range.start) {
                    let (x, y) = (row.x + piece.x, row.top + row.baseline);
                    rects.extend(formula.highlights(base).map(|text| text.moved(x, y)));
                }
            }
            // The space is a text's. A picture that ends the block has none, unlike one
            // ahead of a break, and a formula never has one.
            let ends_in_atom = match row.pieces.last().and_then(atom) {
                Some(AtomKind::Formula { .. }) => true,
                last => next.is_none() && last.is_some(),
            };
            let mut boxes = row.boxes(selected, |piece| {
                !matches!(
                    atom(piece),
                    Some(AtomKind::Checkbox(_) | AtomKind::Formula { .. })
                )
            });
            if passes_end && !ends_in_atom {
                let (right, run) = boxes
                    .last()
                    .map_or((row.width, None), |last| (last.right, Some(last.run)));
                let space = Boxed {
                    left: right,
                    right: right + self.space_width(run),
                    run: run.unwrap_or(0),
                };
                match boxes.last_mut() {
                    Some(last) => last.right = space.right,
                    None => boxes.push(space),
                }
            }
            let rect = |one: Boxed| Rect {
                x: row.x + one.left,
                y: row.top,
                width: one.right - one.left,
                height: row.height,
            };
            rects.extend(boxes.into_iter().map(rect).filter(|rect| rect.width > 0.0));
        }
        rects
    }

    fn atom_of(&self, piece: &Piece) -> Option<&AtomKind> {
        match piece.kind {
            PieceKind::Atom(atom) => Some(&self.text.atoms[atom].kind),
            _ => None,
        }
    }

    /// How wide a space of a run is, or one of the text around the runs.
    fn space_width(&self, run: Option<usize>) -> f32 {
        let run = run.and_then(|run| self.text.runs.get(run));
        let mut style = run.map_or_else(|| self.text.strut.clone(), |run| run.style.clone());
        style.chip = None;
        let mut space = InlineText::new(style.clone(), Align::Start);
        space.push("\u{a0}", &style);
        layout_text(space, None).content_width
    }

    /// The boxes of the fonts of `range`, which is what a browser paints a
    /// highlight in: one for each style on each row.
    pub fn font_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let mut rects = Vec::new();
        for row in &self.rows {
            for piece in &row.pieces {
                let from = piece.range.start.max(range.start);
                let to = piece.range.end.min(range.end);
                if from >= to {
                    continue;
                }
                let Some((left, right)) = piece.edges(from..to) else {
                    continue;
                };
                let extent = self.extents[piece.run];
                let style = &self.text.runs[piece.run].style;
                rects.push(Rect {
                    x: row.x + left,
                    y: row.text_at(row.baseline - style.raise - extent.above, style),
                    width: right - left,
                    height: extent.above + extent.below,
                });
            }
        }
        rects
    }

    /// The same rows with the text of `range` in `color`.
    pub fn with_color(&self, range: &Range<usize>, color: u32) -> Arc<Self> {
        let mut text = self.text.clone();
        text.runs.clear();
        let mut start = 0;
        for run in &self.text.runs {
            let end = start + run.len;
            let from = range.start.clamp(start, end);
            let to = range.end.clamp(start, end);
            for (len, color) in [
                (from - start, run.style.color),
                (to - from, color),
                (end - to, run.style.color),
            ] {
                if len > 0 {
                    let style = InlineStyle {
                        color,
                        ..run.style.clone()
                    };
                    text.runs.push(InlineRun { len, style });
                }
            }
            start = end;
        }
        layout_text(text, Some(self.width))
    }
}

impl Piece {
    /// The left and the right edge of the part of the piece in `range`.
    fn edges(&self, range: Range<usize>) -> Option<(f32, f32)> {
        let PieceKind::Text { shape, base, left } = &self.kind else {
            return Some((self.x, self.x + self.width));
        };
        let covered = &shape.clusters
            [shape.cluster_at(range.start - base)..shape.cluster_at(range.end - base)];
        let near = covered.iter().map(|c| c.left).fold(f32::INFINITY, f32::min);
        let far = covered
            .iter()
            .map(|c| c.left + c.width)
            .fold(f32::NEG_INFINITY, f32::max);
        (near <= far).then_some((self.x + near - left, self.x + far - left))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without fonts a character is 10 wide.
    fn style(weight: u16) -> InlineStyle {
        InlineStyle {
            size: 20.0,
            line_height: 20.0,
            weight,
            ..Default::default()
        }
    }

    fn chip() -> Chip {
        Chip {
            id: 1,
            pad_x: 4.0,
            pad_y: 1.0,
            radius: 3.0,
            background: 0,
            border_color: 0,
        }
    }

    /// Each row as it is drawn, a character for every 10 pixels.
    fn drawn(layout: &InlineLayout) -> Vec<String> {
        let text = &layout.text.text;
        let row = |row: &Row| {
            let mut cells = vec![' '; 40];
            for (offset, c) in text[row.range.clone()].char_indices() {
                let start = row.range.start + offset;
                for one in row.boxes(start..start + c.len_utf8(), |_| true) {
                    cells[(one.left / 10.0).round() as usize] = c;
                }
            }
            cells.iter().collect::<String>().trim_end().to_string()
        };
        layout.rows.iter().map(row).collect()
    }

    #[test]
    fn a_word_longer_than_its_row_sticks_out_unless_it_is_a_link() {
        let link = InlineStyle {
            break_anywhere: true,
            ..style(400)
        };
        let mut text = InlineText::new(style(400), Align::Start);
        text.push("a word_of_a_row b ", &style(400));
        text.push("a_link_of_a_row", &link);
        text.push(" c", &style(400));
        let rows = drawn(&layout_text(text, Some(80.0)));
        assert_eq!(
            rows,
            ["a", "word_of_a_row", "b", "a_link_o", "f_a_row", "c"]
        );

        let mut text = InlineText::new(style(400), Align::Start);
        text.push("(before", &style(400));
        text.push("link", &link);
        text.push(")", &style(400));
        let rows = drawn(&layout_text(text, Some(80.0)));
        assert_eq!(rows, ["(beforel", "ink)"]);
    }

    #[test]
    fn letters_with_marks_take_no_more_room_than_the_line_they_are_in() {
        // The glyphs of a word of two Arabic letters with a vowel mark on each.
        let glyphs = [(6, 1.63), (4, 0.0), (2, 10.38), (0, 11.05), (0, 10.07)];
        let mut drawn = glyphs.map(|(offset, left)| Cluster {
            offset,
            left,
            width: 0.0,
        });
        set_widths(&mut drawn, 16.54);
        let clusters = merge_clusters(drawn.to_vec(), false);
        let rooms: Vec<_> = clusters
            .iter()
            .map(|cluster| (cluster.offset, cluster.left, cluster.width))
            .collect();
        assert_eq!(rooms, [(0, 10.07, 16.54 - 10.07), (4, 0.0, 10.07)]);
    }

    #[test]
    fn each_letter_of_a_ligature_has_a_part_of_it() {
        let glyph = |offset, left, width| Cluster {
            offset,
            left,
            width,
        };
        let parts = |clusters, text, left_to_right| -> Vec<(u32, f32, f32)> {
            split_ligatures(clusters, text, left_to_right)
                .iter()
                .map(|part| (part.offset, part.left, part.width))
                .collect()
        };
        assert_eq!(
            parts(vec![glyph(0, 0.0, 8.0), glyph(2, 8.0, 5.0)], "fix", true),
            [(0, 0.0, 4.0), (1, 4.0, 4.0), (2, 8.0, 5.0)]
        );
        assert_eq!(
            parts(vec![glyph(0, 5.0, 8.0), glyph(4, 0.0, 5.0)], "لام", false),
            [(0, 9.0, 4.0), (2, 5.0, 4.0), (4, 0.0, 5.0)]
        );
        for letter in ["e\u{302}\u{303}", "e\u{200B}"] {
            assert_eq!(
                parts(vec![glyph(0, 0.0, 8.0)], letter, true),
                [(0, 0.0, 8.0)]
            );
        }
    }

    #[test]
    fn half_the_leading_is_whole_device_pixels_at_any_scale() {
        let half_leading = |above: f32, below: f32, scale: f32| {
            let text = Extent {
                above: above / scale,
                below: below / scale,
            };
            (text.half_leading(21.0, scale) * scale).round()
        };
        assert_eq!(half_leading(29.0, 6.0, 2.0), 3.0);
        assert_eq!(half_leading(35.0, 8.0, 2.4), 3.0);
        assert_eq!(half_leading(44.0, 9.0, 3.0), 5.0);
        assert_eq!(half_leading(44.0, 23.0, 3.0), -2.0);
        // The half of -129 units is -64.
        assert_eq!(half_leading(23.0, 6.0, 1.285), -1.0);
    }

    #[test]
    fn only_a_formula_keeps_the_fraction_of_its_place_in_a_row() {
        let kinds = [AtomKind::Checkbox(0), formula_atom(0.0).kind];
        let mut text = InlineText::new(style(400), Align::Start);
        for kind in kinds {
            let atom = Atom {
                offset: 0,
                width: 10.0,
                height: 10.0,
                baseline: 10.0,
                above: 40.3,
                below: 0.0,
                label: String::new(),
                kind,
            };
            text.push_atom(atom, &style(400));
        }
        let layout = layout_text(text, None);
        let tops: Vec<f32> = layout.atoms().map(|(_, rect)| rect.y).collect();
        let place = layout.first_baseline() - 10.0;
        let scale = device_scale();
        assert_eq!(tops, [(place * scale).round() / scale, place]);
        assert_ne!(tops[0], tops[1]);
    }

    #[test]
    fn text_from_right_to_left_is_put_in_order_row_by_row() {
        let mut text = InlineText::new(style(400), Align::Start);
        text.push("ab אבג", &style(400));
        text.push(" דה", &style(700));
        text.push(", וז (12) חט, cd.", &style(400));
        let layout = layout_text(text.clone(), None);
        assert_eq!(drawn(&layout), ["ab טח )12( זו ,הד גבא, cd."]);

        let layout = layout_text(text, Some(110.0));
        assert_eq!(drawn(&layout), ["ab ,הד גבא", "טח )12( זו,", "cd."]);
        // The space the first row breaks at is not between its words.
        assert_eq!(layout.rows[0].width, 100.0);
    }

    #[test]
    fn a_point_in_text_from_right_to_left_is_at_the_letter_drawn_there() {
        let mut text = InlineText::new(style(400), Align::Start);
        text.push("ab אבג cd", &style(400));
        let layout = layout_text(text, None);
        let first = "ab ".len();
        assert_eq!(layout.index_at(52.0, 5.0), first + 'א'.len_utf8());
        assert_eq!(layout.index_at(34.0, 5.0), first + "אבג".len());
        let both = layout.selection_rects(first..first + 'א'.len_utf8(), false);
        assert_eq!((both[0].x, both[0].width), (50.0, 10.0));
        // Up to the middle of the Hebrew, a selection from the start is in two parts.
        let parts: Vec<(f32, f32)> = layout
            .selection_rects(0..first + 'א'.len_utf8(), false)
            .iter()
            .map(|rect| (rect.x, rect.width))
            .collect();
        assert_eq!(parts, [(0.0, 30.0), (50.0, 10.0)]);
    }

    #[test]
    fn a_link_on_a_chip_reaches_to_its_edges() {
        let mut text = InlineText::new(style(400), Align::Start);
        text.push("a", &style(400));
        text.push(
            "bc",
            &InlineStyle {
                chip: Some(chip()),
                link: Some(7),
                ..style(400)
            },
        );
        text.push("d", &style(400));
        let layout = layout_text(text, None);
        let rect = layout.backgrounds(0.0, 20.0).next().unwrap().rect;
        let middle = rect.y + rect.height / 2.0;
        assert_eq!(layout.link_at(rect.x - 0.5, middle), None);
        assert_eq!(layout.link_at(rect.x + 0.5, middle), Some(7));
        assert_eq!(layout.link_at(rect.x + rect.width - 0.5, middle), Some(7));
        assert_eq!(layout.link_at(rect.x + rect.width + 0.5, middle), None);
        let around = layout.link_rects(7);
        assert_eq!(
            (around[0].x, around[0].width, around[0].height),
            (rect.x, rect.width, layout.strut.above + layout.strut.below)
        );
        let line = |ch: &str, chip| {
            let mut text = InlineText::new(style(400), Align::Start);
            let link = Some(7);
            text.push(
                ch,
                &InlineStyle {
                    chip,
                    link,
                    size: 12.0,
                    ..style(400)
                },
            );
            layout_text(text, None).underlines(0.0, 20.0, link)
        };
        let (in_text, in_chip) = (line("a/a", None), line("a/a", Some(chip())));
        assert_eq!((in_text.len(), in_chip.len()), (2, 1));
        assert!(in_chip[0].thickness > in_text[0].thickness);
    }

    #[test]
    fn the_border_of_a_chip_is_whole_device_pixels_wide() {
        let pixel = 1.0 / device_scale();
        let mut text = InlineText::new(style(400), Align::Start);
        text.push(
            "ab",
            &InlineStyle {
                chip: Some(chip()),
                ..style(400)
            },
        );
        let layout = layout_text(text, None);
        let border = device_scale().floor().max(1.0) * pixel;
        assert_eq!(layout.rows[0].width, 20.0 + 2.0 * (4.0 + border));
    }

    #[test]
    fn a_letter_after_a_sign_starts_a_text_if_its_script_is_another() {
        let parts = |text: &str| {
            let mut ends = vec![0];
            while ends[ends.len() - 1] < text.len() {
                ends.push(script_end(text, ends[ends.len() - 1]..text.len()));
            }
            let parts = ends
                .windows(2)
                .map(|ends| text[ends[0]..ends[1]].to_string());
            parts.collect::<Vec<_>>()
        };
        assert_eq!(parts("한글-th (AI)"), ["한글-", "th (AI)"]);
        assert_eq!(parts("n번째 T, 1-th"), ["n번째 T, 1-th"]);
        assert_eq!(parts("한글 th, th-한글"), ["한글 th, th-한글"]);
        assert_eq!(parts("Кирил-th"), ["Кирил-", "th"]);
    }

    #[test]
    fn each_style_takes_its_own_whole_units_of_room() {
        let small = InlineStyle {
            size: 10.3,
            ..style(400)
        };
        let red = InlineStyle {
            color: 0xFFFF_0000,
            ..small.clone()
        };
        let mut text = InlineText::new(small.clone(), Align::Start);
        text.push("a", &small);
        text.push("b", &red);
        let layout = layout_text(text, None);
        let pieces = &layout.rows[0].pieces;
        assert!(browser_width(pieces[0].width) > pieces[0].width);
        assert_eq!(pieces[1].x, browser_width(pieces[0].width));
    }

    fn formula_atom(space: f32) -> Atom {
        let formula = crate::math::formula("a", false, 20.0, 0).unwrap_or_else(|_| panic!("a"));
        let base = formula.lines[0].bases[0].clone();
        Atom {
            offset: 0,
            width: 30.0,
            height: 10.0,
            baseline: 10.0,
            above: 10.0,
            below: 0.0,
            label: String::new(),
            kind: AtomKind::Formula {
                formula,
                base,
                color: 0,
                space,
            },
        }
    }

    #[test]
    fn the_space_a_formula_asks_for_is_between_the_rows() {
        let rows = |space: f32| {
            let mut text = InlineText::new(style(400), Align::Start);
            text.push_atom(formula_atom(0.0), &style(400));
            text.push("\n", &style(400));
            text.push_atom(formula_atom(space), &style(400));
            layout_text(text, None)
        };
        let (plain, spaced) = (rows(0.0), rows(7.0));
        assert_eq!(spaced.rows[1].top, plain.rows[1].top + 7.0);
        assert_eq!(spaced.rows[1].height, plain.rows[1].height);
        assert_eq!(spaced.height, plain.height + 7.0);
    }

    #[test]
    fn a_formula_makes_no_word_with_an_opening_sign_shorter() {
        let least = |before: &str| {
            let mut text = InlineText::new(style(400), Align::Start);
            text.push(before, &style(400));
            text.push_atom(formula_atom(0.0), &style(400));
            text_widths(&text).0
        };
        assert_eq!(least("값; ("), 40.0);
        assert_eq!(least("값;"), 30.0);
    }

    #[test]
    fn code_in_an_element_makes_a_box_of_it() {
        let children: Vec<AstNode> = serde_json::from_value(serde_json::json!([
            { "type": "Text", "content": "a" },
            { "type": "Code", "content": "b" },
        ]))
        .expect("nodes");
        assert!(style(400).boxed_around(&children).is_boxed);
        assert!(!style(400).boxed_around(&children[..1]).is_boxed);
    }
}
