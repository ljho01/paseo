//! Delimiters of a given size and of the height of what is between them.
//!
//! Follows KaTeX's `delimiter.ts`. There are three ways to make one: a character of the main font,
//! one of the size fonts, or, for the largest, a stack of parts.

use ratex_font::{get_char_metrics_for_mode, get_symbol, CharMetrics, FontId, Mode};
use ratex_parser::parse_node;
use ratex_parser::{ParseError, ParseResult};
use ratex_types::MathStyle;

use crate::engine::{make_symbol, NO_FONT_CLASS};
use crate::katex_svg::{
    fixed_svg, hide_tail_svg, inner_path, path, tall_delim_path, tall_root_path,
};
use crate::layout_box::{Align, Flags, LayoutBox, MathClass};
use crate::layout_options::LayoutOptions;
use crate::vbox::{make_vlist, VListItem, VListPosition};

/// What the delimiters of one formula have in common.
#[derive(Clone, Copy)]
pub struct Delimiters<'a> {
    pub options: &'a LayoutOptions,
    pub mode: parse_node::Mode,
    pub class: Option<MathClass>,
}

/// Get the metrics for a given symbol and font, after transformation (i.e.
/// after following replacement from symbols.js)
fn metrics(symbol: &str, font: FontId) -> CharMetrics {
    drawn_char(symbol)
        .and_then(|ch| get_char_metrics_for_mode(font, u32::from(ch), false))
        .unwrap_or_else(|| unreachable!("{font} has no {symbol}"))
}

fn drawn_char(symbol: &str) -> Option<char> {
    get_symbol(symbol, Mode::Math)
        .and_then(|info| info.codepoint)
        .or_else(|| symbol.chars().next())
}

fn size_font(size: u8) -> FontId {
    match size {
        1 => FontId::Size1Regular,
        2 => FontId::Size2Regular,
        3 => FontId::Size3Regular,
        _ => FontId::Size4Regular,
    }
}

/// The height of the largest delimiter that a size font has, by size.
const SIZE_TO_MAX_HEIGHT: [f64; 5] = [0.0, 1.2, 1.8, 2.4, 3.0];

/// Delimiters that stack when they become too large.
fn stacks_when_large(delim: &str) -> bool {
    matches!(
        delim,
        "(" | "\\lparen"
            | ")"
            | "\\rparen"
            | "["
            | "\\lbrack"
            | "]"
            | "\\rbrack"
            | "\\{"
            | "\\lbrace"
            | "\\}"
            | "\\rbrace"
            | "\\lfloor"
            | "\\rfloor"
            | "\u{230A}"
            | "\u{230B}"
            | "\\lceil"
            | "\\rceil"
            | "\u{2308}"
            | "\u{2309}"
            | "\\surd"
    )
}

/// Delimiters that always stack.
fn always_stacks(delim: &str) -> bool {
    matches!(
        delim,
        "\\uparrow"
            | "\\downarrow"
            | "\\updownarrow"
            | "\\Uparrow"
            | "\\Downarrow"
            | "\\Updownarrow"
            | "|"
            | "\\|"
            | "\\vert"
            | "\\Vert"
            | "\\lvert"
            | "\\rvert"
            | "\\lVert"
            | "\\rVert"
            | "\\lgroup"
            | "\\rgroup"
            | "\u{27EE}"
            | "\u{27EF}"
            | "\\lmoustache"
            | "\\rmoustache"
            | "\u{23B0}"
            | "\u{23B1}"
    )
}

/// Delimiters that never stack.
fn never_stacks(delim: &str) -> bool {
    matches!(
        delim,
        "<" | ">" | "\\langle" | "\\rangle" | "/" | "\\backslash" | "\\lt" | "\\gt"
    )
}

/// < and > turn into \langle and \rangle in delimiters
fn with_angles(delim: &str) -> &str {
    match delim {
        "<" | "\\lt" | "\u{27E8}" => "\\langle",
        ">" | "\\gt" | "\u{27E9}" => "\\rangle",
        delim => delim,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DelimType {
    Small(MathStyle),
    Large(u8),
    Stack,
}

const SMALL: [DelimType; 3] = [
    DelimType::Small(MathStyle::ScriptScript),
    DelimType::Small(MathStyle::Script),
    DelimType::Small(MathStyle::Text),
];
const LARGE: [DelimType; 4] = [
    DelimType::Large(1),
    DelimType::Large(2),
    DelimType::Large(3),
    DelimType::Large(4),
];

/// Find what a delimiter of at least `height` is made of.
fn delim_type(delim: &str, height: f64, options: &LayoutOptions) -> DelimType {
    let (large, last): (&[DelimType], _) = if never_stacks(delim) {
        (&LARGE, DelimType::Large(4))
    } else if stacks_when_large(delim) {
        (&LARGE, DelimType::Stack)
    } else {
        (&[], DelimType::Stack)
    };
    // Here, we choose the index we should start at in the sequences. In smaller
    // sizes (which correspond to larger numbers in style.size) we start earlier
    // in the sequence. Thus, scriptscript starts at index 3-3=0, script starts
    // at index 3-2=1, text starts at 3-1=2, and display starts at min(2,3-0)=2
    let start = 2.min(3 - options.style.size());
    let mut sequence = SMALL[start..].iter().chain(large);
    let fits = |delim_type: &&DelimType| {
        let (font, scale) = match delim_type {
            // We change sizes in small, so account for this
            DelimType::Small(style) => (
                FontId::MainRegular,
                options.with_base_style(*style).size_multiplier(),
            ),
            DelimType::Large(size) => (size_font(*size), 1.0),
            DelimType::Stack => return true,
        };
        let metrics = metrics(delim, font);
        (metrics.height + metrics.depth) * scale > height
    };
    sequence.find(fits).copied().unwrap_or(last)
}

impl Delimiters<'_> {
    /// Puts a delimiter span in a given style, and adds appropriate height, depth,
    /// and maxFontSizes.
    fn style_wrap(&self, delim: LayoutBox, style: MathStyle) -> LayoutBox {
        let new_options = self.options.with_base_style(style);
        let mut span = LayoutBox::span(self.class, vec![delim], Some(self.options));
        if new_options.size != self.options.size {
            span.resize = Some((self.options.size, new_options.size));
        }
        let multiplier = new_options.size_multiplier() / self.options.size_multiplier();
        span.height *= multiplier;
        span.depth *= multiplier;
        span.max_font_size = new_options.size_multiplier();
        span
    }

    fn center(&self, span: &mut LayoutBox, style: MathStyle) {
        let new_options = self.options.with_base_style(style);
        let shift = (1.0 - self.options.size_multiplier() / new_options.size_multiplier())
            * self.options.metrics().axis_height;
        span.offset[1] = shift;
        span.flags.insert(Flags::POSITIONED);
        span.height -= shift;
        span.depth += shift;
    }

    /// Makes a small delimiter. This is a delimiter that comes in the Main-Regular
    /// font, but is restyled to either be in textstyle, scriptstyle, or
    /// scriptscriptstyle.
    fn small(&self, delim: &str, style: MathStyle, center: bool) -> LayoutBox {
        let text = self.symbol(delim, FontId::MainRegular);
        let mut span = self.style_wrap(text, style);
        if center {
            self.center(&mut span, style);
        }
        span
    }

    /// Makes a large delimiter. This is a delimiter that comes in the Size1, Size2,
    /// Size3, or Size4 fonts. It is always rendered in textstyle.
    fn large(&self, delim: &str, size: u8, center: bool) -> LayoutBox {
        let inner = self.symbol(delim, size_font(size));
        let inner = LayoutBox::span(None, vec![inner], Some(self.options));
        let mut span = self.style_wrap(inner, MathStyle::Text);
        if center {
            self.center(&mut span, MathStyle::Text);
        }
        span
    }

    fn symbol(&self, delim: &str, font: FontId) -> LayoutBox {
        make_symbol(
            delim,
            font,
            font,
            self.mode,
            Some(self.options),
            None,
            NO_FONT_CLASS,
        )
    }

    /// Make a stacked delimiter out of a given delimiter, with the total height at
    /// least `height_total`. This routine is mentioned on page 442 of the TeXbook.
    fn stacked(&self, delim: &str, height_total: f64, center: bool) -> LayoutBox {
        // There are four parts, the top, an optional middle, a repeated part, and a bottom.
        let parts = StackedParts::of(delim);
        let font = parts.font;
        let total = |symbol: &str| {
            let metrics = metrics(symbol, font);
            metrics.height + metrics.depth
        };
        let top = total(parts.top);
        let repeat = total(parts.repeat);
        let bottom = total(parts.bottom);
        // Middle parts have two repeated parts next to them.
        let (middle, middle_factor) = parts
            .middle
            .map_or((0.0, 1.0), |middle| (total(middle), 2.0));

        // Calculate the minimal height that the delimiter can have.
        // It is at least the size of the top, bottom, and optional middle combined.
        let min_height = top + bottom + middle;
        // Compute the number of copies of the repeat symbol we will need
        let repeat_count = ((height_total - min_height) / (middle_factor * repeat))
            .ceil()
            .max(0.0);
        // Compute the total height of the delimiter including all the symbols
        let real_height = min_height + repeat_count * middle_factor * repeat;

        // The center of the delimiter is placed at the center of the axis. Note
        // that in this context, "center" means that the delimiter should be
        // centered around the axis in the current style, while normally it is
        // centered around the axis in textstyle.
        let mut axis_height = self.options.metrics().axis_height;
        if center {
            axis_height *= self.options.size_multiplier();
        }
        // Calculate the depth
        let depth = real_height / 2.0 - axis_height;

        // Now, we start building the pieces that will go into the vlist
        // Keep a list of the pieces of the stacked delimiter
        let mut stack: Vec<VListItem> = Vec::new();
        if let Some((label, width)) = parts.svg {
            // Instead of stacking glyphs, create a single SVG.
            // This evades browser problems with imprecise positioning of spans.
            let mid_height = real_height - top - bottom;
            let view_box_height = thousandths(real_height);
            let height = view_box_height / 1000.0;
            let svg = fixed_svg(
                tall_delim_path(label, thousandths(mid_height) as i64),
                width / 1000.0,
                height,
                [width, view_box_height],
                Align::Center,
                self.options,
            );
            stack.push(svg.into());
        } else {
            // Stack glyphs. Start by adding the bottom symbol.
            // The parts overlap a little so that there is no gap between them.
            const LAP: f64 = 0.008;
            let glyph = |symbol: &str| -> VListItem {
                let glyph = make_symbol(symbol, font, font, self.mode, None, None, NO_FONT_CLASS);
                LayoutBox::span(None, vec![glyph], None).into()
            };
            let repeated = |height: f64| self.repeated(parts.repeat, height).into();
            stack.push(glyph(parts.bottom));
            stack.push(VListItem::Kern(-LAP));
            match parts.middle {
                None => stack.push(repeated(real_height - top - bottom + 2.0 * LAP)),
                Some(symbol) => {
                    // When there is a middle bit, we need the middle part and two repeated
                    // sections
                    let height = (real_height - top - bottom - middle) / 2.0 + 2.0 * LAP;
                    stack.push(repeated(height));
                    stack.push(VListItem::Kern(-LAP));
                    stack.push(glyph(symbol));
                    stack.push(VListItem::Kern(-LAP));
                    stack.push(repeated(height));
                }
            }
            // Add the top symbol
            stack.push(VListItem::Kern(-LAP));
            stack.push(glyph(parts.top));
        }

        // Finally, build the vlist
        let new_options = self.options.with_base_style(MathStyle::Text);
        let inner = make_vlist(VListPosition::Bottom(depth), stack);
        let inner = LayoutBox::span(None, vec![inner], Some(&new_options));
        self.style_wrap(inner, MathStyle::Text)
    }

    /// The repeated part, drawn as one.
    fn repeated(&self, symbol: &str, height: f64) -> LayoutBox {
        let ch = symbol.chars().next().unwrap_or_default();
        let metrics = [FontId::Size4Regular, FontId::Size1Regular]
            .into_iter()
            .find_map(|font| get_char_metrics_for_mode(font, u32::from(ch), false));
        let width = metrics.map_or(0.0, |metrics| metrics.width);
        let view_box_height = thousandths(height);
        fixed_svg(
            inner_path(ch, view_box_height as i64),
            width,
            height,
            [width * 1000.0, view_box_height],
            Align::Left,
            self.options,
        )
    }

    /// Used to create a delimiter of a specific size, where `size` is 1, 2, 3, or 4.
    pub fn sized(&self, delim: &str, size: u8) -> ParseResult<LayoutBox> {
        let delim = with_angles(delim);
        // Sized delimiters are never centered.
        if stacks_when_large(delim) || never_stacks(delim) {
            Ok(self.large(delim, size, false))
        } else if always_stacks(delim) {
            Ok(self.stacked(delim, SIZE_TO_MAX_HEIGHT[usize::from(size)], false))
        } else {
            Err(ParseError::msg(format!("Illegal delimiter: '{delim}'")))
        }
    }

    /// Make a delimiter of a given height+depth, with optional centering. Here, we
    /// traverse the sequences, and create a delimiter that the sequence tells us to.
    pub fn custom_sized(&self, delim: &str, height: f64, center: bool) -> LayoutBox {
        let delim = with_angles(delim);
        // Get the delimiter from font glyphs.
        // Depending on the sequence element we decided on, call the
        // appropriate function.
        match delim_type(delim, height, self.options) {
            DelimType::Small(style) => self.small(delim, style, center),
            DelimType::Large(size) => self.large(delim, size, center),
            DelimType::Stack => self.stacked(delim, height, center),
        }
    }

    /// Make a delimiter for use with `\left` and `\right`, given a height and depth
    /// of an expression that the delimiters surround.
    pub fn left_right(&self, delim: &str, height: f64, depth: f64) -> LayoutBox {
        let metrics = self.options.metrics();
        // We always center \left/\right delimiters, so the axis is always shifted
        let axis_height = metrics.axis_height * self.options.size_multiplier();
        // Taken from TeX source, tex.web, function make_left_right
        const DELIMITER_FACTOR: f64 = 901.0;
        let delimiter_extend = 5.0 / metrics.pt_per_em;
        let max_dist_from_axis = (height - axis_height).max(depth + axis_height);
        let total_height = (max_dist_from_axis / 500.0 * DELIMITER_FACTOR)
            .max(2.0 * max_dist_from_axis - delimiter_extend);
        // Finally, we defer to `custom_sized` with our calculated total height
        self.custom_sized(delim, total_height, true)
    }
}

/// As `Math.round`, which rounds halves up.
fn thousandths(em: f64) -> f64 {
    (em * 1000.0 + 0.5).floor()
}

struct StackedParts<'a> {
    top: &'a str,
    middle: Option<&'a str>,
    repeat: &'a str,
    bottom: &'a str,
    font: FontId,
    /// The image it is drawn as and its width.
    svg: Option<(&'static str, f64)>,
}

impl<'a> StackedParts<'a> {
    // We set the parts and font based on the symbol. Note that we use
    // '\u23d0' instead of '|' and '\u2016' instead of '\\|' for the
    // repeats of the arrows
    fn of(delim: &'a str) -> Self {
        const SIZE1: FontId = FontId::Size1Regular;
        const SIZE4: FontId = FontId::Size4Regular;
        let (top, middle, repeat, bottom, font, svg) = match delim {
            "\\uparrow" => (delim, None, "\u{23D0}", "\u{23D0}", SIZE1, None),
            "\\Uparrow" => (delim, None, "\u{2016}", "\u{2016}", SIZE1, None),
            "\\downarrow" => ("\u{23D0}", None, "\u{23D0}", delim, SIZE1, None),
            "\\Downarrow" => ("\u{2016}", None, "\u{2016}", delim, SIZE1, None),
            "\\updownarrow" => ("\\uparrow", None, "\u{23D0}", "\\downarrow", SIZE1, None),
            "\\Updownarrow" => ("\\Uparrow", None, "\u{2016}", "\\Downarrow", SIZE1, None),
            "|" | "\\lvert" | "\\rvert" | "\\vert" => {
                (delim, None, "\u{2223}", delim, SIZE1, Some(("vert", 333.0)))
            }
            "\\|" | "\\lVert" | "\\rVert" | "\\Vert" => (
                delim,
                None,
                "\u{2225}",
                delim,
                SIZE1,
                Some(("doublevert", 556.0)),
            ),
            "[" | "\\lbrack" => (
                "\u{23A1}",
                None,
                "\u{23A2}",
                "\u{23A3}",
                SIZE4,
                Some(("lbrack", 667.0)),
            ),
            "]" | "\\rbrack" => (
                "\u{23A4}",
                None,
                "\u{23A5}",
                "\u{23A6}",
                SIZE4,
                Some(("rbrack", 667.0)),
            ),
            "\\lfloor" | "\u{230A}" => (
                "\u{23A2}",
                None,
                "\u{23A2}",
                "\u{23A3}",
                SIZE4,
                Some(("lfloor", 667.0)),
            ),
            "\\lceil" | "\u{2308}" => (
                "\u{23A1}",
                None,
                "\u{23A2}",
                "\u{23A2}",
                SIZE4,
                Some(("lceil", 667.0)),
            ),
            "\\rfloor" | "\u{230B}" => (
                "\u{23A5}",
                None,
                "\u{23A5}",
                "\u{23A6}",
                SIZE4,
                Some(("rfloor", 667.0)),
            ),
            "\\rceil" | "\u{2309}" => (
                "\u{23A4}",
                None,
                "\u{23A5}",
                "\u{23A5}",
                SIZE4,
                Some(("rceil", 667.0)),
            ),
            "(" | "\\lparen" => (
                "\u{239B}",
                None,
                "\u{239C}",
                "\u{239D}",
                SIZE4,
                Some(("lparen", 875.0)),
            ),
            ")" | "\\rparen" => (
                "\u{239E}",
                None,
                "\u{239F}",
                "\u{23A0}",
                SIZE4,
                Some(("rparen", 875.0)),
            ),
            "\\{" | "\\lbrace" => (
                "\u{23A7}",
                Some("\u{23A8}"),
                "\u{23AA}",
                "\u{23A9}",
                SIZE4,
                None,
            ),
            "\\}" | "\\rbrace" => (
                "\u{23AB}",
                Some("\u{23AC}"),
                "\u{23AA}",
                "\u{23AD}",
                SIZE4,
                None,
            ),
            "\\lgroup" | "\u{27EE}" => ("\u{23A7}", None, "\u{23AA}", "\u{23A9}", SIZE4, None),
            "\\rgroup" | "\u{27EF}" => ("\u{23AB}", None, "\u{23AA}", "\u{23AD}", SIZE4, None),
            "\\lmoustache" | "\u{23B0}" => ("\u{23A7}", None, "\u{23AA}", "\u{23AD}", SIZE4, None),
            "\\rmoustache" | "\u{23B1}" => ("\u{23AB}", None, "\u{23AA}", "\u{23A9}", SIZE4, None),
            _ => (delim, None, delim, delim, SIZE1, None),
        };
        Self {
            top,
            middle,
            repeat,
            bottom,
            font,
            svg,
        }
    }
}

/// The root sign and its line over something of a height, as wide as the column it is in.
pub struct RootImage {
    pub image: LayoutBox,
    /// Where what is under the line starts.
    pub advance_width: f64,
    pub rule_width: f64,
}

/// Make a sqrt image of the given height,
pub fn make_root_image(height: f64, options: &LayoutOptions) -> RootImage {
    /// All surds have 0.08em padding above the vinculum inside the SVG.
    /// That keeps browser span height rounding error from pinching the line.
    const PAD: f64 = 0.08;
    // Define a newOptions that removes the effect of size changes such as \Huge.
    // We don't pick different a height surd for \Huge. For it, we scale up.
    let new_options = options.with_base_sizing();
    // Pick the desired surd glyph from a sequence of surds.
    let mut size_multiplier = new_options.size_multiplier();
    let delim = delim_type("\\surd", height * size_multiplier, &new_options);
    // Create a span containing an SVG image of a sqrt symbol.
    // extraVinculum, which `minRuleThickness` would add, is 0 throughout.
    let (path, view_box_height, tex_height, span_height, min_width, advance_width) = match delim {
        DelimType::Small(_) => {
            // Get an SVG that is derived from glyph U+221A in font KaTeX-Main.
            // 1000 unit normal glyph height.
            if height < 1.0 {
                size_multiplier = 1.0; // mimic a \textfont radical
            } else if height < 1.4 {
                size_multiplier = 0.7; // mimic a \scriptfont radical
            }
            (
                path("sqrtMain"),
                1080,
                1.0 / size_multiplier,
                (1.0 + PAD) / size_multiplier,
                0.853,
                0.833 / size_multiplier,
            )
        }
        DelimType::Large(size) => {
            // These SVGs come from fonts: KaTeX_Size1, _Size2, etc.
            let max_height = SIZE_TO_MAX_HEIGHT[usize::from(size)];
            let name = ["", "sqrtSize1", "sqrtSize2", "sqrtSize3", "sqrtSize4"];
            (
                path(name[usize::from(size)]),
                (1080.0 * max_height).round() as i64,
                max_height / size_multiplier,
                (max_height + PAD) / size_multiplier,
                1.02,
                1.0 / size_multiplier,
            )
        }
        DelimType::Stack => {
            // Tall sqrt. In TeX, this would be stacked using multiple glyphs.
            // We'll use a single SVG to accomplish the same thing.
            let view_box_height = (1000.0 * height).floor() as i64 + 80;
            (
                tall_root_path(view_box_height),
                view_box_height,
                height,
                height + PAD,
                0.742,
                1.056,
            )
        }
    };
    let mut image = hide_tail_svg(path, min_width, span_height, view_box_height, options);
    image.height = tex_height;
    RootImage {
        image,
        advance_width,
        // Calculate the actual line width.
        // This actually should depend on the chosen font -- e.g. \boldmath
        // should use the thicker surd symbols from e.g. KaTeX_Main-Bold, and
        // have thicker rules.
        rule_width: options.metrics().sqrt_rule_thickness * size_multiplier,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delimiters_grow_with_their_content() {
        let options = LayoutOptions::new(true);
        let of = |delim, height| delim_type(delim, height, &options);
        assert_eq!(of("(", 0.5), DelimType::Small(MathStyle::Text));
        assert_eq!(of("(", 1.1), DelimType::Large(1));
        assert_eq!(of("(", 2.9), DelimType::Large(4));
        assert_eq!(of("(", 3.1), DelimType::Stack);
        assert_eq!(of("\\langle", 9.0), DelimType::Large(4));
        assert_eq!(of("|", 1.1), DelimType::Stack);
    }

    #[test]
    fn the_smallest_delimiter_is_only_for_the_smallest_style() {
        let options = LayoutOptions::new(true).with_style(MathStyle::ScriptScript);
        assert_eq!(
            delim_type("(", 0.1, &options),
            DelimType::Small(MathStyle::ScriptScript)
        );
    }
}
