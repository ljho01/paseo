//! Sixel, the image format of DEC's terminals: six rows of pixels at a time, a
//! color after the other.

use std::iter::Peekable;

use super::bitmap::{Bitmap, PIXEL_LIMIT};

/// How many colors a program can define.
pub(super) const REGISTERS: usize = 4096;

/// What is right of this is cut off.
const WIDTH_LIMIT: usize = 16384;

/// Rows to a band.
const BAND: usize = 6;

/// Red, green, blue and alpha.
type Color = [u8; 4];

/// The colors programs have defined, which one image leaves to the next.
pub(super) struct Registers(Vec<Color>);

impl Default for Registers {
    /// Those of a VT340, then the rest of the usual 256.
    fn default() -> Self {
        const VT340: [[u32; 3]; 16] = [
            [0, 0, 0],
            [20, 20, 80],
            [80, 13, 13],
            [20, 80, 20],
            [80, 20, 80],
            [20, 80, 80],
            [80, 80, 20],
            [53, 53, 53],
            [26, 26, 26],
            [33, 33, 60],
            [60, 26, 26],
            [33, 60, 33],
            [60, 33, 60],
            [33, 60, 60],
            [60, 60, 33],
            [80, 80, 80],
        ];
        let mut colors = Vec::with_capacity(REGISTERS);
        colors.extend(VT340.map(percent));
        for index in 0..216u8 {
            let level = |step: u8| if step == 0 { 0 } else { 55 + 40 * step };
            colors.push([
                level(index / 36),
                level(index / 6 % 6),
                level(index % 6),
                255,
            ]);
        }
        colors.extend((0..24u8).map(|step| [8 + 10 * step; 3]).map(opaque));
        colors.resize(REGISTERS, [0; 4]);
        Registers(colors)
    }
}

fn opaque([r, g, b]: [u8; 3]) -> Color {
    [r, g, b, 255]
}

fn percent(color: [u32; 3]) -> Color {
    opaque(color.map(|part| ((part * 255 + 50) / 100) as u8))
}

/// Hue, lightness and saturation, with blue at a hue of zero.
fn hls([hue, lightness, saturation]: [u32; 3]) -> Color {
    let lightness = lightness as f32 / 100.;
    let saturation = saturation as f32 / 100.;
    let hue = ((hue + 240) % 360) as f32 / 360.;
    let high = if lightness < 0.5 {
        lightness * (1. + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let low = 2. * lightness - high;
    let part = |shift: f32| {
        let at = (hue + shift).rem_euclid(1.);
        let level = if at < 1. / 6. {
            low + (high - low) * 6. * at
        } else if at < 0.5 {
            high
        } else if at < 2. / 3. {
            low + (high - low) * 6. * (2. / 3. - at)
        } else {
            low
        };
        (level * 255.).round() as u8
    };
    opaque([part(1. / 3.), part(0.), part(-1. / 3.)])
}

/// Decodes what stands between `ESC P … q` and the end of the sequence.
///
/// `None` for an image larger than [`PIXEL_LIMIT`]. An image can also have
/// height and no width.
pub(super) fn decode(data: &[u8], fill: Color, registers: &mut Registers) -> Option<Bitmap> {
    let mut image = Image {
        fill,
        color: [255; 4],
        x: 0,
        width: 0,
        bands: vec![Band::default()],
        size: None,
    };
    let known = |byte: &u8| matches!(byte, b'0'..=b'9' | b';' | b'!'..=b'$' | b'-' | b'?'..=b'~');
    let mut data = data.iter().map(|byte| byte & 0x7f).filter(known).peekable();
    let mut started = false;
    // How often to draw what comes next.
    let mut count = 1;
    while let Some(byte) = data.next() {
        match byte {
            b'?'..=b'~' => {
                image.paint(byte - b'?', count);
                count = 1;
            }
            b'$' => image.x = 0,
            b'-' => {
                image.x = 0;
                image.bands.push(Band::default());
            }
            b'!' => count = Parameters::read(&mut data).values[0].max(1) as usize,
            b'#' => {
                count = 1;
                let parameters = Parameters::read(&mut data);
                let [index, system, values @ ..] = parameters.values;
                let register = &mut registers.0[index as usize % REGISTERS];
                let [first, others @ ..] = values;
                let valid = others.iter().all(|value| *value <= 100);
                let known = match system {
                    1 => (first <= 360 && valid).then(|| hls(values)),
                    2 => (first <= 100 && valid).then(|| percent(values)),
                    _ => Some(*register),
                };
                if let Some(color) = known {
                    *register = color;
                    image.color = color;
                }
            }
            // Only before anything else, and only whole.
            b'"' => {
                count = 1;
                let parameters = Parameters::read(&mut data);
                let [_, _, width, height, _] = parameters.values;
                if !started && parameters.count == 4 {
                    image.size = Some(((width as usize).min(WIDTH_LIMIT), height as usize));
                }
            }
            _ => continue,
        }
        started = true;
        if image.pixels() > PIXEL_LIMIT {
            return None;
        }
    }
    Some(image.finish())
}

/// Numbers with semicolons between them. Those left out are zero.
struct Parameters {
    values: [u32; 5],
    count: usize,
}

impl Parameters {
    fn read(data: &mut Peekable<impl Iterator<Item = u8>>) -> Parameters {
        let mut parameters = Parameters {
            values: [0; 5],
            count: 1,
        };
        while let Some(byte) = data.next_if(|byte| matches!(byte, b'0'..=b'9' | b';')) {
            if byte == b';' {
                parameters.count += 1;
            } else if let Some(value) = parameters.values.get_mut(parameters.count - 1) {
                *value = value
                    .saturating_mul(10)
                    .saturating_add(u32::from(byte - b'0'));
            }
        }
        parameters
    }
}

struct Image {
    fill: Color,
    color: Color,
    x: usize,
    /// Of the widest band.
    width: usize,
    bands: Vec<Band>,
    /// The width and height the program announced, which cut off what is
    /// outside. Without them the image is as large as what it draws.
    size: Option<(usize, usize)>,
}

#[derive(Default)]
struct Band {
    columns: Vec<[Color; BAND]>,
    /// The rows down to the last one with a pixel.
    height: usize,
}

impl Image {
    /// Draws `bits`, with the lowest at the top, `count` times side by side.
    fn paint(&mut self, bits: u8, count: usize) {
        let limit = self.size.map_or(WIDTH_LIMIT, |(width, _)| width);
        let start = self.x.min(limit);
        let end = (start + count.min(limit)).min(limit);
        self.x = end;
        self.width = self.width.max(end);
        let last = self.bands.len() - 1;
        if self.size.is_some_and(|(_, height)| last * BAND >= height) {
            return;
        }
        let band = &mut self.bands[last];
        if band.columns.len() < end {
            band.columns.resize(end, [self.fill; BAND]);
        }
        for column in &mut band.columns[start..end] {
            for (row, pixel) in column.iter_mut().enumerate() {
                if bits >> row & 1 == 1 {
                    *pixel = self.color;
                }
            }
        }
        band.height = band.height.max(BAND - (bits.leading_zeros() as usize - 2));
    }

    fn extent(&self) -> (usize, usize) {
        self.size.unwrap_or_else(|| {
            let last = self.bands.last().map_or(0, |band| band.height);
            (self.width, (self.bands.len() - 1) * BAND + last)
        })
    }

    /// Counts an image without width too, whose height still moves the cursor.
    fn pixels(&self) -> usize {
        let (width, height) = self.extent();
        width.max(1).saturating_mul(height)
    }

    fn finish(self) -> Bitmap {
        let (width, height) = self.extent();
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let columns = self
                .bands
                .get(y / BAND)
                .map_or(&[][..], |band| &band.columns);
            for x in 0..width {
                let [r, g, b, a] = columns.get(x).map_or(self.fill, |column| column[y % BAND]);
                pixels.extend([b, g, r, a]);
            }
        }
        Bitmap {
            width: width as u32,
            height: height as u32,
            pixels,
        }
    }
}

/// What to expect comes from the decoder that Paseo's other terminals use.
#[cfg(test)]
mod tests {
    use super::*;

    const RED: &str = "#1;2;100;0;0";

    /// The image row by row: a letter for each color, and a dot for the fill.
    fn draw(data: &str) -> Vec<String> {
        const FILL: Color = [9, 9, 9, 9];
        let image = decode(data.as_bytes(), FILL, &mut Registers::default()).unwrap();
        let name = |pixel: &[u8]| match pixel {
            [9, 9, 9, 9] => '.',
            [0, 0, 255, 255] => 'r',
            [0, 255, 0, 255] => 'g',
            [255, 255, 255, 255] => 'w',
            _ => '?',
        };
        let names: Vec<char> = image.pixels.chunks(4).map(name).collect();
        let width = (image.width as usize).max(1);
        let rows: Vec<String> = names.chunks(width).map(String::from_iter).collect();
        assert_eq!((rows.len() as u32).max(image.height), image.height);
        rows
    }

    /// The color that `data` ends with, as red, green and blue.
    fn last_color(data: &str) -> [u8; 3] {
        let image = decode(
            format!("{data}~").as_bytes(),
            [0; 4],
            &mut Registers::default(),
        );
        let [b, g, r, _] = *image.unwrap().pixels.last_chunk().unwrap();
        [r, g, b]
    }

    #[test]
    fn an_image_is_as_large_as_what_it_draws() {
        assert_eq!(draw("@"), ["w"]);
        assert_eq!(
            draw(&format!("{RED}@A-#2;2;0;100;0B")),
            ["r.", ".r", "..", "..", "..", "..", "g.", "g."]
        );
        assert_eq!(draw("??-@"), ["..", "..", "..", "..", "..", "..", "w."]);
        assert_eq!(draw("??"), [""; 0]);
    }

    #[test]
    fn an_announced_size_cuts_off_and_fills_up() {
        assert_eq!(draw("\"1;1;3;2#1;2;100;0;0!9~-~"), ["rrr", "rrr"]);
        assert_eq!(draw("\"1;1;3;3@"), ["w..", "...", "..."]);
        // It has to come first.
        assert_eq!(draw("@\"1;1;3;3"), ["w"]);
    }

    #[test]
    fn colors_are_drawn_over_each_other() {
        assert_eq!(draw(&format!("{RED}!4@$?#2;2;0;100;0!2@")), ["rggr"]);
        assert_eq!(draw(&format!("{RED}! 1\n2@")).concat().len(), 12);
    }

    #[test]
    fn colors_come_in_three_ways() {
        assert_eq!(last_color("#3"), [51, 204, 51]);
        assert_eq!(last_color("#196"), [255, 0, 0]);
        assert_eq!(last_color("#244"), [128, 128, 128]);
        assert_eq!(last_color("#5;2;10;20;30"), [26, 51, 77]);
        assert_eq!(last_color("#5;1;120;50;100"), [255, 0, 0]);
        assert_eq!(last_color("#5;1;30;30;30"), [77, 54, 99]);
        // Nothing changes when a value is out of range.
        assert_eq!(last_color("#3#5;2;101;0;0"), [51, 204, 51]);
    }

    #[test]
    fn colors_last_from_one_image_to_the_next() {
        let mut registers = Registers::default();
        decode(RED.as_bytes(), [0; 4], &mut registers);
        let image = decode(b"#1@", [0; 4], &mut registers).unwrap();
        assert_eq!(image.pixels, [0, 0, 255, 255]);
    }

    #[test]
    fn an_image_that_is_too_large_is_none() {
        let mut registers = Registers::default();
        for data in ["\"1;1;4096;4097@".to_owned(), "-".repeat(PIXEL_LIMIT)] {
            assert_eq!(decode(data.as_bytes(), [0; 4], &mut registers), None);
        }
    }
}
