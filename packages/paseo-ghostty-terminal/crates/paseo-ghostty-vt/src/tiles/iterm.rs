//! Image files, which programs send with iTerm2's protocol in base64.

use std::io::Cursor;

use image::{imageops, ImageReader, Limits, RgbaImage};

use super::bitmap::{Bitmap, PIXEL_LIMIT};

/// How large to show an image: the part of an `OSC 1337 ; File=` before its colon.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Options {
    /// Whether to show it. A program can also ask to save it, which is not
    /// supported.
    pub inline: bool,
    width: Length,
    height: Length,
    stretch: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Length {
    #[default]
    Auto,
    Cells(u32),
    Pixels(u32),
    Percent(u32),
}

/// What to fit an image to, in logical pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    pub cell: (f64, f64),
    pub screen: (f64, f64),
}

impl Options {
    /// `None` when a value makes no sense.
    pub fn parse(text: &[u8]) -> Option<Options> {
        let mut options = Options::default();
        for field in text.split(|byte| *byte == b';') {
            let field = std::str::from_utf8(field).ok()?;
            let (key, value) = field.split_once('=').unwrap_or((field, ""));
            match key {
                "inline" => options.inline = value.parse::<u32>().ok()? != 0,
                "width" => options.width = Length::parse(value)?,
                "height" => options.height = Length::parse(value)?,
                "preserveAspectRatio" => options.stretch = value.parse::<u32>().ok()? == 0,
                _ => {}
            }
        }
        Some(options)
    }

    /// How large an image of `width` by `height` is to be.
    fn fit(&self, (width, height): (f64, f64), room: Room) -> (f64, f64) {
        let wide = self.width.pixels(room.cell.0, room.screen.0);
        let high = self.height.pixels(room.cell.1, room.screen.1);
        match (wide, high) {
            (Some(wide), Some(high)) if self.stretch => (wide, high),
            (Some(wide), _) => (wide, height * wide / width),
            (None, Some(high)) => (width * high / height, high),
            (None, None) => {
                // With a row left for what comes next.
                let across = room.screen.0 / width;
                let down = (room.screen.1 - room.cell.1) / height;
                let scale = across.min(down).min(1.);
                (width * scale, height * scale)
            }
        }
    }
}

impl Length {
    fn parse(text: &str) -> Option<Length> {
        if text == "auto" {
            return Some(Length::Auto);
        }
        let (digits, unit): (_, fn(u32) -> Length) = if let Some(digits) = text.strip_suffix("px") {
            (digits, Length::Pixels)
        } else if let Some(digits) = text.strip_suffix('%') {
            (digits, Length::Percent)
        } else {
            (text, Length::Cells)
        };
        digits.parse().ok().map(unit)
    }

    /// `None` when it follows from the image.
    fn pixels(self, cell: f64, screen: f64) -> Option<f64> {
        let pixels = match self {
            Length::Auto => return None,
            Length::Cells(count) => f64::from(count) * cell,
            Length::Pixels(count) => f64::from(count),
            Length::Percent(count) => f64::from(count) * screen / 100.,
        };
        (pixels > 0.).then_some(pixels)
    }
}

/// The image in `data`, as large as it is to be shown. `None` for one that is
/// broken, too large, or in a format that is not known.
pub(super) fn decode(data: &[u8], options: &Options, room: Room) -> Option<Bitmap> {
    let file = base64(data)?;
    let reader = || {
        ImageReader::new(Cursor::new(&file))
            .with_guessed_format()
            .ok()
    };
    let size = reader()?.into_dimensions().ok()?;
    let size = (f64::from(size.0), f64::from(size.1));
    let (width, height) = options.fit(size, room);
    let (width, height) = (width.floor(), height.floor());
    let is_shown = |width: f64, height: f64| {
        width >= 1. && height >= 1. && width * height < PIXEL_LIMIT as f64
    };
    if !is_shown(size.0, size.1) || !is_shown(width, height) {
        return None;
    }
    let mut reader = reader()?;
    let mut limits = Limits::default();
    // Some formats need as much again to work in.
    limits.max_alloc = Some(PIXEL_LIMIT as u64 * 8);
    reader.limits(limits);
    let mut image = reader.decode().ok()?.into_rgba8();
    let (width, height) = (width as u32, height as u32);
    if image.dimensions() != (width, height) {
        image = resize(image, width, height);
    }
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Bitmap {
        width,
        height,
        pixels: image.into_raw(),
    })
}

/// Resizes without letting the colors of transparent pixels bleed into others.
fn resize(mut image: RgbaImage, width: u32, height: u32) -> RgbaImage {
    let scale = |pixel: &mut image::Rgba<u8>, by: fn(u32, u32) -> u32| {
        let [r, g, b, alpha] = pixel.0;
        let part = |part| by(u32::from(part), u32::from(alpha)).min(255) as u8;
        pixel.0 = [part(r), part(g), part(b), alpha];
    };
    for pixel in image.pixels_mut() {
        scale(pixel, |part, alpha| (part * alpha + 127) / 255);
    }
    let mut image = imageops::resize(&image, width, height, imageops::FilterType::Triangle);
    for pixel in image.pixels_mut() {
        scale(pixel, |part, alpha| match alpha {
            0 => 0,
            alpha => (part * 255 + alpha / 2) / alpha,
        });
    }
    image
}

/// Decodes base64 with or without padding. Line breaks and other control
/// characters are not part of it.
pub(super) fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let mut bits = 0u32;
    let mut count = 0;
    for byte in text.iter().filter(|byte| **byte >= b' ' && **byte != b'=') {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(digit);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        cell: (7.5, 15.),
        screen: (600., 300.),
    };

    fn fit(options: &str, size: (f64, f64)) -> (f64, f64) {
        Options::parse(options.as_bytes()).unwrap().fit(size, ROOM)
    }

    #[test]
    fn an_image_has_the_size_that_was_asked_for() {
        for (options, expected) in [
            ("inline=1", (100., 50.)),
            ("width=auto;height=auto", (100., 50.)),
            ("width=20", (150., 75.)),
            ("height=2", (60., 30.)),
            ("width=30px", (30., 15.)),
            ("width=50%", (300., 150.)),
            ("height=50%", (300., 150.)),
            // The width decides, unless both are to be taken as they are.
            ("width=20;height=20", (150., 75.)),
            ("width=20;height=20;preserveAspectRatio=0", (150., 300.)),
            ("width=0", (100., 50.)),
        ] {
            assert_eq!(fit(options, (100., 50.)), expected, "{options}");
        }
    }

    #[test]
    fn an_image_larger_than_the_screen_is_made_to_fit() {
        assert_eq!(fit("", (1200., 100.)), (600., 50.));
        // One row stays free.
        assert_eq!(fit("", (570., 570.)), (285., 285.));
    }

    #[test]
    fn a_value_that_makes_no_sense_spoils_the_options() {
        assert_eq!(Options::parse(b"width=wide"), None);
        assert_eq!(Options::parse(b"height=5em"), None);
        assert!(!Options::parse(b"name=YQ==;size=3").unwrap().inline);
        assert!(Options::parse(b"name=YQ==;inline=1;new=2").unwrap().inline);
    }

    #[test]
    fn base64_is_read_with_and_without_padding() {
        for text in ["QUJDRA==", "QUJDRA", "QUJD\r\nRA=="] {
            assert_eq!(base64(text.as_bytes()).unwrap(), b"ABCD", "{text:?}");
        }
        assert_eq!(base64(b"QU?D"), None);
    }

    #[test]
    fn transparent_pixels_do_not_darken_others() {
        let image = RgbaImage::from_fn(4, 1, |x, _| match x {
            0 | 1 => image::Rgba([200, 100, 50, 255]),
            _ => image::Rgba([0, 0, 0, 0]),
        });
        for pixel in resize(image, 3, 1).pixels().filter(|pixel| pixel.0[3] > 0) {
            assert!(pixel.0[0].abs_diff(200) < 3, "{pixel:?}");
        }
    }
}
