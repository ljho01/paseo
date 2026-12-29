//! Fonts from CSS font lists, text measured as Chrome measures it, and glyphs to
//! draw it with.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use gpui::{
    font, px, Font, FontId, FontStyle, FontWeight, GlyphId, LineLayout, TextRun, TextSystem,
    WindowTextSystem,
};
use unicode_linebreak::BreakOpportunity;

const SYSTEM_UI: &str = ".SystemUIFont";

/// What Chrome's generic families are.
#[cfg(target_os = "macos")]
const GENERIC: [(&str, &str); 3] = [
    ("sans-serif", "Helvetica"),
    ("serif", "Times"),
    ("monospace", "Menlo"),
];
#[cfg(target_os = "windows")]
const GENERIC: [(&str, &str); 3] = [
    ("sans-serif", "Arial"),
    ("serif", "Times New Roman"),
    ("monospace", "Consolas"),
];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const GENERIC: [(&str, &str); 3] = [
    ("sans-serif", "DejaVu Sans"),
    ("serif", "DejaVu Serif"),
    ("monospace", "DejaVu Sans Mono"),
];

static TEXT_SYSTEM: OnceLock<Arc<TextSystem>> = OnceLock::new();

/// Makes the app's fonts available to threads that have no `App`.
pub fn set_text_system(system: Arc<TextSystem>) {
    let _ = TEXT_SYSTEM.set(system);
}

/// A shaper to use once: what it shapes stays in it until a window's frame
/// ends, which never happens to this one.
fn shaper() -> Option<WindowTextSystem> {
    Some(WindowTextSystem::new(TEXT_SYSTEM.get()?.clone()))
}

/// A font as a style names it.
pub struct Face {
    pub families: String,
    font: Font,
}

impl Face {
    pub fn new(families: &str, weight: f64, italic: bool) -> Self {
        let mut font = family(families);
        font.weight = FontWeight(weight as f32);
        if italic {
            font = font.italic();
        }
        Face {
            families: families.to_string(),
            font,
        }
    }

    pub fn weight(&self) -> f32 {
        self.font.weight.0
    }

    pub fn is_italic(&self) -> bool {
        self.font.style != FontStyle::Normal
    }
}

/// The first installed family of a CSS font list.
fn family(list: &str) -> Font {
    static RESOLVED: LazyLock<Mutex<HashMap<String, Font>>> = LazyLock::new(Mutex::default);

    if let Some(font) = RESOLVED.lock().unwrap().get(list) {
        return font.clone();
    }
    let installed = TEXT_SYSTEM.get().map(|system| system.all_font_names());
    let resolved = font(resolve_family(list, &installed.unwrap_or_default()));
    RESOLVED
        .lock()
        .unwrap()
        .insert(list.to_string(), resolved.clone());
    resolved
}

fn resolve_family(list: &str, installed: &[String]) -> String {
    let named = |name: &str| {
        if name == "system-ui" || name == "-apple-system" {
            return Some(SYSTEM_UI.to_string());
        }
        let generic = GENERIC.iter().find(|(generic, _)| *generic == name);
        let name = generic.map_or(name, |(_, family)| family);
        let is_name = |family: &&String| family.eq_ignore_ascii_case(name);
        generic
            .map(|(_, family)| (*family).to_string())
            .or_else(|| installed.iter().find(is_name).cloned())
    };
    list.split(',')
        .map(|name| name.trim().trim_matches(['"', '\'']))
        .find_map(named)
        .unwrap_or_else(|| GENERIC[1].1.to_string())
}

fn shape(text: &str, face: &Face, size: f64, shaper: &WindowTextSystem) -> Arc<LineLayout> {
    let run = TextRun {
        len: text.len(),
        font: face.font.clone(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    shaper.layout_line(text, px(size as f32), &[run], None)
}

/// The ascent, the descent and the x-height, then where the caret is before each
/// UTF-16 unit of `text` and after the last one.
pub fn measure(text: &str, face: &Face, size: f64) -> Vec<f64> {
    let Some(shaper) = shaper() else {
        return vec![0.; text.encode_utf16().count() + 4];
    };
    let font = shaper.resolve_font(&face.font);
    let em = px(size as f32);
    let ascent = f64::from(f32::from(shaper.ascent(font, em)));
    let descent = f64::from(f32::from(shaper.descent(font, em))).abs();
    // Chrome takes the height of the letter, not what the font says of it.
    let x_height = shaper
        .typographic_bounds(font, em, 'x')
        .map_or(size / 2., |bounds| {
            f64::from(f32::from(bounds.origin.y + bounds.size.height))
        });

    let mut numbers = vec![
        ascent + extra_ascent(&face.font.family, ascent + descent),
        descent,
        x_height,
    ];
    let line = shape(text, face, size, &shaper);
    for (index, character) in text.char_indices() {
        let x = f64::from(f32::from(line.x_for_index(index)));
        numbers.extend(std::iter::repeat_n(x, character.len_utf16()));
    }
    numbers.push(f64::from(f32::from(line.width)));
    numbers
}

/// Chrome makes three old Mac fonts as high as the Windows fonts that pages are
/// written for.
fn extra_ascent(family: &str, height: f64) -> f64 {
    if cfg!(target_os = "macos") && ["Times", "Helvetica", "Courier"].contains(&family) {
        (height * 0.15 + 0.5).floor()
    } else {
        0.
    }
}

/// The UTF-16 offsets where a line of `text` may end.
pub fn line_breaks(text: &str) -> Vec<f64> {
    let mut units = 0;
    let mut counted = 0;
    unicode_linebreak::linebreaks(text)
        .filter(|&(at, kind)| kind == BreakOpportunity::Mandatory || !is_within_path(text, at))
        .map(|(at, _)| {
            units += text[counted..at].encode_utf16().count();
            counted = at;
            units as f64
        })
        .collect()
}

/// Chrome keeps `a/b` together, where Unicode allows a break.
fn is_within_path(text: &str, at: usize) -> bool {
    text[..at].ends_with('/')
}

/// A glyph of a line of text, from where the line starts.
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub font: FontId,
    pub id: GlyphId,
    pub x: f32,
    pub is_emoji: bool,
}

/// The difference between two widths that only comes from rounding.
const ROUNDING: f64 = 0.05;

/// The glyphs of `text`. They are placed for `size` times `scale`, the size that
/// the text was measured at, and spread out if it has to be as wide as `width`.
pub fn glyphs(text: &str, face: &Face, size: f64, scale: f64, width: f64) -> Vec<Glyph> {
    let Some(shaper) = shaper() else {
        return Vec::new();
    };
    let line = shape(text, face, size * scale, &shaper);
    let mut glyphs: Vec<Glyph> = line
        .runs
        .iter()
        .flat_map(|run| {
            run.glyphs.iter().map(|glyph| Glyph {
                font: run.font_id,
                id: glyph.id,
                x: f32::from(glyph.position.x) / scale as f32,
                is_emoji: glyph.is_emoji,
            })
        })
        .collect();
    let missing = width - f64::from(f32::from(line.width)) / scale;
    if missing.abs() > ROUNDING && glyphs.len() > 1 {
        let gap = missing as f32 / (glyphs.len() - 1) as f32;
        for (index, glyph) in glyphs.iter_mut().enumerate() {
            glyph.x += gap * index as f32;
        }
    }
    glyphs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_resolves_to_its_first_installed_or_generic_family() {
        let installed = ["Trebuchet MS", "Verdana"].map(String::from);
        let resolve = |list| resolve_family(list, &installed);

        assert_eq!(resolve("\"trebuchet ms\", verdana, arial"), "Trebuchet MS");
        assert_eq!(resolve("Nope, 'Verdana'"), "Verdana");
        assert_eq!(resolve("Nope, monospace, Verdana"), GENERIC[2].1);
        assert_eq!(resolve("Nope"), GENERIC[1].1);
        assert_eq!(resolve("system-ui"), SYSTEM_UI);
    }

    #[test]
    fn a_line_breaks_after_spaces_and_between_syllables_but_not_in_a_path() {
        assert_eq!(line_breaks("a/b c"), [4., 5.]);
        assert_eq!(line_breaks("한글"), [1., 2.]);
        assert_eq!(line_breaks("🚀 b"), [3., 4.]);
    }
}
