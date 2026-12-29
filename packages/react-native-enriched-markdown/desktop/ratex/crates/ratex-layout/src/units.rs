//! Lengths as Chrome has them: in 64ths of a physical pixel.

const UNITS: f64 = 64.0;

/// A length of a `style` attribute, where an em has `font` pixels.
pub fn length(em: f64, font: f64) -> f64 {
    sheet_length(written(em), font)
}

/// A length of KaTeX's style sheet.
pub fn sheet_length(em: f64, font: f64) -> f64 {
    cut(f64::from((em * font) as f32))
}

/// A length as KaTeX writes it into a `style` attribute: with four decimals.
pub fn written(em: f64) -> f64 {
    let scaled = em * 1e4;
    let rounded = scaled.round();
    if ((scaled - rounded).abs() - 0.5).abs() < 1e-6 {
        // Which side a half is on depends on digits that are lost above.
        return format!("{em:.4}").parse().unwrap_or(em);
    }
    rounded / 1e4
}

/// The size text has where the style sheet asks for `font`. Chrome keeps two decimals.
pub fn text_size(font: f64) -> f64 {
    f64::from((font as f32 * 100.0).trunc()) / 100.0
}

/// How far a glyph moves the text on. HarfBuzz counts in 65536ths of a pixel.
pub fn glyph_advance(width: f64) -> f64 {
    (f64::from(width as f32) * 65536.0).floor() / 65536.0
}

/// The room of text, which is never less than its width.
pub fn text_width(width: f64) -> f64 {
    (f64::from(width as f32) * UNITS).ceil() / UNITS
}

/// A line height that is a factor. It is of the font size in whole units.
pub fn line_height(factor: f64, font: f64) -> f64 {
    part((font * UNITS).round() / UNITS, factor)
}

/// A part of a length.
pub fn part(length: f64, part: f64) -> f64 {
    cut(length * part)
}

/// What is left over goes, below zero as well.
fn cut(pixels: f64) -> f64 {
    (pixels * UNITS).trunc() / UNITS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_have_whole_units() {
        assert_eq!(length(0.2778, 10.0), 177.0 / 64.0);
        assert_eq!(length(-0.2778, 10.0), -177.0 / 64.0);
        assert_eq!(text_width(2.778), 178.0 / 64.0);
        assert_eq!(part(3.0 / 64.0, 0.5), 1.0 / 64.0);
        assert_eq!(line_height(1.2, 18.15), 1394.0 / 64.0);
        assert_eq!(line_height(1.2, 36.3), 2787.0 / 64.0);
    }

    #[test]
    fn text_has_two_decimals() {
        assert_eq!(text_size(4.5375), 4.53);
        // Not 18.14, which is what is left of the nearest 32 bit number.
        assert_eq!(text_size(18.15), 18.15);
    }

    #[test]
    fn a_half_goes_where_its_last_digits_say() {
        // Both end in 5 only when they are written with five digits.
        assert_eq!(written(0.86225), 0.8622);
        assert_eq!(written(0.00005), 0.0001);
        assert_eq!(written(-0.27778), -0.2778);
    }
}
