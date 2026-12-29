//! Fonts from CSS font lists, and text shaped with them.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use gpui::{
    font, point, px, App, Font, FontFallbacks, Hsla, LineLayout, Pixels, Rgba, ShapedLine,
    ShapedRun, SharedString, TextAlign, TextRun, TextSystem, Window, WindowTextSystem,
};

const SYSTEM_UI: &str = ".SystemUIFont";
#[cfg(target_os = "macos")]
const PLATFORM_MONOSPACE: &str = "Menlo";
#[cfg(target_os = "windows")]
const PLATFORM_MONOSPACE: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PLATFORM_MONOSPACE: &str = "DejaVu Sans Mono";

static TEXT_SYSTEM: OnceLock<Arc<TextSystem>> = OnceLock::new();

/// Makes the app's fonts available to threads that have no `App`.
pub fn set_text_system(system: Arc<TextSystem>) {
    let _ = TEXT_SYSTEM.set(system);
}

/// A shaper to use once: what it shapes stays in it until a window's frame
/// ends, which never happens to this one.
pub fn shaper() -> Option<WindowTextSystem> {
    Some(WindowTextSystem::new(TEXT_SYSTEM.get()?.clone()))
}

/// The font for a CSS font list: the platform's monospace font if no family of
/// the list is installed.
pub fn code_font(list: &str, system: &TextSystem) -> Font {
    cached_font(list, PLATFORM_MONOSPACE, system)
}

/// The font for a CSS font list: the platform's interface font if no family of
/// the list is installed.
pub fn interface_font(list: &str, system: &TextSystem) -> Font {
    cached_font(list, SYSTEM_UI, system)
}

fn cached_font(list: &str, default: &'static str, system: &TextSystem) -> Font {
    type Resolved = HashMap<(String, &'static str), Font>;
    static RESOLVED: LazyLock<Mutex<Resolved>> = LazyLock::new(Mutex::default);

    let key = (list.to_string(), default);
    if let Some(font) = RESOLVED.lock().unwrap().get(&key) {
        return font.clone();
    }
    let font = resolve_font(list, default, || system.all_font_names());
    RESOLVED.lock().unwrap().insert(key, font.clone());
    font
}

/// The first installed family of a CSS font list, with the other installed ones
/// as fallbacks for the glyphs it lacks.
fn resolve_font(list: &str, default: &str, installed: impl FnOnce() -> Vec<String>) -> Font {
    let named: Vec<&str> = list
        .split(',')
        .map(|name| match name.trim().trim_matches(['"', '\'']) {
            "monospace" | "ui-monospace" => PLATFORM_MONOSPACE,
            "system-ui" | "-apple-system" => SYSTEM_UI,
            name => name,
        })
        .filter(|name| !name.is_empty())
        .collect();
    let always_there = |name: &str| name == PLATFORM_MONOSPACE || name == SYSTEM_UI;
    // Listing the installed fonts is slow, and most lists name none of them.
    let installed = if named.iter().all(|name| always_there(name)) {
        Vec::new()
    } else {
        installed()
    };
    let mut families: Vec<String> = Vec::new();
    for name in named {
        let family = if always_there(name) {
            Some(name)
        } else {
            installed
                .iter()
                .find(|family| family.eq_ignore_ascii_case(name))
                .map(String::as_str)
        };
        if let Some(family) = family.filter(|family| !families.iter().any(|seen| seen == family)) {
            families.push(family.to_string());
        }
    }
    let mut families = families.into_iter();
    let mut resolved = font(families.next().unwrap_or_else(|| default.to_string()));
    let fallbacks: Vec<String> = families.collect();
    if !fallbacks.is_empty() {
        resolved.fallbacks = Some(FontFallbacks::from_fonts(fallbacks));
    }
    resolved
}

/// A 0xAARRGGBB color.
pub fn color(argb: u32) -> Hsla {
    let [a, r, g, b] = argb.to_be_bytes().map(|byte| f32::from(byte) / 255.);
    Rgba { r, g, b, a }.into()
}

/// Says that a line runs from left to right, and takes no room.
const LEFT_TO_RIGHT: &str = "\u{200e}";

/// Whether a line would run from right to left if its first letter had a say, as it
/// has for the system. A browser goes by the element that the line is in.
fn starts_right_to_left(text: &str) -> bool {
    let says = |character: &char| character.is_alphabetic() || *character == '\u{200f}';
    text.chars().find(says).is_some_and(|letter| {
        matches!(
            letter,
            '\u{200f}'
                | '\u{590}'..='\u{8ff}'
                | '\u{fb1d}'..='\u{fdff}'
                | '\u{fe70}'..='\u{fefc}'
                | '\u{10800}'..='\u{10fff}'
                | '\u{1e800}'..='\u{1efff}'
        )
    })
}

/// Shapes `text` as one piece in one font. `colors` holds lengths in bytes that
/// add up to all of it.
pub fn shape(
    text: SharedString,
    font: &Font,
    size: f32,
    colors: &[(usize, u32)],
    system: &WindowTextSystem,
) -> ShapedLine {
    let mut runs: Vec<TextRun> = colors
        .iter()
        .map(|&(len, argb)| TextRun {
            len,
            font: font.clone(),
            color: color(argb),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    let marked = starts_right_to_left(&text);
    let text = if marked {
        runs[0].len += LEFT_TO_RIGHT.len();
        format!("{LEFT_TO_RIGHT}{text}").into()
    } else {
        text
    };
    let mut line = system.shape_line(text, px(size), &runs, None);
    let has_emoji = |run: &ShapedRun| run.glyphs.iter().any(|glyph| glyph.is_emoji);
    if cfg!(target_os = "macos") && line.runs.iter().any(has_emoji) {
        *line = Arc::new(with_canvas_emoji(&line, size));
    }
    if marked {
        line = line.split_at(LEFT_TO_RIGHT.len()).1;
    }
    line
}

/// How wide Chromium sets an emoji on a canvas, which is where it draws a diff. The
/// pictures of Apple's font are wider than its small sizes, and only in the text of a
/// page does Chromium take the size in device pixels, where they are not.
fn canvas_emoji_width(size: f32) -> f32 {
    size.max((size * 1.25).min(size / 2. + 12.)).round()
}

/// `line` with its emoji as wide as on a canvas.
fn with_canvas_emoji(line: &LineLayout, size: f32) -> LineLayout {
    let mut runs = line.runs.clone();
    let mut starts: Vec<Pixels> = runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.position.x))
        .skip(1)
        .collect();
    starts.push(line.width);
    let mut moved = px(0.);
    let glyphs = runs.iter_mut().flat_map(|run| &mut run.glyphs);
    for (glyph, end) in glyphs.zip(starts) {
        let width = end - glyph.position.x;
        glyph.position.x += moved;
        // Parts of a sequence the font has no single picture for can take no room.
        if glyph.is_emoji && width > px(0.) {
            moved += px(canvas_emoji_width(size)) - width;
        }
    }
    LineLayout {
        font_size: line.font_size,
        width: line.width + moved,
        ascent: line.ascent,
        descent: line.descent,
        runs,
        len: line.len,
    }
}

pub fn shape_plain(
    text: impl Into<SharedString>,
    font: &Font,
    size: f32,
    argb: u32,
    system: &WindowTextSystem,
) -> ShapedLine {
    let text = text.into();
    let len = text.len();
    shape(text, font, size, &[(len, argb)], system)
}

pub fn paint_text(
    line: &ShapedLine,
    x: Pixels,
    baseline: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    // A line as high as its font has its baseline at the ascent.
    let height = line.ascent + line.descent;
    let origin = point(x, baseline - line.ascent);
    // A glyph that cannot be drawn would fail again on every frame.
    let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
}

/// Walks UTF-16 offsets into `text`, which only go forward, to byte offsets.
pub struct Utf16Offsets<'a> {
    text: &'a str,
    units: usize,
    bytes: usize,
}

impl<'a> Utf16Offsets<'a> {
    pub fn new(text: &'a str) -> Self {
        Utf16Offsets {
            text,
            units: 0,
            bytes: 0,
        }
    }

    /// The first character boundary at or after `units`.
    pub fn byte(&mut self, units: usize) -> usize {
        for character in self.text[self.bytes..].chars() {
            if self.units >= units {
                break;
            }
            self.units += character.len_utf16();
            self.bytes += character.len_utf8();
        }
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontId, GlyphId, ShapedGlyph};

    fn installed() -> Vec<String> {
        ["JetBrains Mono", "Inter"].map(String::from).to_vec()
    }

    #[test]
    fn a_font_list_resolves_to_its_installed_families() {
        let font = resolve_font(
            "\"Missing\", 'jetbrains mono', Nope, monospace, ui-monospace",
            SYSTEM_UI,
            installed,
        );

        assert_eq!(font.family.as_ref(), "JetBrains Mono");
        assert_eq!(
            font.fallbacks.unwrap().fallback_list(),
            [PLATFORM_MONOSPACE]
        );
    }

    #[test]
    fn an_unusable_font_list_falls_back_to_the_default() {
        for list in ["", "normal", "Nope, Missing"] {
            for default in [PLATFORM_MONOSPACE, SYSTEM_UI] {
                let font = resolve_font(list, default, installed);
                assert_eq!(font.family.as_ref(), default, "{list:?}");
            }
        }
    }

    #[test]
    fn generic_families_do_not_list_the_installed_fonts() {
        let font = resolve_font(
            "system-ui, monospace",
            PLATFORM_MONOSPACE,
            || unreachable!(),
        );
        assert_eq!(font.family.as_ref(), SYSTEM_UI);
    }

    /// Widths that `measureText` gives in Chromium.
    #[test]
    fn emoji_are_as_wide_as_on_a_canvas() {
        let sizes = [9., 11., 12., 12.5, 13., 14., 15., 17., 20., 23., 24., 28.];
        assert_eq!(
            sizes.map(canvas_emoji_width),
            [11., 14., 15., 16., 16., 18., 19., 21., 22., 24., 24., 28.]
        );
    }

    #[test]
    fn text_moves_with_the_emoji_before_it() {
        let glyph = |(index, (x, is_emoji))| ShapedGlyph {
            id: GlyphId(0),
            position: point(px(x), px(0.)),
            index,
            is_emoji,
        };
        // A letter, a picture, a part of it without room, another picture and a letter.
        let glyphs = [
            (0., false),
            (7., true),
            (19., true),
            (19., true),
            (31., false),
        ];
        let line = LineLayout {
            width: px(38.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: glyphs.into_iter().enumerate().map(glyph).collect(),
            }],
            ..Default::default()
        };

        let line = with_canvas_emoji(&line, 12.);

        let starts = line.runs[0].glyphs.iter().map(|glyph| glyph.position.x);
        assert_eq!(starts.collect::<Vec<_>>(), [0., 7., 22., 22., 37.].map(px));
        assert_eq!(line.width, px(44.));
    }

    #[test]
    fn utf16_offsets_become_byte_offsets() {
        let mut offsets = Utf16Offsets::new("a한🚀b");

        let bytes = [0, 1, 2, 4, 5, 9].map(|units| offsets.byte(units));

        assert_eq!(bytes, [0, 1, 4, 8, 9, 9]);
    }

    #[test]
    fn a_line_runs_from_right_to_left_by_its_first_letter() {
        for text in ["שלום hello", "- 1. عربي then", "\u{200f}abc", "𞤀𞤣"] {
            assert!(starts_right_to_left(text), "{text}");
        }
        for text in ["", "hello שלום", "12 / {}", "한글 عربي"] {
            assert!(!starts_right_to_left(text), "{text}");
        }
    }
}
