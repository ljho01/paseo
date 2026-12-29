//! Pictures of a page, as the PNG data URLs that JS passes around.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{NSBitmapFormat, NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{
    NSData, NSDataBase64DecodingOptions, NSDataBase64EncodingOptions, NSDictionary, NSError,
    NSPoint, NSRect, NSSize, NSString,
};
use objc2_web_kit::WKSnapshotConfiguration;

use super::web_view::PageWebView;
use crate::CaptureRect;

const PNG_PREFIX: &str = "data:image/png;base64,";

/// The part of the view that shows `rect`, on whole points, or `None` if there is
/// nothing to see.
fn visible(rect: &CaptureRect, zoom: f64, view: NSSize) -> Option<NSRect> {
    let left = (rect.x * zoom).max(0.0).round();
    let top = (rect.y * zoom).max(0.0).round();
    let width = (rect.width * zoom).round().min(view.width - left);
    let height = (rect.height * zoom).round().min(view.height - top);
    (width > 0.0 && height > 0.0)
        .then(|| NSRect::new(NSPoint::new(left, top), NSSize::new(width, height)))
}

pub async fn capture(web_view: &PageWebView, rect: CaptureRect) -> Result<Option<String>, String> {
    // SAFETY: plain calls on the main thread with live objects; WebKit calls the
    // block once, with an image or an error.
    let finished = unsafe {
        let Some(rect) = visible(&rect, web_view.pageZoom(), web_view.bounds().size) else {
            return Ok(None);
        };
        let configuration = WKSnapshotConfiguration::new(web_view.mtm());
        configuration.setRect(rect);
        let (done, finished) = futures::channel::oneshot::channel();
        let done = Cell::new(Some(done));
        let completion = block2::RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
            let result = match (image.as_ref(), error.as_ref()) {
                (Some(image), _) => Ok(png_data_url(image)),
                (None, Some(error)) => Err(error.localizedDescription().to_string()),
                (None, None) => Ok(None),
            };
            if let Some(done) = done.take() {
                let _ = done.send(result);
            }
        });
        web_view.takeSnapshotWithConfiguration_completionHandler(Some(&configuration), &completion);
        finished
    };
    finished.await.unwrap_or(Ok(None))
}

fn png_data_url(image: &NSImage) -> Option<String> {
    let tiff = image.TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &tiff)?;
    // SAFETY: no property needs a type here.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    let base64 = png.base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
    Some(format!("{PNG_PREFIX}{base64}"))
}

/// A picture of the page as WebKit made it.
pub struct Snapshot(pub Retained<NSImage>);

pub struct Png {
    pub base64: String,
    pub width: usize,
    pub height: usize,
    /// Whether any of it is not clear.
    pub painted: bool,
}

/// The part of the view from its top left to `size`.
pub async fn snapshot(web_view: &PageWebView, size: NSSize) -> Result<Option<Snapshot>, String> {
    let (done, finished) = futures::channel::oneshot::channel();
    let done = Cell::new(Some(done));
    // SAFETY: plain calls on the main thread with live objects; WebKit calls the
    // block once, with an image or an error.
    unsafe {
        let configuration = WKSnapshotConfiguration::new(web_view.mtm());
        configuration.setRect(NSRect::new(NSPoint::ZERO, size));
        let completion = block2::RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
            let result = match (Retained::retain(image), error.as_ref()) {
                (Some(image), _) => Ok(Some(Snapshot(image))),
                (None, Some(error)) => Err(error.localizedDescription().to_string()),
                (None, None) => Ok(None),
            };
            if let Some(done) = done.take() {
                let _ = done.send(result);
            }
        });
        web_view.takeSnapshotWithConfiguration_completionHandler(Some(&configuration), &completion);
    }
    finished.await.unwrap_or(Ok(None))
}

struct Pixels(CFRetained<CGImage>);
// SAFETY: a `CGImage` never changes.
unsafe impl Send for Pixels {}

/// Makes a PNG of the picture. A long page takes a while, so this has a thread of
/// its own.
pub async fn encode(snapshot: Snapshot) -> Option<Png> {
    // SAFETY: null stands for the image's own size, and no hint is given.
    let image = unsafe {
        snapshot
            .0
            .CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)
    }?;
    let pixels = Pixels(CFRetained::from(image));
    let (done, finished) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let png = objc2::rc::autoreleasepool(|_| png(pixels));
        let _ = done.send(png);
    });
    finished.await.ok().flatten()
}

fn png(pixels: Pixels) -> Option<Png> {
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &pixels.0);
    let (width, height) = (bitmap.pixelsWide() as usize, bitmap.pixelsHigh() as usize);
    // SAFETY: no property needs a type here.
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(Png {
        base64: data
            .base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty())
            .to_string(),
        width,
        height,
        painted: is_painted(&bitmap),
    })
}

fn is_painted(bitmap: &NSBitmapImageRep) -> bool {
    let samples = bitmap.samplesPerPixel() as usize;
    if !bitmap.hasAlpha() || bitmap.bitsPerSample() != 8 || samples != 4 {
        return true;
    }
    let first = bitmap.bitmapFormat().contains(NSBitmapFormat::AlphaFirst);
    let little = bitmap
        .bitmapFormat()
        .contains(NSBitmapFormat::ThirtyTwoBitLittleEndian);
    let alpha = if first != little { 0 } else { 3 };
    let length = bitmap.bytesPerRow() as usize * bitmap.pixelsHigh() as usize;
    let data = bitmap.bitmapData();
    if data.is_null() {
        return true;
    }
    // SAFETY: the bitmap has this many bytes, and nothing changes them.
    let bytes = unsafe { std::slice::from_raw_parts(data, length) };
    bytes.chunks_exact(4).any(|pixel| pixel[alpha] != 0)
}

pub fn png_of_data_url(url: &str) -> Option<Vec<u8>> {
    let base64 = NSString::from_str(url.strip_prefix(PNG_PREFIX)?);
    let data: Option<Retained<NSData>> = NSData::initWithBase64EncodedString_options(
        NSData::alloc(),
        &base64,
        NSDataBase64DecodingOptions::empty(),
    );
    data.map(|data| data.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: NSSize = NSSize::new(800.0, 600.0);

    fn visible_part(x: f64, y: f64, width: f64, height: f64, zoom: f64) -> Option<[f64; 4]> {
        let rect = CaptureRect {
            x,
            y,
            width,
            height,
        };
        visible(&rect, zoom, VIEW).map(|rect| {
            [
                rect.origin.x,
                rect.origin.y,
                rect.size.width,
                rect.size.height,
            ]
        })
    }

    #[test]
    fn an_element_is_captured_where_the_zoom_shows_it() {
        assert_eq!(
            visible_part(10.0, 20.0, 100.0, 50.0, 1.0),
            Some([10.0, 20.0, 100.0, 50.0])
        );
        assert_eq!(
            visible_part(10.0, 20.0, 100.0, 50.0, 1.5),
            Some([15.0, 30.0, 150.0, 75.0])
        );
    }

    #[test]
    fn only_the_visible_part_is_captured() {
        assert_eq!(
            visible_part(-10.0, 580.0, 100.0, 50.0, 1.0),
            Some([0.0, 580.0, 100.0, 20.0])
        );
        assert_eq!(visible_part(10.0, 700.0, 100.0, 50.0, 1.0), None);
        assert_eq!(visible_part(10.0, 10.0, 0.0, 50.0, 1.0), None);
    }

    #[test]
    fn a_picture_comes_back_from_its_data_url() {
        assert_eq!(
            png_of_data_url("data:image/png;base64,iVBORw=="),
            Some(vec![0x89, 0x50, 0x4e, 0x47])
        );
        assert_eq!(png_of_data_url("data:text/plain,a"), None);
    }
}
