//! The cell grid: which font, how big a cell is, and where cells fall on the
//! device's pixels.

use std::sync::Arc;

use gpui::{
    font, hsla, px, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Pixels, TextRun,
    WindowTextSystem,
};

use super::sprites::Cell;

/// The app's default terminal font size.
const DEFAULT_FONT_SIZE: f32 = 13.;

#[cfg(target_os = "macos")]
const PLATFORM_MONOSPACE: &str = "Menlo";
#[cfg(target_os = "windows")]
const PLATFORM_MONOSPACE: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PLATFORM_MONOSPACE: &str = "DejaVu Sans Mono";

/// A character of the font's full width, and enough of them that rounding their
/// positions does not matter.
const SAMPLE: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";

/// The font a view asked for. An empty family or a size of zero, which is what
/// an unset prop holds, means the default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontSpec {
    /// A CSS font list, such as `"JetBrains Mono", monospace`.
    pub family: String,
    pub size: f32,
}

/// The gap between a character and an underline that it crosses.
pub const PARTING: f32 = 1.5;

/// All lengths but the font sizes are a whole number of device pixels. They are
/// what xterm.js makes of the same font, so that a terminal has the same grid in
/// every Paseo app.
#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    pub font: Font,
    pub font_size: Pixels,
    pub cell_width: Pixels,
    pub line_height: Pixels,
    /// From the top of a row.
    pub baseline: Pixels,
    pub scale: f32,
}

impl Metrics {
    pub fn measure(spec: &FontSpec, scale: f32, text: &WindowTextSystem) -> Metrics {
        let font = resolve_font(&spec.family, &text.all_font_names());
        let font_size = px(if spec.size > 0. {
            spec.size
        } else {
            DEFAULT_FONT_SIZE
        });
        let sample = text.shape_line(
            SAMPLE.into(),
            font_size,
            &[TextRun {
                len: SAMPLE.len(),
                font: font.clone(),
                color: hsla(0., 0., 0., 1.),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        let advance = sample.width / SAMPLE.len() as f32;
        Self::fit(
            font,
            font_size,
            advance,
            sample.ascent,
            sample.descent,
            scale,
        )
    }

    fn fit(
        font: Font,
        font_size: Pixels,
        advance: Pixels,
        ascent: Pixels,
        descent: Pixels,
        scale: f32,
    ) -> Metrics {
        let [advance, ascent, descent] =
            [advance, ascent, descent].map(|length| f32::from(length).abs());
        // A browser rounds the ascent and the descent before it adds them up.
        // The scale is a 32 bit number: at 2.4, which it is a little above, a height of 15
        // makes 37 pixels in a browser.
        let height = f64::from(ascent.round() + descent.round()) * f64::from(scale);
        let height = height.ceil().max(1.) as f32;
        Metrics {
            font,
            font_size,
            // An advance that is whole must not lose a pixel to its error.
            cell_width: px((advance * scale + 0.001).floor().max(1.) / scale),
            line_height: px(height / scale),
            // The descent of the font at its size on the device.
            baseline: px((height - (descent * scale).round()) / scale),
            scale,
        }
    }

    pub fn font_for(&self, bold: bool, italic: bool) -> Font {
        let mut font = self.font.clone();
        if bold {
            font.weight = FontWeight::BOLD;
        }
        if italic {
            font.style = FontStyle::Italic;
        }
        font
    }

    pub fn cell(&self) -> Cell {
        let device = |length: Pixels| f32::from(length) * self.scale;
        Cell {
            width: device(self.cell_width).round() as i32,
            height: device(self.line_height).round() as i32,
            scale: self.scale,
            font_size: device(self.font_size),
        }
    }

    /// The thickness of the cursor, in device pixels: a logical one.
    pub fn stroke(&self) -> i32 {
        self.scale.round().max(1.) as i32
    }

    /// The thickness of an underline and an overline, in device pixels.
    pub fn underline(&self) -> i32 {
        self.share_of_font(15.)
    }

    /// How far under the row an underline ends, in device pixels.
    pub fn underline_overhang(&self) -> i32 {
        self.underline() / 2
    }

    /// How far a character may reach under the baseline without coming near an
    /// underline.
    pub fn free_descent(&self) -> Pixels {
        let above = 2 * (self.underline() - self.underline_overhang());
        let room = self.line_height - self.baseline - px(above as f32 / self.scale + PARTING);
        room.max(px(0.))
    }

    pub fn strikethrough(&self) -> i32 {
        self.share_of_font(10.)
    }

    fn share_of_font(&self, share: f32) -> i32 {
        let size = f32::from(self.font_size) * self.scale;
        ((size + 0.001) / share).floor().max(1.) as i32
    }
}

/// Where GPUI puts the baseline of a line of `line_height`.
pub fn baseline(line_height: Pixels, ascent: Pixels, descent: Pixels) -> Pixels {
    (line_height - ascent - descent) / 2. + ascent
}

/// The first installed family of a CSS font list, with the other installed ones
/// as fallbacks for the glyphs it lacks.
fn resolve_font(list: &str, installed: &[String]) -> Font {
    let mut families: Vec<String> = Vec::new();
    for name in list.split(',') {
        let name = name.trim().trim_matches(['"', '\'']);
        let name = match name {
            "monospace" | "ui-monospace" => PLATFORM_MONOSPACE,
            name => name,
        };
        let installed = installed
            .iter()
            .find(|family| family.eq_ignore_ascii_case(name));
        if let Some(family) = installed {
            if !families.contains(family) {
                families.push(family.clone());
            }
        }
    }
    let mut families = families.into_iter();
    let mut resolved = font(
        families
            .next()
            .unwrap_or_else(|| PLATFORM_MONOSPACE.to_string()),
    );
    // Fonts for code have their ligatures in `calt`. What is in `liga`, such as fi,
    // is for prose.
    resolved.features = FontFeatures(Arc::new(vec![("liga".into(), 0)]));
    let fallbacks: Vec<String> = families.collect();
    if !fallbacks.is_empty() {
        resolved.fallbacks = Some(FontFallbacks::from_fonts(fallbacks));
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> Vec<String> {
        ["JetBrains Mono", "Menlo", "DejaVu Sans Mono", "Consolas"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn a_font_list_resolves_to_its_installed_families() {
        let font = resolve_font(
            "\"Missing\", 'jetbrains mono', Nope, monospace",
            &installed(),
        );

        assert_eq!(font.family.as_ref(), "JetBrains Mono");
        assert_eq!(
            font.fallbacks.unwrap().fallback_list(),
            [PLATFORM_MONOSPACE]
        );
    }

    #[test]
    fn a_cell_is_the_one_a_browser_measures() {
        // Menlo's, and the cells xterm.js has with it.
        for (size, scale, width, height, baseline) in [
            (12., 2., 7., 14., 11.),
            (13., 2., 7.5, 15., 12.),
            (13., 1., 7., 15., 12.),
            (13., 2.4, 18. / 2.4, 37. / 2.4, 30. / 2.4),
        ] {
            let metrics = Metrics::fit(
                font("Menlo"),
                px(size),
                px(size * 0.602),
                px(size * 0.928),
                px(size * 0.236),
                scale,
            );

            let cell = [metrics.cell_width, metrics.line_height, metrics.baseline];
            assert_eq!(cell, [width, height, baseline].map(px), "{size} at {scale}");
            // An o overshoots the baseline, a g comes down to the underline.
            let free = f32::from(metrics.free_descent()) / size;
            assert!(free < 0.2, "{size} at {scale}: {free}");
            assert!(scale < 2. || free > 0.015, "{size} at {scale}: {free}");
        }
    }

    #[test]
    fn an_unusable_font_list_falls_back_to_the_platform_font() {
        for list in ["", "Nope, Missing"] {
            let font = resolve_font(list, &installed());
            assert_eq!(font.family.as_ref(), PLATFORM_MONOSPACE, "{list:?}");
        }
    }
}
