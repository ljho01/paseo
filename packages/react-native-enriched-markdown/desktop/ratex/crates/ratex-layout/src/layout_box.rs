use ratex_font::{ascent_and_descent, glyph, FontId};
use ratex_types::Color;
use smol_str::SmolStr;

use crate::engine::names_family;
use crate::katex_svg::{Svg, SvgWidth};
use crate::layout_options::{size_multiplier, LayoutOptions};
use crate::units::{self, glyph_advance, length, part, sheet_length, text_size, text_width};
use crate::vbox::VList;
use crate::Page;

/// TeX math atom classes, determining inter-element spacing.
///
/// From TeXbook pp. 170-171. Also matches KaTeX's DomEnum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathClass {
    Ord,   // ordinary
    Op,    // large operator
    Bin,   // binary operation
    Rel,   // relation
    Open,  // opening delimiter
    Close, // closing delimiter
    Punct, // punctuation
    Inner, // inner (fractions, etc.)
}

impl MathClass {
    /// The class KaTeX names "mord", "mop" and so on.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "mord" => Self::Ord,
            "mop" => Self::Op,
            "mbin" => Self::Bin,
            "mrel" => Self::Rel,
            "mopen" => Self::Open,
            "mclose" => Self::Close,
            "mpunct" => Self::Punct,
            "minner" => Self::Inner,
            _ => return None,
        })
    }
}

/// The other classes KaTeX or its style sheet goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags(u16);

impl Flags {
    /// `mtight`: in a script or scriptscript style.
    pub const TIGHT: Self = Self(1);
    /// `mspace`: spacing between atoms goes past it.
    pub const SPACE: Self = Self(2);
    pub const NO_BREAK: Self = Self(4);
    pub const ALLOW_BREAK: Self = Self(8);
    /// `tag`: equation numbers at the edge of the page.
    pub const TAG: Self = Self(16);
    /// `smash`: its text asks for no line height.
    pub const NO_LINE_HEIGHT: Self = Self(32);
    /// What follows starts where this starts.
    pub const NO_WIDTH: Self = Self(64);
    /// `\pmb`: text has a shadow of its own color.
    pub const TEXT_SHADOW: Self = Self(128);
    /// The style sheet moves it out of its place, even if by nothing.
    pub const POSITIONED: Self = Self(256);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// A node of the tree KaTeX renders as HTML: its class, the size KaTeX's TeX rules go by, and what
/// the style sheet and the `style` attribute add to that.
///
/// Lengths are in em of the font size around the box for `height` and `depth`, and in em of its
/// own font size for the rest.
#[derive(Debug, Clone, Default)]
pub struct LayoutBox {
    pub class: Option<MathClass>,
    pub flags: Flags,
    pub height: f64,
    pub depth: f64,
    pub max_font_size: f64,
    /// Italic correction of a symbol.
    pub italic: f64,
    /// The KaTeX sizes outside and inside, if they differ: `sizing reset-size6 size3`.
    pub resize: Option<(u8, u8)>,
    /// None takes the color of what is around.
    pub color: Option<Color>,
    pub align: Option<Align>,
    /// To the left and right, from a `style` attribute.
    pub margin: [f64; 2],
    /// The same from the style sheet.
    pub padding: [f64; 2],
    /// Moves the box to the right and down without moving others.
    pub offset: [f64; 2],
    /// For a `\middle` delimiter, what it takes to build it again in the height of its `\left`.
    pub middle: Option<Box<(SmolStr, LayoutOptions)>>,
    pub content: BoxContent,
}

/// What a LayoutBox contains.
#[derive(Debug, Clone, Default)]
pub enum BoxContent {
    #[default]
    Empty,
    /// Empty space of a width.
    Space(f64),
    /// Boxes from left to right.
    Span(Vec<LayoutBox>),
    /// Like a span, but its boxes take part in the spacing of what is around it.
    Fragment(Vec<LayoutBox>),
    Symbol(Symbol),
    /// Boxes from bottom to top.
    VList(Box<VList>),
    /// A box that takes no room, from `\llap`, `\rlap`, `\clap` and `\vphantom`.
    Lap(Box<Lap>),
    /// `\rule` of a width and height, which are those of its borders.
    Rule(f64, f64),
    /// A vertical line between columns.
    Separator(Separator),
    Graphic(Box<Graphic>),
    /// A vertical arrow of a commutative diagram with its labels.
    CdArrow(Vec<LayoutBox>),
    CdLabel(Box<CdLabel>),
    /// A line break with the space it adds, in em.
    NewLine(f64),
}

/// Characters in one font.
#[derive(Debug, Clone)]
pub struct Symbol {
    pub text: SmolStr,
    /// For each stretch of one script the offset it ends at, and the characters, each once, that
    /// the font lacks in all of it, which may go on in the next symbol.
    pub missing: Vec<(usize, SmolStr)>,
    /// The font the style sheet gives it.
    pub font: FontId,
    /// The classes that ask for the font, see `engine.rs`.
    pub font_classes: u32,
    pub skew: f64,
    /// The width in KaTeX's metrics, which only accents go by.
    pub width: f64,
}

impl Symbol {
    pub fn new(text: SmolStr, font: FontId, font_classes: u32) -> Self {
        Self {
            text,
            missing: Vec::new(),
            font,
            font_classes,
            skew: 0.0,
            width: 0.0,
        }
    }

    /// The width in the font size `font`.
    pub fn advance(&self, font: f64, page: &Page) -> f64 {
        self.runs()
            .map(|run| self.run_advance(run, font, page))
            .sum()
    }

    pub fn run_advance(&self, run: Run, font: f64, page: &Page) -> f64 {
        let size = text_size(font);
        glyph_advance(match run {
            Run::Glyph(_, glyph) => glyph.advance * size,
            Run::Fallback(at, text) => page.fallback.advance(&self.fallback(at, text), size),
        })
    }

    pub fn fallback(&self, at: usize, text: &str) -> FallbackText {
        let stretch = self.missing.iter().find(|(end, _)| at < *end);
        FallbackText {
            text: text.into(),
            missing: stretch.map_or_else(|| text.into(), |(_, missing)| missing.clone()),
            font: self.font,
            is_last_font: names_family(self.font_classes),
        }
    }

    /// The glyphs, and between them the characters that the font lacks.
    pub fn runs(&self) -> Runs<'_> {
        Runs {
            text: &self.text,
            start: 0,
            font: self.font,
        }
    }
}

/// Characters that a KaTeX font lacks, which a browser takes from the fonts of the system.
#[derive(Debug, Clone, PartialEq)]
pub struct FallbackText {
    pub text: SmolStr,
    /// These, and all others that are missing around them, decide which fonts are asked first.
    pub missing: SmolStr,
    pub font: FontId,
    /// Whether the style sheet names no font for what this one lacks.
    pub is_last_font: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Run<'a> {
    Glyph(char, ratex_font::Glyph),
    /// Where it starts, and its text.
    Fallback(usize, &'a str),
}

pub struct Runs<'a> {
    text: &'a str,
    /// Where the next one starts.
    start: usize,
    font: FontId,
}

impl<'a> Iterator for Runs<'a> {
    type Item = Run<'a>;

    fn next(&mut self) -> Option<Run<'a>> {
        let start = self.start;
        let mut chars = self.text[start..].char_indices();
        let (_, first) = chars.next()?;
        let next = chars.clone().next().map(|(_, ch)| ch);
        let found = glyph(self.font, first).filter(|_| !next.is_some_and(is_extender));
        if let Some(glyph) = found {
            self.start += first.len_utf8();
            return Some(Run::Glyph(first, glyph));
        }
        self.start = chars
            .find(|&(_, ch)| !is_extender(ch) && glyph(self.font, ch).is_some())
            .map_or(self.text.len(), |(index, _)| start + index);
        Some(Run::Fallback(start, &self.text[start..self.start]))
    }
}

/// Whether a character changes the one before it, and has to come from the same font.
fn is_extender(ch: char) -> bool {
    matches!(ch, '\u{200D}' | '\u{20E3}' | '\u{FE00}'..='\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LapSide {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone)]
pub struct Lap {
    pub side: LapSide,
    /// Whether the line it is in is as high as its content.
    pub has_strut: bool,
    pub inner: LayoutBox,
}

#[derive(Debug, Clone, Copy)]
pub struct Separator {
    /// From the top to the bottom.
    pub height: f64,
    pub depth: f64,
    pub thickness: f64,
    pub is_dashed: bool,
}

impl Separator {
    /// Its width in physical pixels, with what is to the left of the line.
    pub fn width(&self, font: f64, page: &Page) -> f64 {
        // It has a `min-width` of a pixel next to its border.
        page.device_scale + border(self.thickness, font)
    }
}

#[derive(Debug, Clone)]
pub struct CdLabel {
    pub is_left: bool,
    /// From the lower edge of the arrow's line up to that of the label's.
    pub bottom: f64,
    pub label: LayoutBox,
}

/// What stands on the baseline and is as wide as the column it is in.
#[derive(Debug, Clone)]
pub enum Graphic {
    /// The bar of a fraction, and other horizontal lines.
    Line { thickness: f64, is_dashed: bool },
    /// The background and border of `\colorbox`, `\fbox` and others.
    Frame {
        height: f64,
        background: Option<Color>,
        /// The width of the border, or none.
        border: f64,
        border_color: Option<Color>,
        /// Whether it only has a border above and to the right.
        is_angle: bool,
    },
    /// The strokes of `\cancel`.
    Strokes {
        height: f64,
        rises: bool,
        falls: bool,
    },
    Svg {
        height: f64,
        min_width: f64,
        images: Vec<Svg>,
    },
}

impl Graphic {
    /// Whether it is as wide as its column, rather than having a width of its own.
    pub fn fills_column(&self) -> bool {
        let has_width = |image: &Svg| matches!(image.width, SvgWidth::Em(_));
        !matches!(self, Self::Svg { images, .. } if images.iter().any(has_width))
    }

    /// In physical pixels.
    pub fn height(&self, font: f64) -> f64 {
        match self {
            Self::Line { thickness, .. } => border(*thickness, font),
            Self::Frame { height, .. }
            | Self::Strokes { height, .. }
            | Self::Svg { height, .. } => length(*height, font),
        }
    }
}

/// The width of a border as Chrome draws it: in whole physical pixels, and at least one.
pub fn border(em: f64, font: f64) -> f64 {
    if em > 0.0 {
        length(em, font).floor().max(1.0)
    } else {
        0.0
    }
}

/// How far a line of a browser reaches above and below its baseline, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LineBox {
    pub above: f64,
    pub below: f64,
}

/// Of every font size, in KaTeX's style sheet.
pub const LINE_HEIGHT: f64 = 1.2;

impl LineBox {
    /// The line of an element without content in the font size of the formula.
    pub fn root(page: &Page) -> Self {
        Self::of_text(FontId::MainRegular, page.font(), LINE_HEIGHT)
    }

    /// The line that text of this font makes.
    fn of_text(text: FontId, font: f64, line_height: f64) -> Self {
        let mut line = Self::default();
        line.add_text(text, font, line_height);
        line
    }

    pub fn cover(&mut self, other: Self) {
        self.add(other.above, other.below);
    }

    fn add(&mut self, above: f64, below: f64) {
        self.above = self.above.max(above);
        self.below = self.below.max(below);
    }

    /// A strut: an element of the size of a box, whose lower edge is moved down by its depth.
    pub fn add_strut(&mut self, height: f64, depth: f64, font: f64) {
        let depth_below = length(depth, font);
        self.add(length(height + depth, font) - depth_below, depth_below);
    }

    /// Text is in the middle of its line height, but for the pixels Chrome rounds to.
    fn add_text(&mut self, text: FontId, font: f64, line_height: f64) {
        let (ascent, descent) = ascent_and_descent(text);
        let [ascent, descent] = [ascent, descent].map(|em| (em * text_size(font)).round());
        let line_height = units::line_height(line_height, font);
        let above = ascent + part(line_height - ascent - descent, 0.5).floor();
        self.add(above, line_height - above);
    }
}

impl LayoutBox {
    /// A span as KaTeX's `makeSpan` makes it: as large as its children, in the color of `options`.
    pub fn span(
        class: Option<MathClass>,
        children: Vec<LayoutBox>,
        options: Option<&LayoutOptions>,
    ) -> Self {
        let mut span = Self {
            class,
            content: BoxContent::Span(children),
            ..Self::default()
        };
        span.take_size_of_children();
        if let Some(options) = options {
            span.take_options(options);
        }
        span
    }

    pub fn fragment(children: Vec<LayoutBox>) -> Self {
        let mut fragment = Self {
            content: BoxContent::Fragment(children),
            ..Self::default()
        };
        fragment.take_size_of_children();
        fragment
    }

    /// A span without children that is something other than text.
    pub fn leaf(content: BoxContent, options: &LayoutOptions) -> Self {
        let mut leaf = Self {
            content,
            ..Self::default()
        };
        leaf.take_options(options);
        leaf
    }

    /// Space that atoms are put next to each other across.
    pub fn space(width: f64) -> Self {
        Self {
            flags: Flags::SPACE,
            content: BoxContent::Space(width),
            ..Self::default()
        }
    }

    pub fn with_align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    fn take_options(&mut self, options: &LayoutOptions) {
        if options.style.is_tight() {
            self.flags.insert(Flags::TIGHT);
        }
        self.color = options.color();
    }

    fn take_size_of_children(&mut self) {
        let largest = |size: fn(&LayoutBox) -> f64| {
            let sizes = self.children().iter().map(size);
            sizes.fold(0.0_f64, f64::max)
        };
        let (height, depth) = (largest(|child| child.height), largest(|child| child.depth));
        self.max_font_size = largest(|child| child.max_font_size);
        (self.height, self.depth) = (height, depth);
    }

    pub fn children(&self) -> &[LayoutBox] {
        match &self.content {
            BoxContent::Span(children) | BoxContent::Fragment(children) => children,
            _ => &[],
        }
    }

    pub fn is_fragment(&self) -> bool {
        matches!(self.content, BoxContent::Fragment(_))
    }

    /// Put a fragment into a span, so that it can have a style of its own.
    pub fn wrap_fragment(self, options: &LayoutOptions) -> Self {
        if self.is_fragment() {
            Self::span(None, vec![self], Some(options))
        } else {
            self
        }
    }

    pub fn symbol(&self) -> Option<&Symbol> {
        match &self.content {
            BoxContent::Symbol(symbol) => Some(symbol),
            _ => None,
        }
    }

    /// Whether it is text without an element of its own.
    pub fn is_bare_text(&self) -> bool {
        self.class.is_none()
            && self.flags == Flags::default()
            && self.color.is_none()
            && self.italic <= 0.0
            && (self.symbol()).is_some_and(|symbol| symbol.font_classes == 0)
    }

    /// Whether Chrome gives this inline element a box, rather than the line only what is in it.
    /// The arguments are the font size and line height inside.
    pub fn has_box(&self, font: f64, line_height: f64) -> bool {
        self.flags.contains(Flags::POSITIONED)
            || [self.margin, self.padding, self.offset] != [[0.0; 2]; 3]
            || self.italic > 0.0
            || matches!(&self.content, BoxContent::Span(children)
                if does_box_surround(children, font, line_height))
    }

    /// Its line height inside for the one outside.
    pub fn line_height(&self, outside: f64) -> f64 {
        if self.flags.contains(Flags::NO_LINE_HEIGHT) {
            0.0
        } else {
            outside
        }
    }

    /// The font size inside for the font size outside, in physical pixels.
    pub fn font(&self, outside: f64) -> f64 {
        self.resize.map_or(outside, |(from, to)| {
            f64::from((outside * size_multiplier(to) / size_multiplier(from)) as f32)
        })
    }

    /// The width it takes in a line of the font size `outside`, in physical pixels.
    pub fn advance(&self, outside: f64, page: &Page) -> f64 {
        if self.flags.contains(Flags::NO_WIDTH) {
            return 0.0;
        }
        let font = self.font(outside);
        let margin = self.margin.map(|side| length(side, font));
        let padding = self.padding.map(|side| sheet_length(side, font));
        let sides: f64 = margin.iter().chain(&padding).sum();
        self.content_width(font, page) + sides
    }

    /// The width it takes where the style sheet makes a block of it. That is never less than its
    /// padding, though its content can be less wide than nothing.
    pub fn block_width(&self, outside: f64, page: &Page) -> f64 {
        let font = self.font(outside);
        match &self.content {
            BoxContent::Fragment(children) => {
                let widths = children.iter().map(|child| child.block_width(font, page));
                widths.sum()
            }
            _ => self.advance(outside, page) + self.missing_width(font, page),
        }
    }

    /// How much less wide than nothing its content is, for its own font size.
    pub fn missing_width(&self, font: f64, page: &Page) -> f64 {
        match &self.content {
            BoxContent::Span(_) => (-self.content_width(font, page)).max(0.0),
            _ => 0.0,
        }
    }

    /// The width between its padding in physical pixels, for its own font size.
    fn content_width(&self, font: f64, page: &Page) -> f64 {
        match &self.content {
            BoxContent::Empty
            | BoxContent::Lap(_)
            | BoxContent::CdLabel(_)
            | BoxContent::NewLine(_) => 0.0,
            BoxContent::Space(width) => length(*width, font),
            BoxContent::Rule(width, _) => border(*width, font),
            BoxContent::Span(children)
            | BoxContent::Fragment(children)
            | BoxContent::CdArrow(children) => {
                children.iter().map(|child| child.advance(font, page)).sum()
            }
            BoxContent::Symbol(symbol) => {
                text_width(symbol.advance(font, page)) + length(self.italic.max(0.0), font)
            }
            BoxContent::VList(list) => list.width(font, page),
            BoxContent::Separator(separator) => separator.width(font, page),
            BoxContent::Graphic(graphic) => match &**graphic {
                Graphic::Svg { min_width, .. } => length(*min_width, font),
                _ => 0.0,
            },
        }
    }

    /// The line it makes if it is alone in it, where the font size is `outside` physical pixels.
    pub fn line(&self, outside: f64, line_height: f64, page: &Page) -> LineBox {
        // The text of a `\smash` has no line height, and so can end above its baseline.
        let mut line = LineBox {
            above: f64::NEG_INFINITY,
            below: f64::NEG_INFINITY,
        };
        self.add_to_line(outside, line_height, page, &mut line);
        if line.above.is_finite() {
            line
        } else {
            LineBox::default()
        }
    }

    fn add_to_line(&self, outside: f64, line_height: f64, page: &Page, line: &mut LineBox) {
        let font = self.font(outside);
        let line_height = self.line_height(line_height);
        let mut add_text = |text: FontId| line.add_text(text, font, line_height);
        match &self.content {
            BoxContent::Space(_) | BoxContent::CdLabel(_) | BoxContent::NewLine(_) => {}
            BoxContent::Empty => add_text(FontId::MainRegular),
            BoxContent::Symbol(symbol) => add_text(symbol.font),
            BoxContent::Span(children) | BoxContent::CdArrow(children) => {
                add_text(FontId::MainRegular);
                for child in children {
                    child.add_to_line(font, line_height, page, line);
                }
            }
            BoxContent::Fragment(children) => {
                for child in children {
                    child.add_to_line(font, line_height, page, line);
                }
            }
            BoxContent::VList(list) => line.cover(list.line(font)),
            BoxContent::Lap(lap) => {
                add_text(FontId::MainRegular);
                if lap.has_strut {
                    line.add_strut(lap.inner.height, lap.inner.depth, font);
                }
            }
            // It has a `min-height` of a pixel below its border.
            BoxContent::Rule(_, height) => line.add(border(*height, font) + page.device_scale, 0.0),
            BoxContent::Separator(separator) => {
                line.add_strut(separator.height, separator.depth, font)
            }
            BoxContent::Graphic(graphic) => line.add(graphic.height(font), 0.0),
        }
    }
}

/// The font of an element with these children, which is that of its own text.
fn own_font(children: &[LayoutBox]) -> FontId {
    let text = children.iter().find(|child| child.is_bare_text());
    text.and_then(LayoutBox::symbol)
        .map_or(FontId::MainRegular, |symbol| symbol.font)
}

/// Whether an element with these children has a box because it may not be where they are: Blink's
/// `InlineBoxState::ParentNeedsBoxFragment`.
pub fn does_box_surround(children: &[LayoutBox], font: f64, line_height: f64) -> bool {
    let own = LineBox::of_text(own_font(children), font, line_height);
    children.iter().any(|child| {
        let has_other_text = |text: FontId| {
            let font = child.font(font);
            LineBox::of_text(text, font, child.line_height(line_height)) != own
        };
        match &child.content {
            BoxContent::Fragment(children) => does_box_surround(children, font, line_height),
            _ if child.is_bare_text() => false,
            _ if child.margin != [0.0; 2] || child.italic > 0.0 => true,
            BoxContent::Symbol(symbol) => has_other_text(symbol.font),
            BoxContent::Span(children) => has_other_text(own_font(children)),
            BoxContent::Lap(_) | BoxContent::Empty => has_other_text(FontId::MainRegular),
            BoxContent::NewLine(_) | BoxContent::CdLabel(_) => false,
            // Blocks in the line.
            _ => true,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(text: &str) -> Vec<Result<char, &str>> {
        let symbol = Symbol::new(text.into(), FontId::MainRegular, 0);
        let runs = symbol.runs().map(|run| match run {
            Run::Glyph(ch, _) => Ok(ch),
            Run::Fallback(start, run) => Err(&text[start..start + run.len()]),
        });
        runs.collect()
    }

    #[test]
    fn characters_the_font_lacks_stay_together() {
        assert_eq!(runs("a한글b"), [Ok('a'), Err("한글"), Ok('b')]);
        assert_eq!(runs("👨\u{200D}👩1"), [Err("👨\u{200D}👩"), Ok('1')]);
        assert_eq!(
            runs("1\u{FE0F}\u{20E3}2"),
            [Err("1\u{FE0F}\u{20E3}"), Ok('2')]
        );
    }

    #[test]
    fn text_is_in_the_middle_of_its_line() {
        let line = |font_size: f64| {
            let line = LineBox::root(&Page {
                font_size,
                ..Page::default()
            });
            [line.above, line.below]
        };
        // An ascent of 903 and a descent of 272 in a line height of 1200.
        assert_eq!(line(1000.0), [915.0, 285.0]);
        // 18 and 5 in 24.
        assert_eq!(line(20.0), [18.0, 6.0]);
    }
}
