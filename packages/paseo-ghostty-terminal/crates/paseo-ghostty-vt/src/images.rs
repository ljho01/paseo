//! Inline images, which programs send with the Kitty graphics protocol.

use std::cell::Cell;
use std::ffi::c_void;
use std::io::Cursor;
use std::ptr;
use std::sync::Once;

use crate::error::{expect, present};
use crate::ffi;
use crate::render::Frame;
use crate::selectors::{FrameData, PictureData, PlacementData};

/// Caps the decoded images one screen keeps. The oldest go first.
pub const IMAGE_BYTE_LIMIT: usize = 128 * 1024 * 1024;

/// Where an image goes between the parts of a terminal, from the bottom up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImageLayer {
    BelowBackground,
    BelowText,
    AboveText,
}

/// An image in the viewport. Lengths are in pixels, of which a cell has as many
/// as [`crate::Terminal::set_cell_size`] said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub picture: PictureId,
    pub layer: ImageLayer,
    /// The cell of its top left corner. It can be outside the viewport.
    pub column: i32,
    pub row: i32,
    /// How many cells it covers, whole or in part.
    pub columns: u32,
    pub rows: u32,
    /// From the top left corner of that cell.
    pub offset: (u32, u32),
    pub size: (u32, u32),
    /// The part of the picture to draw, in the picture's own pixels.
    pub source_origin: (u32, u32),
    pub source_size: (u32, u32),
    z: i32,
}

/// Names the pixels of an image. New pixels have a new name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PictureId {
    image: u32,
    generation: u64,
}

/// The pixels of an image, borrowed from the terminal.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    channels: Channels,
    pixels: &'a [u8],
}

#[derive(Clone, Copy, Debug)]
enum Channels {
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
}

impl Picture<'_> {
    /// Four bytes for each pixel: blue, green, red and alpha.
    pub fn to_bgra(self) -> Vec<u8> {
        let pixels = self.pixels;
        match self.channels {
            Channels::Gray => each(pixels, |&[gray]| [gray, gray, gray, 255]),
            Channels::GrayAlpha => each(pixels, |&[gray, alpha]| [gray, gray, gray, alpha]),
            Channels::Rgb => each(pixels, |&[r, g, b]| [b, g, r, 255]),
            Channels::Rgba => each(pixels, |&[r, g, b, a]| [b, g, r, a]),
        }
    }
}

fn each<const N: usize>(pixels: &[u8], convert: impl Fn(&[u8; N]) -> [u8; 4]) -> Vec<u8> {
    let (pixels, _) = pixels.as_chunks();
    pixels.iter().flat_map(convert).collect()
}

impl Frame<'_> {
    /// Changes whenever [`Self::images`] would.
    pub fn images_generation(&self) -> u64 {
        let mut generation = 0;
        self.state()
            .read(FrameData::IMAGES_GENERATION, &mut generation);
        generation
    }

    /// The images in the viewport, in the order to draw them.
    pub fn images(&mut self) -> Vec<Placement> {
        let mut iterator = self.state().images;
        self.state().read(FrameData::IMAGES, &mut iterator);
        let mut placements = Vec::new();
        // SAFETY: the iterator was filled from this state, which is borrowed.
        while unsafe { ffi::ghostty_render_state_image_iterator_next(iterator) } {
            placements.push(Placement::read(iterator));
        }
        placements.sort_by_key(|placement| (placement.layer, placement.z));
        placements
    }

    /// The pixels of `id`, or `None` if the program has replaced or deleted them
    /// since the frame was captured.
    pub fn picture(&self, id: PictureId) -> Option<Picture<'_>> {
        let graphics = self.graphics()?;
        // SAFETY: the storage is live while the terminal is borrowed.
        let image = unsafe { ffi::ghostty_kitty_graphics_image(graphics, id.image) };
        if image.is_null() || read::<u64>(image, PictureData::GENERATION) != id.generation {
            return None;
        }
        let channels = match read(image, PictureData::FORMAT) {
            ffi::GHOSTTY_KITTY_IMAGE_FORMAT_GRAY => Channels::Gray,
            ffi::GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA => Channels::GrayAlpha,
            ffi::GHOSTTY_KITTY_IMAGE_FORMAT_RGB => Channels::Rgb,
            ffi::GHOSTTY_KITTY_IMAGE_FORMAT_RGBA => Channels::Rgba,
            _ => return None,
        };
        let mut pixels = ffi::GhosttyString {
            ptr: ptr::null(),
            len: 0,
        };
        if !get(image, PictureData::PIXELS, &mut pixels) || pixels.len == 0 {
            return None;
        }
        Some(Picture {
            width: read(image, PictureData::WIDTH),
            height: read(image, PictureData::HEIGHT),
            channels,
            // SAFETY: the pixels stay until the terminal changes, and it is
            // borrowed.
            pixels: unsafe { std::slice::from_raw_parts(pixels.ptr, pixels.len) },
        })
    }
}

impl Placement {
    /// # Panics
    ///
    /// Unless `iterator` is on a placement.
    fn read(iterator: ffi::GhosttyRenderStateImageIterator) -> Placement {
        fn get<T: Default>(
            iterator: ffi::GhosttyRenderStateImageIterator,
            data: PlacementData<T>,
        ) -> T {
            let mut value = T::default();
            let out = ptr::from_mut(&mut value).cast();
            // SAFETY: the selector fixes `T`.
            expect(unsafe { ffi::ghostty_render_state_image_get(iterator, data.raw(), out) });
            value
        }
        let layer = match get(iterator, PlacementData::LAYER) {
            ffi::GHOSTTY_IMAGE_LAYER_BELOW_BACKGROUND => ImageLayer::BelowBackground,
            ffi::GHOSTTY_IMAGE_LAYER_BELOW_TEXT => ImageLayer::BelowText,
            _ => ImageLayer::AboveText,
        };
        Placement {
            picture: PictureId {
                image: get(iterator, PlacementData::IMAGE_ID),
                generation: get(iterator, PlacementData::IMAGE_GENERATION),
            },
            layer,
            column: get(iterator, PlacementData::COLUMN),
            row: get(iterator, PlacementData::ROW),
            columns: get(iterator, PlacementData::COLUMNS),
            rows: get(iterator, PlacementData::ROWS),
            offset: (
                get(iterator, PlacementData::OFFSET_X),
                get(iterator, PlacementData::OFFSET_Y),
            ),
            size: (
                get(iterator, PlacementData::WIDTH),
                get(iterator, PlacementData::HEIGHT),
            ),
            source_origin: (
                get(iterator, PlacementData::SOURCE_X),
                get(iterator, PlacementData::SOURCE_Y),
            ),
            source_size: (
                get(iterator, PlacementData::SOURCE_WIDTH),
                get(iterator, PlacementData::SOURCE_HEIGHT),
            ),
            z: get(iterator, PlacementData::Z),
        }
    }
}

/// Reads what every stored image has.
fn read<T: Default>(image: ffi::GhosttyKittyGraphicsImage, data: PictureData<T>) -> T {
    let mut value = T::default();
    assert!(get(image, data, &mut value), "a stored image has it");
    value
}

fn get<T>(image: ffi::GhosttyKittyGraphicsImage, data: PictureData<T>, out: &mut T) -> bool {
    let out = ptr::from_mut(out).cast();
    // SAFETY: the selector fixes `T`.
    present(unsafe { ffi::ghostty_kitty_graphics_image_get(image, data.raw(), out) })
}

/// Gives the library, which decodes everything but PNG itself, a decoder for it.
pub(crate) fn accept_png() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let decode: unsafe extern "C" fn(
            *mut c_void,
            *const ffi::GhosttyAllocator,
            *const u8,
            usize,
            *mut ffi::GhosttySysImage,
        ) -> bool = decode_png;
        let decode = decode as *const c_void;
        // SAFETY: a function lives forever, and this one takes no userdata.
        expect(unsafe { ffi::ghostty_sys_set(ffi::GHOSTTY_SYS_OPT_DECODE_PNG, decode) });
    });
}

thread_local! {
    static OFFERED: Cell<Option<DecodedPng>> = const { Cell::new(None) };
}

/// A PNG file and what is in it, as red, green, blue and alpha.
pub(crate) struct DecodedPng {
    file: Vec<u8>,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl DecodedPng {
    pub(crate) fn decode(file: Vec<u8>) -> Option<Self> {
        let (width, height, pixels) = png_to_rgba(&file)?;
        Some(Self {
            file,
            width,
            height,
            pixels,
        })
    }

    /// Has the library take `png` if it asks for the same file during `feed`, instead of
    /// waiting for it to be decoded.
    pub(crate) fn offer(png: Option<Self>, feed: impl FnOnce()) {
        OFFERED.set(png);
        feed();
        OFFERED.set(None);
    }
}

unsafe extern "C" fn decode_png(
    _userdata: *mut c_void,
    allocator: *const ffi::GhosttyAllocator,
    data: *const u8,
    length: usize,
    out: *mut ffi::GhosttySysImage,
) -> bool {
    // SAFETY: the library vouches for the data until this returns.
    let data = unsafe { std::slice::from_raw_parts(data, length) };
    let offered = OFFERED.take().filter(|png| png.file == data);
    let Some(DecodedPng {
        width,
        height,
        pixels,
        ..
    }) = offered.or_else(|| DecodedPng::decode(data.into()))
    else {
        return false;
    };
    // SAFETY: the allocator came with the call.
    let copy = unsafe { ffi::ghostty_alloc(allocator, pixels.len()) };
    if copy.is_null() {
        return false;
    }
    // SAFETY: `copy` is a new buffer of that length, which the library now owns,
    // and `out` is the library's to read.
    unsafe {
        ptr::copy_nonoverlapping(pixels.as_ptr(), copy, pixels.len());
        out.write(ffi::GhosttySysImage {
            width,
            height,
            data: copy,
            data_len: pixels.len(),
        });
    }
    true
}

fn png_to_rgba(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let limits = png::Limits {
        bytes: IMAGE_BYTE_LIMIT,
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(data), limits);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    let length = usize::try_from(u64::from(width) * u64::from(height) * 4).ok()?;
    if length > IMAGE_BYTE_LIMIT {
        return None;
    }
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    pixels.truncate(frame.buffer_size());
    let pixels = match frame.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::Rgb => each(&pixels, |&[r, g, b]| [r, g, b, 255]),
        png::ColorType::GrayscaleAlpha => each(&pixels, |&[gray, alpha]| [gray, gray, gray, alpha]),
        png::ColorType::Grayscale => each(&pixels, |&[gray]| [gray, gray, gray, 255]),
        // The transformations above leave no palette.
        png::ColorType::Indexed => return None,
    };
    (pixels.len() == length).then_some((width, height, pixels))
}
