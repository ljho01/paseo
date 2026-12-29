//! Fonts from CSS font lists, their metrics as Chromium rounds them, and text
//! shaped with them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use gpui::{
    font, point, px, App, Font, FontFallbacks, FontId, Hsla, Pixels, Rgba, ShapedLine,
    SharedString, TextAlign, TextRun, TextSystem, Window, WindowTextSystem,
};
use icu_segmenter::GraphemeClusterSegmenter;
use react_native_gpui::host_component::{device_font_size, whole_pixels};

const SYSTEM_UI: &str = ".SystemUIFont";
#[cfg(target_os = "macos")]
const PLATFORM_MONOSPACE: &str = "Menlo";
#[cfg(target_os = "windows")]
const PLATFORM_MONOSPACE: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PLATFORM_MONOSPACE: &str = "DejaVu Sans Mono";

/// Shapes kept to color again before they are all let go.
const SHAPES_KEPT: usize = 4096;

static TEXT_SYSTEM: OnceLock<Arc<TextSystem>> = OnceLock::new();

/// Makes the app's fonts available to threads that have no `App`.
pub fn set_text_system(system: Arc<TextSystem>) {
    let _ = TEXT_SYSTEM.set(system);
}

pub fn text_system() -> Option<Arc<TextSystem>> {
    TEXT_SYSTEM.get().cloned()
}

/// A font at a size, on a screen of a scale.
pub struct Face {
    system: Arc<TextSystem>,
    /// Keeps what it shapes, so that text in other colors is not shaped again.
    shaper: WindowTextSystem,
    shaped: usize,
    font: Font,
    id: FontId,
    size: f32,
    scale: f32,
    widths: HashMap<char, f32>,
    /// How wide every printable ASCII character is, if they are all alike.
    pub column: Option<f32>,
    pub space: f32,
    pub line_height: f32,
    /// From the top of a line to the top of its text.
    pub leading: f32,
    /// From the top of the text to its baseline.
    pub ascent: f32,
    /// How high the text is, whatever the line height.
    pub text_height: f32,
}

impl Face {
    /// `family` is a CSS font list. `line_height` is what CSS asks for.
    pub fn new(
        system: Arc<TextSystem>,
        family: &str,
        size: f32,
        line_height: f32,
        scale: f32,
    ) -> Face {
        let font = resolve_font(family, || system.all_font_names());
        let id = system.resolve_font(&font);
        let size = device_font_size(size);
        let device = px(size * scale);
        let ascent = f32::from(system.ascent(id, device)).round();
        let descent = f32::from(system.descent(id, device)).abs().round();
        let line_height = snap_down(line_height, scale);
        let leading = whole_pixels((line_height * scale - ascent - descent) / 2.);
        let mut face = Face {
            shaper: WindowTextSystem::new(system.clone()),
            shaped: 0,
            system,
            font,
            id,
            size,
            scale,
            widths: HashMap::new(),
            column: None,
            space: 0.,
            line_height,
            leading: leading / scale,
            ascent: ascent / scale,
            text_height: (ascent + descent) / scale,
        };
        face.space = face.width(' ');
        let columns = ['i', 'W', '.', '{', '0', '~'].map(|character| face.width(character));
        let alike = |width: &f32| (width - face.space).abs() < 0.001;
        face.column = columns.iter().all(alike).then_some(face.space);
        face
    }

    pub fn is(&self, size: f32, scale: f32) -> bool {
        self.size == device_font_size(size) && self.scale == scale
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// How wide a character is by itself.
    pub fn width(&mut self, character: char) -> f32 {
        let (system, id, size) = (&self.system, self.id, self.size);
        *self
            .widths
            .entry(character)
            .or_insert_with(|| f32::from(system.layout_width(id, px(size), character)))
    }

    /// Shapes `text` as one piece. `colors` holds lengths in bytes that add up to
    /// all of it.
    pub fn shape(&mut self, text: SharedString, colors: &[(usize, u32)]) -> ShapedLine {
        self.shaped += 1;
        if self.shaped > SHAPES_KEPT {
            self.shaped = 0;
            self.shaper = WindowTextSystem::new(self.system.clone());
        }
        let mut runs: Vec<TextRun> = colors
            .iter()
            .map(|&(len, argb)| TextRun {
                len,
                font: self.font.clone(),
                color: color(argb),
                background_color: None,
                underline: None,
                strikethrough: None,
            })
            .collect();
        let size = px(self.size);
        match runs.first_mut().filter(|_| starts_right_to_left(&text)) {
            Some(first) => {
                first.len += LEFT_TO_RIGHT.len();
                let marked = format!("{LEFT_TO_RIGHT}{text}").into();
                let line = self.shaper.shape_line(marked, size, &runs, None);
                line.split_at(LEFT_TO_RIGHT.len()).1
            }
            None => self.shaper.shape_line(text, size, &runs, None),
        }
    }

    pub fn shape_plain(&mut self, text: impl Into<SharedString>, argb: u32) -> ShapedLine {
        let text = text.into();
        let len = text.len();
        self.shape(text, &[(len, argb)])
    }
}

/// Says that a line runs from left to right, and takes no room.
const LEFT_TO_RIGHT: &str = "\u{200e}";

/// Whether a line would run from right to left if its first letter had a say, as it
/// has for the system. A browser goes by the element that the line is in.
fn starts_right_to_left(text: &str) -> bool {
    let says = |character: &char| character.is_alphabetic() || *character == '\u{200f}';
    text.chars().find(says).is_some_and(runs_right_to_left)
}

fn runs_right_to_left(letter: char) -> bool {
    matches!(
        letter,
        '\u{200f}'
            | '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}'
    )
}

/// A character in a line that has text from right to left. It starts at its left edge,
/// unless it is such text itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub bytes: Range<usize>,
    pub left: f32,
    pub right: f32,
    pub leftwards: bool,
}

impl Cell {
    /// Where a byte of the character is, or its end.
    pub fn x(&self, byte: usize) -> f32 {
        // A ligature stands for several characters, which share its width.
        let into = (byte - self.bytes.start) as f32 / self.bytes.len() as f32;
        let along = into * (self.right - self.left);
        if self.leftwards {
            self.right - along
        } else {
            self.left + along
        }
    }
}

/// The characters of a shaped line in the order of its text. None if all of the text
/// runs from left to right.
pub fn cells(line: &ShapedLine, text: &str) -> Vec<Cell> {
    if text.is_ascii() || !text.chars().any(runs_right_to_left) {
        return Vec::new();
    }
    let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
    let glyphs = glyphs.map(|glyph| (f32::from(glyph.position.x), glyph.index));
    cells_of(glyphs.collect(), f32::from(line.width()), text)
}

/// `glyphs` are where they start, and the bytes that they stand for.
pub fn cells_of(mut glyphs: Vec<(f32, usize)>, width: f32, text: &str) -> Vec<Cell> {
    let segmenter = GraphemeClusterSegmenter::new();
    let starts: Vec<usize> = segmenter.segment_str(text).collect();
    // A mark is part of the character it belongs to.
    glyphs.retain(|(_, byte)| starts.binary_search(byte).is_ok());
    glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
    glyphs.dedup_by_key(|&mut (_, byte)| byte);
    let rights = glyphs.iter().skip(1).map(|&(x, _)| x).chain([width]);
    let mut cells: Vec<Cell> = std::iter::zip(&glyphs, rights)
        .map(|(&(left, byte), right)| Cell {
            bytes: byte..byte,
            left,
            right,
            leftwards: text[byte..].starts_with(runs_right_to_left),
        })
        .collect();
    cells.sort_by_key(|cell| cell.bytes.start);
    for at in 0..cells.len() {
        let next = cells.get(at + 1);
        let end = next.map_or(text.len(), |next| next.bytes.start);
        // What is no letter or digit runs as the text around it does.
        let joins = !text[cells[at].bytes.start..].starts_with(char::is_alphanumeric);
        let goes_on = next.is_some_and(|next| next.left < cells[at].left);
        cells[at].leftwards |= joins && goes_on;
        cells[at].bytes.end = end;
    }
    cells
}

/// Chromium keeps lengths in 64ths of a device pixel, and rounds a line's height
/// down to one.
pub fn snap_down(length: f32, scale: f32) -> f32 {
    // Not to lose a step to a length that is one already.
    (length * scale * 64. + 0.01).floor() / 64. / scale
}

/// The width that a box shrinks to fit is rounded up instead.
pub fn snap_up(length: f32, scale: f32) -> f32 {
    (length * scale * 64. - 0.01).ceil() / 64. / scale
}

/// The first installed family of a CSS font list, with the other installed ones
/// as fallbacks for the glyphs it lacks.
fn resolve_font(list: &str, installed: impl FnOnce() -> Vec<String>) -> Font {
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
    let mut resolved = font(
        families
            .next()
            .unwrap_or_else(|| PLATFORM_MONOSPACE.to_string()),
    );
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

/// Paints a line with its baseline on a whole device pixel, as Chromium does.
pub fn paint_text(line: &ShapedLine, x: f32, baseline: f32, window: &mut Window, cx: &mut App) {
    let scale = window.scale_factor();
    let baseline = px((baseline * scale).round() / scale);
    // A line as high as its font has its baseline at the ascent.
    let height = line.ascent + line.descent;
    let origin = point(px(x), baseline - line.ascent);
    // A glyph that cannot be drawn would fail again on every frame.
    let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
}

/// The byte of a shaped line that is closest to `x`, among those a character
/// starts at, and the end.
pub fn closest_byte(line: &ShapedLine, x: Pixels) -> usize {
    let mut starts: Vec<(Pixels, usize)> = line
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter())
        .map(|glyph| (glyph.position.x, glyph.index))
        .collect();
    starts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let Some(at) = starts.iter().rposition(|(start, _)| *start <= x) else {
        return 0;
    };
    let (start, index) = starts[at];
    let end = starts.get(at + 1).map_or(line.width(), |(start, _)| *start);
    if x - start < (end - start) / 2. {
        return index;
    }
    let next = starts.iter().map(|&(_, other)| other);
    next.filter(|&other| other > index)
        .min()
        .unwrap_or(line.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_list_resolves_to_its_installed_families() {
        let installed = || ["JetBrains Mono", "Inter"].map(String::from).to_vec();

        let resolved = resolve_font("\"Missing\", 'jetbrains mono', monospace", installed);
        assert_eq!(resolved.family.as_ref(), "JetBrains Mono");
        assert_eq!(
            resolved.fallbacks.unwrap().fallback_list(),
            [PLATFORM_MONOSPACE]
        );

        assert_eq!(
            resolve_font("Nope", installed).family.as_ref(),
            PLATFORM_MONOSPACE
        );
    }

    #[test]
    fn lengths_are_rounded_as_in_chromium() {
        assert_eq!(snap_down(17.4, 2.), 17.398_438);
        assert_eq!(snap_down(17.4, 1.), 17.390_625);
        assert_eq!(snap_down(17.5, 2.), 17.5);
        assert_eq!(snap_up(2. * 7.224_609, 2.), 14.453_125);
        assert_eq!(snap_up(14., 2.), 14.);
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

    #[test]
    fn a_character_starts_where_its_text_comes_from() {
        // "a אב 1!" shows as "a 1 בא!", with every character 10 wide.
        let text = "a אב 1!";
        let shown = [0, 1, 7, 6, 4, 2, 8];
        let glyphs = std::iter::zip([0., 10., 20., 30., 40., 50., 60.], shown);
        let cells = cells_of(glyphs.collect(), 70., text);

        let starts: Vec<(usize, f32)> = cells
            .iter()
            .map(|cell| (cell.bytes.start, cell.x(cell.bytes.start)))
            .collect();
        assert_eq!(
            starts,
            [
                (0, 0.),
                (1, 10.),
                (2, 60.),
                (4, 50.),
                (6, 40.),
                (7, 20.),
                (8, 60.)
            ]
        );
        assert_eq!(cells[2].x(4), 50.);
        // Half of a ligature.
        let ligature = Cell {
            bytes: 0..4,
            left: 0.,
            right: 10.,
            leftwards: true,
        };
        assert_eq!(ligature.x(2), 5.);
    }
}
