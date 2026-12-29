//! The GPUI view of one diagram. It is drawn at the scale it has on screen, so
//! a zoomed diagram is as sharp as one that is not: the text by the glyph, and
//! the shapes as a picture that is made again when the scale changes.

use std::sync::Arc;

use gpui::{
    canvas, point, px, size, App, Bounds, ContentMask, Context, IntoElement, Pixels, Point, Render,
    Size, Styled, Task, TransformationMatrix, Window,
};

use crate::drawing::{Drawing, Line};
use crate::library;
use crate::raster::{rasterize, Fit, Picture, Region};

/// Up to this many device pixels a diagram is made into a picture as a whole.
/// Of a larger one, only what shows and what is near it.
const WHOLE: i64 = 8 << 20;
const MARGIN: i32 = 256;

/// Up to this many device pixels the first picture of a diagram is made on the
/// main thread, so that it is there when its box is. A preview in a message is
/// smaller.
const AT_ONCE: i64 = 2 << 20;

#[derive(Default)]
pub struct MermaidSurface {
    request: String,
    drawing: Option<Arc<Drawing>>,
    shown: Option<Shot>,
    /// What is being made into pictures.
    wanted: Option<(Fit, Region)>,
    work: Option<Task<()>>,
}

/// The shapes of a drawing at one scale.
struct Shot {
    drawing: Arc<Drawing>,
    fit: Fit,
    region: Region,
    /// Those of every layer.
    pictures: Vec<Vec<Picture>>,
}

impl Shot {
    fn take(drawing: Arc<Drawing>, fit: Fit, region: Region) -> Self {
        let pictures = drawing.layers.iter().map(|layer| {
            let shapes = layer.shapes.iter();
            shapes
                .filter_map(|shapes| rasterize(shapes, fit, region))
                .collect()
        });
        Shot {
            fit,
            region,
            pictures: pictures.collect(),
            drawing,
        }
    }

    fn drop_images(self, cx: &mut App) {
        for picture in self.pictures.into_iter().flatten() {
            cx.drop_image(picture.image, None);
        }
    }
}

/// Where a drawing is, in the points of the window.
struct Place {
    origin: Point<Pixels>,
    /// The points that one of its pixels has.
    scale: f32,
}

impl Place {
    fn point(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(x * self.scale), px(y * self.scale))
    }
}

/// How large the frame of a diagram was before layout rounded it to `side`.
fn exact(drawing: &Drawing, side: Size<Pixels>) -> Size<f32> {
    // The longer side changed less.
    let scale = if drawing.width > drawing.height {
        f32::from(side.width) / drawing.width
    } else {
        f32::from(side.height) / drawing.height
    };
    size(drawing.width * scale, drawing.height * scale)
}

/// Where Chrome has a diagram in a frame of `side` points that is enlarged by
/// `zoom`: such a frame is as large as the next whole CSS pixels, and the view box
/// of the diagram is in the middle of it.
fn fit(drawing: &Drawing, side: Size<Pixels>, zoom: f32, device: f32) -> Fit {
    let frame = exact(drawing, side).map(|side| ((side * device).round() / device).ceil());
    let [x, y, width, height] = drawing.view;
    let scale = (frame.width / width).min(frame.height / height);
    Fit {
        left: ((frame.width - width * scale) / 2. - x * scale) * zoom * device,
        top: ((frame.height - height * scale) / 2. - y * scale) * zoom * device,
        scale: scale * zoom * device,
    }
}

/// `at` on the grid of device pixels. Half a pixel goes up, also below zero.
fn snap(at: Point<Pixels>, device: f32) -> Point<Pixels> {
    at.map(|at| px((f32::from(at) * device + 0.5).floor() / device))
}

impl MermaidSurface {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.on_release(|surface, cx| {
            if let Some(shot) = surface.shown.take() {
                shot.drop_images(cx);
            }
        })
        .detach();
        MermaidSurface::default()
    }

    pub fn set_request(&mut self, request: &str, cx: &mut Context<Self>) {
        if self.request == request {
            return;
        }
        self.request = request.to_string();
        if let Some(outcome) = library::find(request) {
            self.set_drawing(outcome, cx);
            return;
        }
        let request = self.request.clone();
        self.work = Some(cx.spawn(async move |surface, cx| {
            let outcome = library::render(&request).await;
            let _ = surface.update(cx, |surface, cx| surface.set_drawing(outcome, cx));
        }));
    }

    fn set_drawing(&mut self, drawing: Option<Arc<Drawing>>, cx: &mut Context<Self>) {
        self.drawing = drawing;
        self.wanted = None;
        self.work = None;
        if self.drawing.is_none() {
            self.show(None, cx);
        }
        cx.notify();
    }

    fn show(&mut self, shot: Option<Shot>, cx: &mut Context<Self>) {
        if let Some(old) = std::mem::replace(&mut self.shown, shot) {
            old.drop_images(cx);
        }
        cx.notify();
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drawing) = self.drawing.clone() else {
            return;
        };
        let device = window.scale_factor();
        // The scale factor already has the window's zoom in it.
        let page = window.display_scale_factor() / device;
        let outer = TransformationMatrix {
            rotation_scale: [[page, 0.], [0., page]],
            translation: [0., 0.],
        }
        .compose(window.transformation());
        let zoom = scaling(&outer).and_then(|zoom| Some((zoom, outer.inverse()?)));
        let Some((zoom, back)) = zoom else {
            let fit = |drawing: &Drawing| fit(drawing, bounds.size, 1., device);
            self.paint_at(&drawing, bounds.origin, &fit, window, cx);
            return;
        };
        // Chrome puts the frame on the grid before it enlarges it, and again after.
        let side = exact(&drawing, bounds.size);
        let corner = bounds.center() - point(px(side.width / 2.), px(side.height / 2.));
        let origin = outer.transform_logical_point(corner) + (snap(corner, device) - corner);
        window.with_transformation(back, |window| {
            let fit = |drawing: &Drawing| fit(drawing, bounds.size, zoom, device);
            self.paint_at(&drawing, origin, &fit, window, cx);
        });
    }

    fn paint_at(
        &mut self,
        drawing: &Arc<Drawing>,
        origin: Point<Pixels>,
        fit: &dyn Fn(&Drawing) -> Fit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let device = window.scale_factor();
        let mask = window.content_mask().bounds;
        let origin = snap(origin, device);

        let to_device = |at: Pixels, from: Pixels| f32::from(at - from) * device;
        let visible = Region::from_edges(
            to_device(mask.left(), origin.x).floor() as i32,
            to_device(mask.top(), origin.y).floor() as i32,
            to_device(mask.right(), origin.x).ceil() as i32,
            to_device(mask.bottom(), origin.y).ceil() as i32,
        );
        let wanted = fit(drawing);
        let whole = wanted.cover(0., 0., drawing.width, drawing.height);
        let visible = visible.intersect(whole);
        if visible.is_empty() {
            return;
        }

        self.update_pictures(drawing, wanted, whole, visible, cx);
        // An older picture is stretched until there is a new one.
        let Some(shot) = &self.shown else {
            return;
        };
        let now = fit(&shot.drawing);
        let stretch = now.scale / shot.fit.scale;
        let place = Place {
            origin: origin + point(px(now.left / device), px(now.top / device)),
            scale: now.scale / device,
        };
        // The page that Mermaid draws in has the browser's font smoothing, not the app's.
        let smoothing = window.text_system().font_smoothing();
        window.text_system().set_font_smoothing(None);
        for (layer, pictures) in shot.drawing.layers.iter().zip(&shot.pictures) {
            for Picture { image, region } in pictures {
                let x = now.left + (region.x as f32 - shot.fit.left) * stretch;
                let y = now.top + (region.y as f32 - shot.fit.top) * stretch;
                let side = size(region.width, region.height)
                    .map(|side| px(side as f32 * stretch / device));
                let corner = point(px(x / device), px(y / device));
                let bounds = Bounds::new(origin + corner, side);
                let _ = window.paint_image(
                    bounds,
                    bounds,
                    gpui::Corners::default(),
                    image.clone(),
                    0,
                    false,
                );
            }
            for line in &layer.lines {
                paint_line(line, &place, mask, window);
            }
        }
        window.text_system().set_font_smoothing(smoothing);
    }

    /// Makes new pictures if those there are do not fit.
    fn update_pictures(
        &mut self,
        drawing: &Arc<Drawing>,
        fit: Fit,
        whole: Region,
        visible: Region,
        cx: &mut Context<Self>,
    ) {
        let shown = self
            .shown
            .as_ref()
            .filter(|shot| Arc::ptr_eq(&shot.drawing, drawing));
        let fits = |shot: &Shot| shot.fit == fit && shot.region.contains(visible);
        if shown.is_some_and(fits) || self.wanted.is_some() {
            return;
        }
        let region = if whole.area() <= WHOLE {
            whole
        } else {
            visible.grow(MARGIN).intersect(whole)
        };
        let drawing = drawing.clone();
        if shown.is_none() && region.area() <= AT_ONCE {
            self.show(Some(Shot::take(drawing, fit, region)), cx);
            return;
        }
        self.wanted = Some((fit, region));
        let shot = cx
            .background_executor()
            .spawn(async move { Shot::take(drawing, fit, region) });
        self.work = Some(cx.spawn(async move |surface, cx| {
            let shot = shot.await;
            let _ = surface.update(cx, |surface, cx| {
                surface.wanted = None;
                surface.show(Some(shot), cx);
            });
        }));
    }
}

/// How much `matrix` enlarges, if it only moves and enlarges.
fn scaling(matrix: &TransformationMatrix) -> Option<f32> {
    let [[a, b], [c, d]] = matrix.rotation_scale;
    let only = b == 0. && c == 0. && a > 0. && (a - d).abs() < 1e-4;
    (only && !matrix.is_unit()).then_some(a)
}

fn paint_line(line: &Line, place: &Place, mask: Bounds<Pixels>, window: &mut Window) {
    // Tall enough for any font.
    let area = Bounds::from_corners(
        place.point(line.x - line.size, line.baseline - 2. * line.size),
        place.point(
            line.x + line.width + line.size,
            line.baseline + 2. * line.size,
        ),
    );
    if !area.intersects(&mask) {
        return;
    }
    let clip = line.clip.map(|[x, y, width, height]| ContentMask {
        bounds: Bounds::from_corners(place.point(x, y), place.point(x + width, y + height)),
    });
    let font_size = px(line.size * place.scale);
    window.with_content_mask(clip, |window| {
        for glyph in &line.glyphs {
            let origin = place.point(line.x + glyph.x, line.baseline);
            // A glyph that cannot be drawn would fail again on every frame.
            let _ = if glyph.is_emoji {
                window.paint_emoji(origin, glyph.font, glyph.id, font_size)
            } else {
                window.paint_glyph(origin, glyph.font, glyph.id, font_size, line.color)
            };
        }
    });
}

impl Render for MermaidSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                surface.update(cx, |surface, cx| surface.paint(bounds, window, cx));
            },
        )
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(width: f32, height: f32) -> Drawing {
        Drawing {
            width,
            height,
            view: [0., 0., width, height],
            layers: Vec::new(),
        }
    }

    #[test]
    fn a_drawing_is_in_the_middle_of_a_frame_of_whole_pixels() {
        // Laid out as 100.3 by 50.15, which a display with two pixels to the point rounds.
        let fit = fit(&drawing(200.6, 100.3), size(px(100.5), px(50.)), 1., 2.);

        // The frame is 101 by 51, and the width decides.
        let scale = 101. / 200.6;
        assert!((fit.scale - 2. * scale).abs() < 1e-4, "{}", fit.scale);
        assert!(fit.left.abs() < 1e-3, "{}", fit.left);
        assert!(
            (fit.top - (51. - 100.3 * scale)).abs() < 1e-3,
            "{}",
            fit.top
        );
    }

    #[test]
    fn the_view_box_fills_a_frame_and_not_the_whole_pixels_around_it() {
        let mut drawing = drawing(100., 200.);
        drawing.view = [0.5, 0.5, 99., 199.];

        let fit = fit(&drawing, size(px(60.), px(100.)), 1., 2.);

        assert!((fit.scale - 200. / 199.).abs() < 1e-4, "{}", fit.scale);
        assert!((fit.top + 0.5 * fit.scale).abs() < 1e-3, "{}", fit.top);
        // The frame is 100 device pixels wide, and the view box is in the middle of that.
        let left = (100. - 99. * fit.scale) / 2. - 0.5 * fit.scale;
        assert!((fit.left - left).abs() < 1e-3, "{}", fit.left);
    }

    #[test]
    fn a_zoomed_drawing_has_the_place_of_the_same_drawing_enlarged() {
        let side = size(px(120.5), px(300.));
        let natural = fit(&drawing(120.4, 300.), side, 1., 2.);
        let zoomed = fit(&drawing(120.4, 300.), side, 2.5, 2.);

        assert!((zoomed.scale - natural.scale * 2.5).abs() < 1e-4);
        assert!((zoomed.left - natural.left * 2.5).abs() < 1e-3);
    }

    #[test]
    fn half_a_pixel_goes_up_on_both_sides_of_zero() {
        let at = snap(point(px(0.25), px(-0.25)), 2.);
        assert_eq!(at, point(px(0.5), px(0.)));
    }

    #[test]
    fn only_an_enlargement_is_taken_out_of_a_transformation() {
        let matrix = |rotation_scale| TransformationMatrix {
            rotation_scale,
            translation: [3., 4.],
        };
        assert_eq!(scaling(&matrix([[1.5, 0.], [0., 1.5]])), Some(1.5));
        assert_eq!(scaling(&matrix([[0., 1.], [-1., 0.]])), None);
        assert_eq!(scaling(&TransformationMatrix::unit()), None);
    }
}
