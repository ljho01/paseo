//! Where the ink of text is, for the gaps that an underline leaves for it.

use resvg::tiny_skia::{Path, PathSegment, Point};
use resvg::usvg::{Group, Node};

use crate::drawing::parse_svg;
use crate::text::{measure, Face};

/// How many straight lines a curve of a glyph becomes.
const STEPS: u8 = 8;

/// The numbers in front of the offsets that `measure` answers with.
const METRICS: usize = 3;

/// The left and the right end of what each glyph of `text` has between `top` and
/// `bottom`, which are distances down from the baseline.
pub fn between(text: &str, face: &Face, size: f64, top: f64, bottom: f64) -> Vec<f64> {
    let offsets = measure(text, face, size).split_off(METRICS);
    let mut unit = 0;
    let mut ink = Vec::new();
    for character in text.chars() {
        let left = offsets[unit];
        unit += character.len_utf16();
        if character.is_whitespace() || is_ideographic(character) {
            continue;
        }
        if let Some((from, to)) = glyph_between(character, face, size, top as f32, bottom as f32) {
            ink.extend([left + f64::from(from), left + f64::from(to)]);
        }
    }
    ink
}

/// Chrome underlines these without a gap.
fn is_ideographic(character: char) -> bool {
    matches!(character, '\u{2e80}'..='\u{a4cf}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..)
}

fn glyph_between(
    character: char,
    face: &Face,
    size: f64,
    top: f32,
    bottom: f32,
) -> Option<(f32, f32)> {
    let style = if face.is_italic() { "italic" } else { "normal" };
    let tree = parse_svg(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><text font-family="{}" font-size="{size}" font-weight="{}" font-style="{style}">&#{};</text></svg>"#,
        face.families.replace('&', "&amp;").replace('"', "'"),
        face.weight(),
        u32::from(character),
    ))?;
    let mut span = Span {
        top,
        bottom,
        found: None,
    };
    span.group(tree.root());
    span.found
}

struct Span {
    top: f32,
    bottom: f32,
    found: Option<(f32, f32)>,
}

impl Span {
    fn group(&mut self, group: &Group) {
        for node in group.children() {
            match node {
                Node::Group(group) => self.group(group),
                Node::Text(text) => self.group(text.flattened()),
                Node::Path(path) => {
                    if let Some(outline) = path.data().clone().transform(path.abs_transform()) {
                        self.outline(&outline);
                    }
                }
                Node::Image(_) => {}
            }
        }
    }

    fn outline(&mut self, path: &Path) {
        let mut start = Point::zero();
        let mut at = Point::zero();
        for segment in path.segments() {
            let from = at;
            match segment {
                PathSegment::MoveTo(to) => {
                    start = to;
                    at = to;
                }
                PathSegment::LineTo(to) => {
                    self.line(from, to);
                    at = to;
                }
                PathSegment::QuadTo(a, to) => {
                    self.curve(from, |t| {
                        let u = 1. - t;
                        [(from, u * u), (a, 2. * u * t), (to, t * t), (to, 0.)]
                    });
                    at = to;
                }
                PathSegment::CubicTo(a, b, to) => {
                    self.curve(from, |t| {
                        let u = 1. - t;
                        [
                            (from, u * u * u),
                            (a, 3. * u * u * t),
                            (b, 3. * u * t * t),
                            (to, t * t * t),
                        ]
                    });
                    at = to;
                }
                PathSegment::Close => {
                    self.line(from, start);
                    at = start;
                }
            }
        }
    }

    fn curve(&mut self, from: Point, weights: impl Fn(f32) -> [(Point, f32); 4]) {
        let mut last = from;
        for step in 1..=STEPS {
            let parts = weights(f32::from(step) / f32::from(STEPS));
            let next = Point::from_xy(
                parts.iter().map(|(point, weight)| point.x * weight).sum(),
                parts.iter().map(|(point, weight)| point.y * weight).sum(),
            );
            self.line(last, next);
            last = next;
        }
    }

    fn line(&mut self, from: Point, to: Point) {
        let (upper, lower) = if from.y < to.y {
            (from, to)
        } else {
            (to, from)
        };
        if lower.y <= self.top || upper.y >= self.bottom {
            return;
        }
        let x_at = |y: f32| {
            if lower.y == upper.y {
                return upper.x;
            }
            upper.x + (lower.x - upper.x) * (y - upper.y) / (lower.y - upper.y)
        };
        let ends = [x_at(upper.y.max(self.top)), x_at(lower.y.min(self.bottom))];
        let (left, right) = self.found.unwrap_or((f32::MAX, f32::MIN));
        self.found = Some((
            ends.iter().fold(left, |a, b| a.min(*b)),
            ends.iter().fold(right, |a, b| a.max(*b)),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face() -> Face {
        Face::new("Helvetica", 400., false)
    }

    #[test]
    fn only_a_descender_has_ink_under_the_baseline() {
        assert!(glyph_between('x', &face(), 100., 2., 10.).is_none());
        let (left, right) = glyph_between('p', &face(), 100., 2., 10.).unwrap();
        assert!(
            left > 0. && right > left && right < 30.,
            "{left} to {right}"
        );
    }

    #[test]
    fn a_bowl_is_as_wide_as_the_band_reaches_into_it() {
        let whole = glyph_between('o', &face(), 100., -60., 10.).unwrap();
        let foot = glyph_between('o', &face(), 100., -4., 10.).unwrap();
        assert!(foot.0 > whole.0 && foot.1 < whole.1);
    }
}
