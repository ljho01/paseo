//! The SVG images KaTeX draws roots, large delimiters, arrows and wide accents with.
//!
//! Follows KaTeX's `svgGeometry.ts` and `stretchy.ts`. The paths that never change are in
//! `svg_geometry.rs`.

use std::sync::{Arc, OnceLock};

use ratex_types::PathCommand;

use crate::layout_box::{Align, Graphic, LayoutBox};
use crate::layout_options::LayoutOptions;
use crate::svg_geometry::PATHS;
use crate::BoxContent;

/// An image in the units of its view box, whose top left corner is at the origin.
#[derive(Debug, Clone)]
pub struct Svg {
    pub path: Arc<[PathCommand]>,
    pub view_box: [f64; 2],
    pub fit: Fit,
    pub width: SvgWidth,
}

/// `preserveAspectRatio`. Images that do not reach the bottom of their room stay at its top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    /// "none"
    Stretch,
    /// "slice": as large as it takes to fill the room.
    Slice(Align),
    /// "meet": as large as fits.
    Meet(Align),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SvgWidth {
    Em(f64),
    /// A part of the column, on the side that the image is on in its room.
    Part(f64),
}

const WHOLE: SvgWidth = SvgWidth::Part(1.0);

/// A path KaTeX keeps under a name.
pub fn path(name: &str) -> Arc<[PathCommand]> {
    static PARSED: [OnceLock<Arc<[PathCommand]>>; PATHS.len()] =
        [const { OnceLock::new() }; PATHS.len()];
    let index = PATHS
        .binary_search_by_key(&name, |entry| entry.0)
        .unwrap_or_else(|_| panic!("no path named {name}"));
    PARSED[index]
        .get_or_init(|| parse_path(PATHS[index].1).into())
        .clone()
}

/// The data of an SVG path as absolute commands. Like a browser it stops at the first mistake,
/// which KaTeX's `lfloor` has one of.
pub fn parse_path(data: &str) -> Vec<PathCommand> {
    let mut numbers = Numbers(data.as_bytes());
    let mut commands = Vec::new();
    let (mut x, mut y) = (0.0, 0.0);
    let (mut start_x, mut start_y) = (0.0, 0.0);
    // The second control point of the curve before, for `s`.
    let mut control = None;
    let mut command = 0;
    loop {
        match numbers.command() {
            Some(b'z' | b'Z') => {
                commands.push(PathCommand::Close);
                (x, y) = (start_x, start_y);
                (command, control) = (0, None);
                continue;
            }
            Some(next) => command = next,
            // Further numbers repeat the command, and go on with lines after a move.
            None => match command {
                0 => return commands,
                b'M' => command = b'L',
                b'm' => command = b'l',
                _ => {}
            },
        }
        let from = if command.is_ascii_lowercase() {
            (x, y)
        } else {
            (0.0, 0.0)
        };
        let Some((drawn, end, next_control)) = numbers.step(command, from, (x, y), control) else {
            return commands;
        };
        if matches!(drawn, PathCommand::MoveTo { .. }) {
            (start_x, start_y) = end;
        }
        commands.push(drawn);
        (x, y) = end;
        control = next_control;
    }
}

type Point = (f64, f64);

struct Numbers<'a>(&'a [u8]);

impl Numbers<'_> {
    /// One command, where it ends, and its last control point.
    fn step(
        &mut self,
        command: u8,
        from: Point,
        current: Point,
        control: Option<Point>,
    ) -> Option<(PathCommand, Point, Option<Point>)> {
        let to = |(x, y): Point| (x as f32, y as f32);
        let line = |end: Point| {
            let (x, y) = to(end);
            (PathCommand::LineTo { x, y }, end, None)
        };
        Some(match command.to_ascii_lowercase() {
            b'm' => {
                let end = self.point(from)?;
                let (x, y) = to(end);
                (PathCommand::MoveTo { x, y }, end, None)
            }
            b'l' => line(self.point(from)?),
            b'h' => line((from.0 + self.next()?, current.1)),
            b'v' => line((current.0, from.1 + self.next()?)),
            curve @ (b'c' | b's') => {
                let first = if curve == b'c' {
                    self.point(from)?
                } else {
                    control.map_or(current, |(x, y)| (2.0 * current.0 - x, 2.0 * current.1 - y))
                };
                let second = self.point(from)?;
                let end = self.point(from)?;
                let ((x1, y1), (x2, y2), (x, y)) = (to(first), to(second), to(end));
                let curve = PathCommand::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                };
                (curve, end, Some(second))
            }
            _ => return None,
        })
    }

    fn point(&mut self, from: Point) -> Option<Point> {
        Some((from.0 + self.next()?, from.1 + self.next()?))
    }

    fn skip_separators(&mut self) {
        while let [b' ' | b'\n' | b',', rest @ ..] = self.0 {
            self.0 = rest;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip_separators();
        match self.0 {
            [command, rest @ ..] if command.is_ascii_alphabetic() => {
                self.0 = rest;
                Some(*command)
            }
            _ => None,
        }
    }

    fn next(&mut self) -> Option<f64> {
        self.skip_separators();
        let mut has_point = false;
        let length = self
            .0
            .iter()
            .enumerate()
            .find(|&(index, byte)| match byte {
                b'-' | b'+' => index > 0,
                b'.' => std::mem::replace(&mut has_point, true),
                _ => !byte.is_ascii_digit(),
            })
            .map_or(self.0.len(), |(index, _)| index);
        let (number, rest) = self.0.split_at(length);
        let number = std::str::from_utf8(number).ok()?.parse().ok()?;
        self.0 = rest;
        Some(number)
    }
}

// ── Roots and delimiters ────────────────────────────────────────────────

/// The padding above the line of a root, in thousandths of an em.
const ROOT_PAD: i64 = 80;

pub fn tall_root_path(view_box_height: i64) -> Arc<[PathCommand]> {
    let vert_segment = view_box_height - 54 - ROOT_PAD;
    parse_path(&format!(
        "M702 {ROOT_PAD}H40000040
H742v{vert_segment}l-4 4-4 4c-.667.7 -2 1.5-4 2.5s-4.167 1.833-6.5 2.5-5.5 1-9.5 1
h-12l-28-84c-16.667-52-96.667 -294.333-240-727l-212 -643 -85 170
c-4-3.333-8.333-7.667-13 -13l-13-13l77-155 77-156c66 199.333 139 419.667
219 661 l218 661zM702 {ROOT_PAD}H400000v40H742z"
    ))
    .into()
}

pub fn phase_path(y: i64) -> Arc<[PathCommand]> {
    let (x, end) = (y as f64 / 2.0, y - 80);
    parse_path(&format!("M400000 {y} H0 L{x} 0 l65 45 L145 {end} H400000z")).into()
}

/// The part of a tall delimiter that repeats.
///
/// KaTeX writes these and other paths twice, which only makes a difference in Safari.
pub fn inner_path(name: char, height: i64) -> Arc<[PathCommand]> {
    let bars: &[(i64, i64)] = match name {
        '\u{239C}' => &[(291, 417)],
        '\u{2223}' => &[(145, 188)],
        '\u{2225}' => &[(145, 188), (367, 410)],
        '\u{239F}' => &[(457, 583)],
        '\u{23A2}' => &[(319, 403)],
        '\u{23A5}' => &[(263, 347)],
        '\u{23AA}' => &[(384, 504)],
        '\u{23D0}' => &[(312, 355)],
        '\u{2016}' => &[(257, 300), (478, 521)],
        _ => &[],
    };
    bars.iter()
        .flat_map(|(left, right)| parse_path(&format!("M{left} 0 H{right} V{height} H{left}z")))
        .collect()
}

pub fn tall_delim_path(label: &str, mid: i64) -> Arc<[PathCommand]> {
    let data = match label {
        "lbrack" => format!(
            "M403 1759 V84 H666 V0 H319 V1759 v{mid} v1759 v84 h347 v-84
H403z M403 1759 V0 H319 V1759 v{mid} v1759 v84 h84z"
        ),
        "rbrack" => format!(
            "M347 1759 V0 H0 V84 H263 V1759 v{mid} v1759 H0 v84 H347z
M347 1759 V0 H263 V1759 v{mid} v1759 h84z"
        ),
        "vert" => vert_path(145, mid),
        "doublevert" => format!("{} {}", vert_path(145, mid), vert_path(367, mid)),
        "lfloor" => format!("M319 602 V0 H403 V602 v{mid} v1715 h263 v84 H319z"),
        "rfloor" => format!("M319 602 V0 H403 V602 v{mid} v1799 H0 v-84 H319z"),
        "lceil" => format!(
            "M403 1759 V84 H666 V0 H319 V1759 v{mid} v602 h84z
M403 1759 V0 H319 V1759 v{mid} v602 h84z"
        ),
        "rceil" => format!(
            "M347 1759 V0 H0 V84 H263 V1759 v{mid} v602 h84z
M347 1759 V0 h-84 V1759 v{mid} v602 h84z"
        ),
        "lparen" => format!(
            "M863,9c0,-2,-2,-5,-6,-9c0,0,-17,0,-17,0c-12.7,0,-19.3,0.3,-20,1
c-5.3,5.3,-10.3,11,-15,17c-242.7,294.7,-395.3,682,-458,1162c-21.3,163.3,-33.3,349,
-36,557 l0,{}c0.2,6,0,26,0,60c2,159.3,10,310.7,24,454c53.3,528,210,
949.7,470,1265c4.7,6,9.7,11.7,15,17c0.7,0.7,7,1,19,1c0,0,18,0,18,0c4,-4,6,-7,6,-9
c0,-2.7,-3.3,-8.7,-10,-18c-135.3,-192.7,-235.5,-414.3,-300.5,-665c-65,-250.7,-102.5,
-544.7,-112.5,-882c-2,-104,-3,-167,-3,-189
l0,-{}c0,-162.7,5.7,-314,17,-454c20.7,-272,63.7,-513,129,-723c65.3,
-210,155.3,-396.3,270,-559c6.7,-9.3,10,-15.3,10,-18z",
            mid + 84,
            mid + 92
        ),
        "rparen" => format!(
            "M76,0c-16.7,0,-25,3,-25,9c0,2,2,6.3,6,13c21.3,28.7,42.3,60.3,
63,95c96.7,156.7,172.8,332.5,228.5,527.5c55.7,195,92.8,416.5,111.5,664.5
c11.3,139.3,17,290.7,17,454c0,28,1.7,43,3.3,45l0,{}
c-3,4,-3.3,16.7,-3.3,38c0,162,-5.7,313.7,-17,455c-18.7,248,-55.8,469.3,-111.5,664
c-55.7,194.7,-131.8,370.3,-228.5,527c-20.7,34.7,-41.7,66.3,-63,95c-2,3.3,-4,7,-6,11
c0,7.3,5.7,11,17,11c0,0,11,0,11,0c9.3,0,14.3,-0.3,15,-1c5.3,-5.3,10.3,-11,15,-17
c242.7,-294.7,395.3,-681.7,458,-1161c21.3,-164.7,33.3,-350.7,36,-558
l0,-{}c-2,-159.3,-10,-310.7,-24,-454c-53.3,-528,-210,-949.7,
-470,-1265c-4.7,-6,-9.7,-11.7,-15,-17c-0.7,-0.7,-6.7,-1,-18,-1z",
            mid + 9,
            mid + 144
        ),
        _ => unreachable!("no tall delimiter {label}"),
    };
    parse_path(&data).into()
}

fn vert_path(left: i64, mid: i64) -> String {
    let up = -mid;
    let right = left + 43;
    format!(
        "M{left} 15 v585 v{mid} v585 c2.667,10,9.667,15,21,15
c10,0,16.667,-5,20,-15 v-585 v{up} v-585 c-2.667,-10,-9.667,-15,-21,-15
c-10,0,-16.667,5,-20,15z M{right} 15 H{left} v585 v{mid} v585 h43z"
    )
}

/// An image that keeps its size.
pub fn fixed_svg(
    path: Arc<[PathCommand]>,
    width: f64,
    height: f64,
    view_box: [f64; 2],
    align: Align,
    options: &LayoutOptions,
) -> LayoutBox {
    let image = Svg {
        path,
        view_box,
        fit: Fit::Meet(align),
        width: SvgWidth::Em(width),
    };
    svg_box(vec![image], width, height, options)
}

/// An image that starts at the left and is cut off where the column ends.
pub fn hide_tail_svg(
    path: Arc<[PathCommand]>,
    min_width: f64,
    height: f64,
    view_box_height: i64,
    options: &LayoutOptions,
) -> LayoutBox {
    let image = Svg {
        path,
        view_box: [400_000.0, view_box_height as f64],
        fit: Fit::Slice(Align::Left),
        width: WHOLE,
    };
    svg_box(vec![image], min_width, height, options)
}

fn svg_box(images: Vec<Svg>, min_width: f64, height: f64, options: &LayoutOptions) -> LayoutBox {
    let graphic = Graphic::Svg {
        height,
        min_width,
        images,
    };
    LayoutBox {
        height,
        ..LayoutBox::leaf(BoxContent::Graphic(Box::new(graphic)), options)
    }
}

/// The images KaTeX's style sheet does not stretch, by name.
pub fn static_svg(name: &str, options: &LayoutOptions) -> LayoutBox {
    let (width, height) = static_svg_size(name);
    let view_box = [width * 1000.0, height * 1000.0];
    fixed_svg(path(name), width, height, view_box, Align::Left, options)
}

pub fn static_svg_size(name: &str) -> (f64, f64) {
    match name {
        "vec" => (0.471, 0.714),
        "oiintSize1" => (0.957, 0.499),
        "oiintSize2" => (1.472, 0.659),
        "oiiintSize1" => (1.304, 0.499),
        "oiiintSize2" => (1.98, 0.659),
        _ => unreachable!("no image {name}"),
    }
}

// ── Stretchy arrows, braces and accents ─────────────────────────────────

/// The paths, the least width in em and the height in thousandths of an em. An image with one
/// path also has its side.
type StretchyImage = (&'static [&'static str], f64, f64, Align);

fn stretchy_image(label: &str) -> Option<StretchyImage> {
    use Align::{Left, Right};
    Some(match label {
        "overrightarrow" | "underrightarrow" => (&["rightarrow"], 0.888, 522.0, Right),
        "overleftarrow" | "underleftarrow" => (&["leftarrow"], 0.888, 522.0, Left),
        "xrightarrow" => (&["rightarrow"], 1.469, 522.0, Right),
        // CD minwwidth2.5pc
        "\\cdrightarrow" => (&["rightarrow"], 3.0, 522.0, Right),
        "xleftarrow" => (&["leftarrow"], 1.469, 522.0, Left),
        "\\cdleftarrow" => (&["leftarrow"], 3.0, 522.0, Left),
        "Overrightarrow" => (&["doublerightarrow"], 0.888, 560.0, Right),
        "xRightarrow" => (&["doublerightarrow"], 1.526, 560.0, Right),
        "xLeftarrow" => (&["doubleleftarrow"], 1.526, 560.0, Left),
        "overleftharpoon" | "xleftharpoonup" => (&["leftharpoon"], 0.888, 522.0, Left),
        "xleftharpoondown" => (&["leftharpoondown"], 0.888, 522.0, Left),
        "overrightharpoon" | "xrightharpoonup" => (&["rightharpoon"], 0.888, 522.0, Right),
        "xrightharpoondown" => (&["rightharpoondown"], 0.888, 522.0, Right),
        "xlongequal" => (&["longequal"], 0.888, 334.0, Left),
        "\\cdlongequal" => (&["longequal"], 3.0, 334.0, Left),
        "xtwoheadleftarrow" => (&["twoheadleftarrow"], 0.888, 334.0, Left),
        "xtwoheadrightarrow" => (&["twoheadrightarrow"], 0.888, 334.0, Right),
        "overleftrightarrow" | "underleftrightarrow" => {
            (&["leftarrow", "rightarrow"], 0.888, 522.0, Left)
        }
        "overbrace" => (&["leftbrace", "midbrace", "rightbrace"], 1.6, 548.0, Left),
        "underbrace" => (
            &["leftbraceunder", "midbraceunder", "rightbraceunder"],
            1.6,
            548.0,
            Left,
        ),
        "xleftrightarrow" => (&["leftarrow", "rightarrow"], 1.75, 522.0, Left),
        "xLeftrightarrow" => (&["doubleleftarrow", "doublerightarrow"], 1.75, 560.0, Left),
        "xrightleftharpoons" => (
            &["leftharpoondownplus", "rightharpoonplus"],
            1.75,
            716.0,
            Left,
        ),
        "xleftrightharpoons" => (
            &["leftharpoonplus", "rightharpoondownplus"],
            1.75,
            716.0,
            Left,
        ),
        "xhookleftarrow" => (&["leftarrow", "righthook"], 1.08, 522.0, Left),
        "xhookrightarrow" => (&["lefthook", "rightarrow"], 1.08, 522.0, Left),
        "overlinesegment" | "underlinesegment" => {
            (&["leftlinesegment", "rightlinesegment"], 0.888, 522.0, Left)
        }
        "overbracket" => (&["leftbracketover", "rightbracketover"], 1.6, 440.0, Left),
        "underbracket" => (&["leftbracketunder", "rightbracketunder"], 1.6, 410.0, Left),
        "overgroup" => (&["leftgroup", "rightgroup"], 0.888, 342.0, Left),
        "undergroup" => (&["leftgroupunder", "rightgroupunder"], 0.888, 342.0, Left),
        "xmapsto" => (&["leftmapsto", "rightarrow"], 1.5, 522.0, Left),
        "xtofrom" => (&["leftToFrom", "rightToFrom"], 1.75, 528.0, Left),
        // The next three arrows are from the mhchem package.
        // In mhchem.sty, min-length is 2.0em. But these arrows might appear in the
        // document as \xrightarrow or \xrightleftharpoons. Those have
        // min-length = 1.75em, so we set min-length on these next three to match.
        "xrightleftarrows" => (
            &["baraboveleftarrow", "rightarrowabovebar"],
            1.75,
            901.0,
            Left,
        ),
        "xrightequilibrium" => (
            &["baraboveshortleftharpoon", "rightharpoonaboveshortbar"],
            1.75,
            716.0,
            Left,
        ),
        "xleftequilibrium" => (
            &["shortbaraboveleftharpoon", "shortrightharpoonabovebar"],
            1.75,
            716.0,
            Left,
        ),
        _ => return None,
    })
}

/// The width and height of the view box, and the height in em, of an accent over some characters.
fn wide_accent(name: &str, num_chars: usize) -> (String, [f64; 2], f64) {
    // There are four SVG images available for each function.
    // Choose a taller image when there are more characters.
    let image = match num_chars {
        0 | 1 => 1,
        2 | 3 => 2,
        4 | 5 => 3,
        _ => 4,
    };
    let is_tilde = matches!(name, "widetilde" | "utilde");
    let (view_box, height) = match (is_tilde, image) {
        (false, 1) => ([1062.0, 239.0], 0.24),
        (false, 2) => ([2364.0, 300.0], 0.3),
        (false, 3) => ([2364.0, 360.0], 0.3),
        (false, _) => ([2364.0, 420.0], 0.42),
        (true, 1) => ([600.0, 260.0], 0.26),
        (true, 2) => ([1033.0, 286.0], 0.286),
        (true, 3) => ([2339.0, 306.0], 0.3),
        (true, _) => ([2340.0, 312.0], 0.34),
    };
    let name = if is_tilde { "tilde" } else { name };
    (format!("{name}{image}"), view_box, height)
}

/// The arrow, brace or accent of a command, as wide as the column it is in. `num_chars` is how
/// many characters are in its base.
pub fn stretchy_svg(label: &str, num_chars: usize, options: &LayoutOptions) -> LayoutBox {
    let label = label.strip_prefix('\\').unwrap_or(label);
    if let "widehat" | "widecheck" | "widetilde" | "utilde" = label {
        let (name, view_box, height) = wide_accent(label, num_chars);
        let image = Svg {
            path: path(&name),
            view_box,
            fit: Fit::Stretch,
            width: WHOLE,
        };
        return svg_box(vec![image], 0.0, height, options);
    }
    let (paths, min_width, height, align) =
        stretchy_image(label).unwrap_or_else(|| unreachable!("the parser has no stretchy {label}"));
    let parts: &[(SvgWidth, Align)] = match paths.len() {
        1 => &[(WHOLE, align)],
        2 => &[
            (SvgWidth::Part(0.502), Align::Left),
            (SvgWidth::Part(0.502), Align::Right),
        ],
        _ => &[
            (SvgWidth::Part(0.251), Align::Left),
            (SvgWidth::Part(0.5), Align::Center),
            (SvgWidth::Part(0.251), Align::Right),
        ],
    };
    let images = paths
        .iter()
        .zip(parts)
        .map(|(name, &(width, align))| Svg {
            path: path(name),
            view_box: [400_000.0, height],
            fit: Fit::Slice(align),
            width,
        })
        .collect();
    svg_box(images, min_width, height / 1000.0, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PathCommand::*;

    #[test]
    fn paths_become_absolute() {
        assert_eq!(
            parse_path("M10-5h3v4l-1.5.5z m1 1 2 2"),
            [
                MoveTo { x: 10.0, y: -5.0 },
                LineTo { x: 13.0, y: -5.0 },
                LineTo { x: 13.0, y: -1.0 },
                LineTo { x: 11.5, y: -0.5 },
                Close,
                MoveTo { x: 11.0, y: -4.0 },
                LineTo { x: 13.0, y: -2.0 },
            ]
        );
    }

    #[test]
    fn smooth_curves_mirror_the_control_point_before() {
        let commands = parse_path("M0,0c1,0,2,1,2,2s1,2,2,2");
        let last = CubicTo {
            x1: 2.0,
            y1: 3.0,
            x2: 3.0,
            y2: 4.0,
            x: 4.0,
            y: 4.0,
        };
        assert_eq!(commands[2], last);
    }

    #[test]
    fn a_path_ends_at_its_first_mistake() {
        assert_eq!(parse_path("M1 2 H3 MM4 5").len(), 2);
    }

    #[test]
    fn every_path_can_be_read() {
        assert!(PATHS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (name, data) in PATHS {
            let subpaths = data.matches(['M', 'm']).count();
            let moves = path(name)
                .iter()
                .filter(|command| matches!(command, MoveTo { .. }))
                .count();
            assert_eq!(moves, subpaths, "{name}");
        }
    }
}
