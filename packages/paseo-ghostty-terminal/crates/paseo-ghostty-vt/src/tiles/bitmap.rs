/// Larger images are not shown.
pub(super) const PIXEL_LIMIT: usize = 4096 * 4096;

/// An image ready to show, in logical pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Bitmap {
    pub width: u32,
    pub height: u32,
    /// Four bytes for each: blue, green, red and alpha.
    pub pixels: Vec<u8>,
}
