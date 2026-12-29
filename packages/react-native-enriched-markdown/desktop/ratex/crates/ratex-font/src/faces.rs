//! The KaTeX fonts themselves: their files, glyphs and advances.
//!
//! They have no kerning and no ligatures, so a glyph's advance is all there is to know about its
//! width. KaTeX's own table rounds widths to five digits and is not what a browser goes by.

use std::sync::OnceLock;

use ttf_parser::Face;

use crate::FontId;

/// A glyph of a KaTeX font.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u16,
    /// Advance width in em.
    pub advance: f64,
}

macro_rules! font {
    ($name:literal) => {
        include_bytes!(concat!("../../../fonts/KaTeX_", $name, ".ttf"))
    };
}

/// The font file.
pub fn font_data(font: FontId) -> &'static [u8] {
    match font {
        FontId::AmsRegular => font!("AMS-Regular"),
        FontId::CaligraphicRegular => font!("Caligraphic-Regular"),
        FontId::FrakturRegular => font!("Fraktur-Regular"),
        FontId::FrakturBold => font!("Fraktur-Bold"),
        FontId::MainBold => font!("Main-Bold"),
        FontId::MainBoldItalic => font!("Main-BoldItalic"),
        FontId::MainItalic => font!("Main-Italic"),
        FontId::MainRegular => font!("Main-Regular"),
        FontId::MathBoldItalic => font!("Math-BoldItalic"),
        FontId::MathItalic => font!("Math-Italic"),
        FontId::SansSerifBold => font!("SansSerif-Bold"),
        FontId::SansSerifItalic => font!("SansSerif-Italic"),
        FontId::SansSerifRegular => font!("SansSerif-Regular"),
        FontId::ScriptRegular => font!("Script-Regular"),
        FontId::Size1Regular => font!("Size1-Regular"),
        FontId::Size2Regular => font!("Size2-Regular"),
        FontId::Size3Regular => font!("Size3-Regular"),
        FontId::Size4Regular => font!("Size4-Regular"),
        FontId::TypewriterRegular => font!("Typewriter-Regular"),
    }
}

/// The glyph a font has for a character, if it has one.
pub fn glyph(font: FontId, character: char) -> Option<Glyph> {
    let face = face(font);
    let id = face.glyph_index(character)?;
    let advance = face.glyph_hor_advance(id)?;
    Some(Glyph {
        id: id.0,
        advance: f64::from(advance) / f64::from(face.units_per_em()),
    })
}

/// How far a font reaches above and below the baseline, in em.
pub fn ascent_and_descent(font: FontId) -> (f64, f64) {
    let face = face(font);
    let em = f64::from(face.units_per_em());
    (
        f64::from(face.ascender()) / em,
        f64::from(-face.descender()) / em,
    )
}

fn face(font: FontId) -> &'static Face<'static> {
    static FACES: [OnceLock<Face<'static>>; FontId::ALL.len()] =
        [const { OnceLock::new() }; FontId::ALL.len()];
    FACES[font as usize]
        .get_or_init(|| Face::parse(font_data(font), 0).expect("the bundled fonts are valid"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_has_a_file() {
        for font in FontId::ALL {
            assert_eq!(face(font).units_per_em(), 1000, "{font}");
        }
    }

    #[test]
    fn advances_come_from_the_font() {
        let glyph = glyph(FontId::MathItalic, 'x').unwrap();
        assert_eq!(glyph.advance, 0.572);
    }

    #[test]
    fn characters_the_font_lacks_have_no_glyph() {
        assert_eq!(glyph(FontId::MainRegular, '中'), None);
    }
}
