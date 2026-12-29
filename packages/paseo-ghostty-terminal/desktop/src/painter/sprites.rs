//! Characters that are drawn to fit the cell instead of by the font: boxes, blocks,
//! Braille, Powerline and others whose neighbors have to join. The shapes are
//! xterm.js's, so they look the same in every Paseo terminal. Each becomes an SVG
//! of one cell, which GPUI keeps in its atlas like a glyph.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::LazyLock;

use gpui::SharedString;

/// Part of a cell, in device pixels from its top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// A line for each character: its code point, then its parts between bars. See
/// `scripts/generate-glyphs.mjs`.
static GLYPHS: LazyLock<Vec<(u32, &str)>> = LazyLock::new(|| {
    include_str!("glyphs.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let (code, parts) = line.split_once(' ')?;
            Some((u32::from_str_radix(code, 16).ok()?, parts))
        })
        .collect()
});

const BRAILLE: std::ops::RangeInclusive<char> = '\u{2800}'..='\u{28FF}';

fn parts(glyph: char) -> Option<&'static str> {
    let index = GLYPHS
        .binary_search_by_key(&u32::from(glyph), |(code, _)| *code)
        .ok()?;
    Some(GLYPHS[index].1)
}

/// Whether `glyph` is drawn here.
pub fn is_drawn(glyph: char) -> bool {
    match glyph {
        // Nearly all text is here or in the gap after the blocks.
        ..'\u{2500}' | '\u{2E80}'..'\u{E000}' => false,
        _ => BRAILLE.contains(&glyph) || parts(glyph).is_some(),
    }
}

/// A drawn character, ready for `Window::paint_svg`.
pub struct Sprite {
    pub key: SharedString,
    pub svg: String,
}

/// The characters drawn so far for one size of cell.
#[derive(Default)]
pub struct Sprites {
    cell: Cell,
    drawn: RefCell<HashMap<(char, Dither), Rc<Sprite>>>,
}

/// All lengths in device pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    pub width: i32,
    pub height: i32,
    /// A logical pixel.
    pub scale: f32,
    pub font_size: f32,
}

/// Which pixel of a shade's pattern the cell starts with, across and down, so that
/// the pattern goes on from the cells before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Dither(pub bool, pub bool);

impl Dither {
    /// For the cell with its top left at `x` and `y` in the grid.
    pub fn at(glyph: char, x: i32, y: i32) -> Dither {
        match glyph {
            '░'..='▓' | '\u{1FB8C}'..='\u{1FB94}' => Dither(x % 2 != 0, y % 2 != 0),
            _ => Dither::default(),
        }
    }
}

impl Sprites {
    pub fn new(cell: Cell) -> Sprites {
        Sprites {
            cell,
            drawn: RefCell::default(),
        }
    }

    pub fn get(&self, glyph: char, dither: Dither) -> Rc<Sprite> {
        let mut drawn = self.drawn.borrow_mut();
        let sprite = drawn.entry((glyph, dither)).or_insert_with(|| {
            let Cell {
                width,
                height,
                scale,
                font_size,
            } = self.cell;
            let key = format!(
                "terminal:{glyph}:{width}x{height}:{scale}:{font_size}:{}{}",
                dither.0 as u8, dither.1 as u8
            );
            Rc::new(Sprite {
                key: key.into(),
                svg: svg(glyph, dither, self.cell),
            })
        });
        sprite.clone()
    }

    /// The curly underline of one cell, and its height.
    pub fn curl(&self) -> (Rc<Sprite>, i32) {
        /// On a grid of 6 by 3, from its bottom left. They overlap.
        const PIECES: [&str; 3] = [
            "M0,2 L1,3 L2.4,3 L0,.6 Z",
            "M5.5,0 L2.5,3 L1.1,3 L4.1,0 Z",
            "M4,0 L6,2 L6,.6 L5.4,0 Z",
        ];
        let height = (3. * self.cell.scale).round() as i32;
        let cell = Cell {
            height,
            ..self.cell
        };
        let mut drawn = self.drawn.borrow_mut();
        let sprite = drawn.entry(('\0', Dither::default())).or_insert_with(|| {
            let frame = Frame::of(cell);
            let place = |x, y| (frame.x(x / 6.), frame.y(1. - y / 3.));
            let curl: String = PIECES
                .iter()
                .map(|piece| drawn_path(&path(piece, place, frame), None))
                .collect();
            Rc::new(Sprite {
                key: format!("terminal:curl:{}x{height}", cell.width).into(),
                svg: document(&curl, cell),
            })
        });
        (sprite.clone(), height)
    }
}

fn document(shape: &str, Cell { width, height, .. }: Cell) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" stroke-miterlimit="10">{shape}</svg>"#
    )
}

fn svg(glyph: char, dither: Dither, cell: Cell) -> String {
    let shape = if BRAILLE.contains(&glyph) {
        braille(u32::from(glyph) - u32::from(*BRAILLE.start()), cell)
    } else {
        clipped_parts(parts(glyph).unwrap_or_default())
            .map(|part| part.svg(dither, cell))
            .collect()
    };
    document(&shape, cell)
}

struct Part<'a> {
    clip: Option<&'a str>,
    kind: &'a str,
    data: &'a str,
}

fn clipped_parts(definition: &str) -> impl Iterator<Item = Part<'_>> {
    let mut clip = None;
    definition.split('|').filter_map(move |part| {
        let (kind, data) = part.split_once(' ')?;
        if kind == "clip" {
            clip = Some(data);
            return None;
        }
        Some(Part {
            clip: clip.take(),
            kind,
            data,
        })
    })
}

impl Part<'_> {
    fn svg(&self, dither: Dither, cell: Cell) -> String {
        let whole = Frame::of(cell);
        let shape = match self.kind {
            "blocks" => blocks(self.data, whole),
            "pattern" => pattern(self.data, dither, cell),
            _ => {
                let (paint, data) = self.data.split_once(' ').unwrap_or_default();
                let stroke = paint.parse::<f32>().ok();
                match self.kind {
                    "snapped" => drawn_path(
                        &path(data, |x, y| (snap(whole.x(x)), snap(whole.y(y))), whole),
                        stroke.map(|width| width * cell.scale),
                    ),
                    "path" => drawn_path(
                        &path(data, |x, y| (whole.x(x), whole.y(y)), whole),
                        stroke.map(|width| width * cell.scale),
                    ),
                    "negative" => {
                        let cut = path(data, |x, y| (whole.x(x), whole.y(y)), whole);
                        let stroke = stroke.map(|width| width * cell.scale);
                        negative(&cut, stroke, cell)
                    }
                    "vector" => vector(data, stroke.is_some(), cell),
                    _ => String::new(),
                }
            }
        };
        match self.clip {
            Some(clip) => {
                let clip = path(clip, |x, y| (whole.x(x), whole.y(y)), whole);
                format!(
                    r##"<clipPath id="c"><path d="{clip}"/></clipPath><g clip-path="url(#c)">{shape}</g>"##
                )
            }
            None => shape,
        }
    }
}

/// Turns fractions of a cell into pixels.
#[derive(Clone, Copy)]
struct Frame {
    left: f32,
    width: f32,
    height: f32,
}

impl Frame {
    fn of(cell: Cell) -> Frame {
        Frame {
            left: 0.,
            width: cell.width as f32,
            height: cell.height as f32,
        }
    }

    fn x(self, fraction: f32) -> f32 {
        self.left + fraction * self.width
    }

    fn y(self, fraction: f32) -> f32 {
        fraction * self.height
    }

    /// `a:b` is `a` and `b` times what 15% of the width is of the height.
    fn number(self, text: &str) -> f32 {
        let number = |text: &str| text.parse::<f32>().unwrap_or_default();
        match text.split_once(':') {
            Some((a, b)) => number(a) + number(b) * 0.15 * self.width / self.height,
            None => number(text),
        }
    }
}

/// The nearest half pixel, so that a line one pixel wide is on one row of them.
fn snap(length: f32) -> f32 {
    if length == 0. {
        return 0.;
    }
    (length + 1.).floor() - 0.5
}

/// Rewrites a path with each point put where `place` says.
fn path(data: &str, place: impl Fn(f32, f32) -> (f32, f32), frame: Frame) -> String {
    let mut path = String::new();
    for instruction in data.split(' ') {
        let Some(command) = instruction.chars().next() else {
            continue;
        };
        let numbers: Vec<f32> = instruction[1..]
            .split(',')
            .filter(|number| !number.is_empty())
            .map(|number| frame.number(number))
            .collect();
        path.push(command);
        match command {
            'H' => _ = write!(path, "{}", place(numbers[0], 0.).0),
            'V' => _ = write!(path, "{}", place(0., numbers[0]).1),
            'A' => {
                let [rx, ry, turn, large, sweep, x, y] = numbers[..] else {
                    continue;
                };
                let (rx, ry) = (rx * frame.width, ry * frame.height);
                let (x, y) = place(x, y);
                _ = write!(path, "{rx} {ry} {turn} {large} {sweep} {x} {y}");
            }
            _ => {
                for &[x, y] in numbers.as_chunks().0 {
                    let (x, y) = place(x, y);
                    _ = write!(path, "{x} {y} ");
                }
            }
        }
    }
    path
}

fn drawn_path(path: &str, stroke: Option<f32>) -> String {
    match stroke {
        Some(width) => {
            format!(r##"<path d="{path}" fill="none" stroke="#000" stroke-width="{width}"/>"##)
        }
        None => format!(r#"<path d="{path}"/>"#),
    }
}

/// Everything but `path`.
fn negative(path: &str, stroke: Option<f32>, cell: Cell) -> String {
    let (width, height) = (cell.width, cell.height);
    let cut = match stroke {
        Some(width) => format!(
            r##"<path d="{path}" fill="none" stroke="#000" stroke-width="{width}" stroke-linecap="square"/>"##
        ),
        None => format!(r#"<path d="{path}"/>"#),
    };
    let rect = format!(r##"<rect width="{width}" height="{height}""##);
    format!(r##"<mask id="m">{rect} fill="#fff"/>{cut}</mask>{rect} mask="url(#m)"/>"##)
}

/// `data` is the paddings, in halves of the line's width, and the path between them.
fn vector(data: &str, stroke: bool, cell: Cell) -> String {
    let mut fields = data.splitn(3, ' ');
    let mut padding = || fields.next().and_then(|field| field.parse::<f32>().ok());
    let width = cell.font_size / 12.;
    let (left, right) = (
        padding().unwrap_or_default() * width / 2.,
        padding().unwrap_or_default() * width / 2.,
    );
    let frame = Frame {
        left,
        width: cell.width as f32 - left - right,
        height: cell.height as f32,
    };
    let path = path(
        fields.next().unwrap_or_default(),
        |x, y| (frame.x(x), frame.y(y)),
        frame,
    );
    drawn_path(&path, stroke.then_some(width))
}

/// `data` is rectangles, in eighths of the cell.
fn blocks(data: &str, frame: Frame) -> String {
    let mut path = String::new();
    for block in data.split(' ') {
        let mut eighths = block.split(',').map(|number| frame.number(number) / 8.);
        let mut next = || eighths.next().unwrap_or_default();
        let (x, y) = (frame.x(next()), frame.y(next()));
        let (width, height) = (frame.x(next()), frame.y(next()));
        _ = write!(path, "M{x} {y}h{width}v{height}h-{width}z");
    }
    drawn_path(&path, None)
}

/// `data` is rows of pixels, repeated all over the cell.
fn pattern(data: &str, dither: Dither, cell: Cell) -> String {
    let rows: Vec<&[u8]> = data.split(' ').map(str::as_bytes).collect();
    let mut path = String::new();
    for y in 0..cell.height {
        let row = rows[(y + i32::from(dither.1)) as usize % rows.len()];
        for x in 0..cell.width {
            if row[(x + i32::from(dither.0)) as usize % row.len()] == b'1' {
                _ = write!(path, "M{x} {y}h1v1h-1z");
            }
        }
    }
    drawn_path(&path, None)
}

fn braille(dots: u32, cell: Cell) -> String {
    /// The column and the row of each dot, by its bit.
    const DOTS: [(f32, f32); 8] = [
        (2., 1.),
        (2., 3.),
        (2., 5.),
        (6., 1.),
        (6., 3.),
        (6., 5.),
        (2., 7.),
        (6., 7.),
    ];
    let (width, height) = (cell.width as f32, cell.height as f32);
    // A tenth of the cell stays free above and below.
    let (across, down) = (width / 8., height * 0.8 / 8.);
    let radius = across.min(down);
    let mut svg = String::new();
    for (bit, (x, y)) in DOTS.into_iter().enumerate() {
        if dots & (1 << bit) != 0 {
            let (x, y) = (x * across, height * 0.1 + y * down);
            _ = write!(svg, r#"<circle cx="{x}" cy="{y}" r="{radius}"/>"#);
        }
    }
    svg
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use gpui::SvgRenderer;

    use super::*;

    thread_local! {
        static RENDERER: SvgRenderer = SvgRenderer::new(Arc::new(()));
    }

    /// How much of each pixel is covered, from 0 to 255, by row.
    fn draw(glyph: char, dither: Dither, cell: Cell) -> Vec<Vec<u8>> {
        assert!(is_drawn(glyph), "{glyph}");
        let sprite = Sprites::new(cell).get(glyph, dither);
        // At half of the size, since that renders at double.
        let image = RENDERER
            .with(|renderer| renderer.render_single_frame(sprite.svg.as_bytes(), 0.5))
            .unwrap_or_else(|error| panic!("{glyph}: {error}: {}", sprite.svg));
        image
            .as_bytes(0)
            .unwrap()
            .chunks(cell.width as usize * 4)
            .map(|row| row.chunks(4).map(|pixel| pixel[3]).collect())
            .collect()
    }

    fn cell(width: i32, height: i32) -> Cell {
        Cell {
            width,
            height,
            scale: 1.,
            font_size: 12.,
        }
    }

    fn covered(glyph: char, width: i32, height: i32) -> Vec<(usize, usize)> {
        draw(glyph, Dither::default(), cell(width, height))
            .iter()
            .enumerate()
            .flat_map(|(y, row)| {
                row.iter()
                    .enumerate()
                    .filter(|(_, alpha)| **alpha > 0)
                    .map(move |(x, _)| (x, y))
            })
            .collect()
    }

    #[test]
    fn lines_reach_the_cell_edges_they_join() {
        // ├ has a full height stem and an arm to the right edge.
        let pixels = covered('├', 7, 15);
        assert!((0..15).all(|y| pixels.contains(&(3, y))));
        assert!((3..7).all(|x| pixels.contains(&(x, 7))));
        assert_eq!(pixels.len(), 15 + 3);

        // ─ and │ meet the same pixels as the arms of a junction.
        assert_eq!(
            covered('─', 7, 15),
            (0..7).map(|x| (x, 7)).collect::<Vec<_>>()
        );
        assert_eq!(
            covered('│', 7, 15),
            (0..15).map(|y| (3, y)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_corner_has_no_gap_or_overhang() {
        let pixels = covered('┌', 7, 15);
        let (x, y) = (3, 7);
        assert!(pixels.contains(&(x, y)));
        assert!(pixels.iter().all(|(px, py)| *px >= x && *py >= y));
        assert_eq!(pixels.len(), (7 - x) + (15 - y) - 1);
    }

    #[test]
    fn heavy_lines_are_three_times_as_thick() {
        assert_eq!(covered('━', 7, 15).len(), 7 * 3);
        assert_eq!(covered('┃', 7, 15).len(), 15 * 3);
    }

    #[test]
    fn double_lines_are_two_parallel_ones() {
        let pixels = covered('═', 7, 15);
        let rows: HashSet<usize> = pixels.iter().map(|(_, y)| *y).collect();
        assert_eq!(pixels.len(), 7 * 2);
        assert_eq!(rows.len(), 2);
        // ╬ keeps the middle free.
        assert!(!covered('╬', 7, 15).contains(&(3, 7)));
    }

    #[test]
    fn a_line_on_a_dense_display_is_a_logical_pixel_wide() {
        let dense = Cell {
            scale: 2.,
            font_size: 24.,
            ..cell(14, 28)
        };

        let rows = draw('─', Dither::default(), dense);

        // From 13.5 to 15.5, which is where xterm.js has it.
        let column: Vec<u8> = rows.iter().map(|row| row[0]).collect();
        assert!(column[13].abs_diff(128) < 3, "{column:?}");
        assert_eq!(column[14], 255);
        assert!(column[15].abs_diff(128) < 3, "{column:?}");
        assert_eq!(column.iter().filter(|alpha| **alpha > 0).count(), 3);
    }

    #[test]
    fn opposite_blocks_split_a_cell_exactly() {
        for (width, height) in [(7, 15), (8, 16), (15, 31)] {
            for (one, other) in [('▀', '▄'), ('▌', '▐')] {
                let [one, other] =
                    [one, other].map(|glyph| draw(glyph, Dither::default(), cell(width, height)));
                for (one, other) in one.iter().flatten().zip(other.iter().flatten()) {
                    assert!((254..=256).contains(&(u16::from(*one) + u16::from(*other))));
                }
            }
            assert_eq!(covered('█', width, height).len(), (width * height) as usize);
        }
    }

    #[test]
    fn eighths_grow_from_the_bottom_and_shrink_from_the_left() {
        let rectangle = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
            ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
                .collect::<Vec<_>>()
        };
        assert_eq!(covered('▁', 8, 16), rectangle(0..8, 14..16));
        assert_eq!(covered('▏', 8, 16), rectangle(0..1, 0..16));
        assert_eq!(covered('▉', 8, 16), rectangle(0..7, 0..16));
    }

    #[test]
    fn a_shade_goes_on_across_odd_cells() {
        let cell = cell(7, 15);
        let first = draw('▒', Dither::at('▒', 0, 0), cell);
        let next = draw('▒', Dither::at('▒', cell.width, 0), cell);
        let below = draw('▒', Dither::at('▒', 0, cell.height), cell);

        assert_eq!(first[0][..4], [255, 0, 255, 0]);
        assert_eq!((first[0][6], next[0][0]), (255, 0));
        assert_eq!((first[14][0], below[0][0]), (255, 0));
    }

    #[test]
    fn braille_has_a_dot_for_each_bit() {
        assert!(covered('\u{2800}', 14, 28).is_empty());
        let ink = |glyph| -> i64 {
            let rows = draw(glyph, Dither::default(), cell(14, 28));
            rows.iter().flatten().map(|alpha| i64::from(*alpha)).sum()
        };
        let (one, all) = (ink('⠁'), ink('⣿'));
        assert!((all - 8 * one).abs() < one / 2, "{one} {all}");
        assert!(covered('⠁', 14, 28).iter().all(|(x, y)| *x < 7 && *y < 8));
        assert!(covered('⢀', 14, 28)
            .iter()
            .all(|(x, y)| *x >= 7 && *y >= 20));
    }

    #[test]
    fn every_glyph_of_the_table_draws_something() {
        for (code, _) in GLYPHS.iter() {
            let glyph = char::from_u32(*code).unwrap();
            assert!(!covered(glyph, 14, 28).is_empty(), "{code:x}");
        }
    }

    #[test]
    fn the_rest_is_left_to_the_font() {
        for glyph in ['a', '→', '●', '한', '⎿', '\u{E0D5}', '🚀'] {
            assert!(!is_drawn(glyph), "{glyph}");
        }
    }
}
