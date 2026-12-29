//! Lays out formulas the way KaTeX and its style sheet do in a browser.

pub mod delimiter;
pub mod engine;
pub mod katex_svg;
pub mod layout_box;
pub mod layout_options;
pub mod spacing;
mod svg_geometry;
pub mod to_display;
mod units;
pub mod vbox;

use std::cell::Cell;

use ratex_parser::{parse_tree, ParseResult};

pub use engine::layout;
pub use katex_svg::Fit;
pub use layout_box::{BoxContent, FallbackText, LayoutBox, LineBox};
pub use layout_options::LayoutOptions;
pub use to_display::{
    to_display_list, Base, DisplayItem, DisplayLine, DisplayList, Rect, Shape, Tag,
};

/// Measures characters that a KaTeX font lacks.
pub trait FallbackFonts {
    /// The width of `text`, in physical pixels like the font size `size`. The width of an emoji
    /// does not grow evenly with that.
    fn advance(&self, text: &FallbackText, size: f64) -> f64;
}

/// For formulas without such characters.
pub struct NoFallbackFonts;

impl FallbackFonts for NoFallbackFonts {
    fn advance(&self, _: &FallbackText, _: f64) -> f64 {
        0.0
    }
}

/// What a formula depends on besides its source.
#[derive(Clone)]
pub struct Page<'a> {
    /// The font size of the formula in pixels.
    pub font_size: f64,
    /// How many physical pixels a pixel has, which line heights are rounded to.
    pub device_scale: f64,
    pub fallback: &'a dyn FallbackFonts,
    /// How many equations have a number so far.
    pub equations: Cell<u32>,
}

impl Default for Page<'_> {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            device_scale: 1.0,
            fallback: &NoFallbackFonts,
            equations: Cell::new(0),
        }
    }
}

impl Page<'_> {
    /// The font size of the formula in physical pixels.
    fn font(&self) -> f64 {
        f64::from((self.font_size * self.device_scale) as f32)
    }
}

/// Lay out a formula.
pub fn display_list(source: &str, is_display: bool, page: &Page) -> ParseResult<DisplayList> {
    let tree = parse_tree(source, is_display)?;
    let formula = layout(&tree, &LayoutOptions::new(is_display), page)?;
    Ok(to_display_list(formula, is_display, page))
}
