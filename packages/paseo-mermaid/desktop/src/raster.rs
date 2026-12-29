//! Shapes as pixels, as Chrome has them: four samples of a pixel, each either
//! in a shape or not.

use std::sync::{Arc, Mutex};
use std::thread;

use gpui::RenderImage;
use image::{Frame, ImageBuffer};
use resvg::tiny_skia::{Pixmap, Transform};
use smallvec::SmallVec;

use crate::drawing::Shapes;

/// Where the samples of a pixel are, in sixteenths of it from its center.
const SAMPLES: [(f32, f32); 4] = [(-2., -6.), (6., -2.), (-6., 2.), (2., 6.)];
const CENTER: [(f32, f32); 1] = [(0., 0.)];

/// How many rows a thread draws at a time.
const BAND: i32 = 256;
const THREADS: usize = 4;

/// Device pixels of a drawing at some scale, from its top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Region {
    pub fn from_edges(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Region {
            x: left,
            y: top,
            width: (right - left).max(0),
            height: (bottom - top).max(0),
        }
    }

    pub fn right(self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(self) -> i32 {
        self.y + self.height
    }

    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn area(self) -> i64 {
        i64::from(self.width) * i64::from(self.height)
    }

    pub fn intersect(self, other: Self) -> Self {
        Region::from_edges(
            self.x.max(other.x),
            self.y.max(other.y),
            self.right().min(other.right()),
            self.bottom().min(other.bottom()),
        )
    }

    pub fn grow(self, by: i32) -> Self {
        Region::from_edges(
            self.x - by,
            self.y - by,
            self.right() + by,
            self.bottom() + by,
        )
    }

    pub fn contains(self, other: Self) -> bool {
        other.is_empty() || self.intersect(other) == other
    }
}

/// Where a drawing is among the device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub left: f32,
    pub top: f32,
    /// The device pixels that one pixel of the drawing has.
    pub scale: f32,
}

impl Fit {
    /// The device pixels that have some of a box of the drawing.
    pub fn cover(self, left: f32, top: f32, right: f32, bottom: f32) -> Region {
        Region::from_edges(
            (self.left + left * self.scale).floor() as i32,
            (self.top + top * self.scale).floor() as i32,
            (self.left + right * self.scale).ceil() as i32,
            (self.top + bottom * self.scale).ceil() as i32,
        )
    }
}

#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    pub region: Region,
}

/// Draws the part of `shapes` in `region`. `None` when nothing is there.
pub fn rasterize(shapes: &Shapes, fit: Fit, region: Region) -> Option<Picture> {
    let ink = shapes.tree.root().abs_layer_bounding_box();
    let ink = fit.cover(ink.left(), ink.top(), ink.right(), ink.bottom());
    let region = region.intersect(ink.grow(1));
    if region.is_empty() {
        return None;
    }

    let mut pixels = vec![0; region.area() as usize * 4];
    let bands = pixels.chunks_mut((region.width * BAND * 4) as usize);
    let bands = Mutex::new((region.y..).step_by(BAND as usize).zip(bands));
    let draw = || loop {
        let next = bands.lock().unwrap().next();
        let Some((y, band)) = next else {
            return;
        };
        let height = band.len() as i32 / (region.width * 4);
        draw_band(
            shapes,
            fit,
            Region {
                y,
                height,
                ..region
            },
            band,
        );
    };
    thread::scope(|scope| {
        for _ in 1..THREADS.min((region.height as usize).div_ceil(BAND as usize)) {
            scope.spawn(draw);
        }
        draw();
    });

    let buffer = ImageBuffer::from_raw(region.width as u32, region.height as u32, pixels)?;
    let image = RenderImage::new(SmallVec::from_const([Frame::new(buffer)]));
    Some(Picture {
        image: Arc::new(image),
        region,
    })
}

fn draw_band(shapes: &Shapes, fit: Fit, region: Region, out: &mut [u8]) {
    let Some(mut pixmap) = Pixmap::new(region.width as u32, region.height as u32) else {
        return;
    };
    let samples: &[_] = if shapes.crisp { &CENTER } else { &SAMPLES };
    let mut sums = vec![[0u16; 4]; region.area() as usize];
    for &(dx, dy) in samples {
        pixmap.data_mut().fill(0);
        let transform = Transform::from_scale(fit.scale, fit.scale).post_translate(
            fit.left + dx / 16. - region.x as f32,
            fit.top + dy / 16. - region.y as f32,
        );
        resvg::render(&shapes.tree, transform, &mut pixmap.as_mut());
        for (sum, pixel) in sums.iter_mut().zip(pixmap.data().chunks_exact(4)) {
            for (total, part) in sum.iter_mut().zip(pixel) {
                *total += u16::from(*part);
            }
        }
    }
    let count = samples.len() as f32;
    for (pixel, sum) in out.chunks_exact_mut(4).zip(sums) {
        if sum[3] > 0 {
            pixel.copy_from_slice(&average(sum, count));
        }
    }
}

/// The mean of premultiplied RGBA samples, as BGRA with straight alpha.
fn average(sum: [u16; 4], count: f32) -> [u8; 4] {
    let alpha = f32::from(sum[3]);
    let [red, green, blue] =
        [sum[0], sum[1], sum[2]].map(|part| (f32::from(part) / alpha * 255.).round().min(255.));
    let mean = alpha / count;
    // Chrome blends an exact half, which rounds away from the ink's own side:
    // toward light under dark ink and toward dark under light ink.
    let alpha = if mean.fract() == 0.5 {
        if 0.299 * red + 0.587 * green + 0.114 * blue < 128. {
            mean.floor()
        } else {
            mean.ceil()
        }
    } else {
        mean.round()
    };
    [blue as u8, green as u8, red as u8, alpha as u8]
}

#[cfg(test)]
mod tests {
    use super::*;
    use resvg::usvg::{Options, ShapeRendering, Tree};

    const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="600"><rect x="4.25" y="2" width="8" height="590" fill="#f00"/></svg>"##;

    const NATURAL: Fit = Fit {
        left: 0.,
        top: 0.,
        scale: 1.,
    };

    fn shapes(crisp: bool) -> Shapes {
        let options = Options {
            shape_rendering: ShapeRendering::CrispEdges,
            ..Options::default()
        };
        let tree = Tree::from_str(SQUARE, &options).unwrap();
        Shapes { tree, crisp }
    }

    fn whole() -> Region {
        Region::from_edges(0, 0, 20, 600)
    }

    fn pixel(picture: &Picture, x: i32, y: i32) -> [u8; 4] {
        let Region {
            x: left,
            y: top,
            width,
            ..
        } = picture.region;
        let at = ((y - top) * width + x - left) as usize * 4;
        let bytes = picture.image.as_bytes(0).unwrap();
        bytes[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn an_edge_covers_as_many_samples_as_it_reaches() {
        let picture = rasterize(&shapes(false), NATURAL, whole()).unwrap();

        assert_eq!(pixel(&picture, 4, 100)[3], 191);
        assert_eq!(pixel(&picture, 5, 100), [0, 0, 255, 255]);
        assert_eq!(pixel(&picture, 12, 100)[3], 64);
    }

    #[test]
    fn crisp_shapes_have_whole_pixels() {
        let picture = rasterize(&shapes(true), NATURAL, whole()).unwrap();

        assert_eq!(pixel(&picture, 4, 100)[3], 255);
        assert_eq!(pixel(&picture, 12, 100)[3], 0);
    }

    #[test]
    fn a_part_has_the_pixels_of_the_whole() {
        let whole = rasterize(&shapes(false), NATURAL, whole()).unwrap();
        let part = Region::from_edges(3, 250, 9, 590);

        let picture = rasterize(&shapes(false), NATURAL, part).unwrap();

        assert_eq!(picture.region, part);
        for y in part.y..part.bottom() {
            for x in part.x..part.right() {
                assert_eq!(pixel(&picture, x, y), pixel(&whole, x, y), "{x}, {y}");
            }
        }
    }

    #[test]
    fn a_part_without_shapes_is_no_picture() {
        assert!(rasterize(&shapes(false), NATURAL, Region::from_edges(15, 0, 20, 600)).is_none());
    }
}
