//! The scrollbars that Chromium draws for the web editor's `scrollbar-width: thin`
//! on macOS: with a mouse a lane of their own, with a trackpad a thumb over the
//! text while it scrolls. Their measures come from the renderer, whose scroll views
//! have the same ones.

use std::ops::Range;
use std::time::Instant;

use react_native_gpui::thin_scroll_bar::{Kind, Thumb, AUTO_HIDE, EXPAND, FADE, ROOM};

use crate::document::{Geometry, Rect, Size};

/// How much of the view a press beside the thumb scrolls.
const PAGE: f64 = 0.875;

/// The room that the scrollbars take: their width, or 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lanes {
    pub vertical: f32,
    pub horizontal: f32,
}

impl Lanes {
    /// A bar is as wide on the screen whatever the zoom of the window is.
    pub fn needed(sideways: bool, down: bool, zoom: f32) -> Lanes {
        let lane = ROOM / zoom;
        Lanes {
            vertical: if down { lane } else { 0. },
            horizontal: if sideways { lane } else { 0. },
        }
    }

    pub fn or(self, other: Lanes) -> Lanes {
        Lanes {
            vertical: self.vertical.max(other.vertical),
            horizontal: self.horizontal.max(other.horizontal),
        }
    }
}

/// A scrollbar of a view that has somewhere to scroll to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub vertical: bool,
    pub track: Rect,
    thumb: Thumb,
    kind: Kind,
    zoom: f32,
    /// How far the view is scrolled, and at most can be.
    offset: f64,
    range: f64,
    view: f64,
}

impl Bar {
    pub fn new(
        geometry: &Geometry,
        size: &Size,
        top: f64,
        left: f32,
        vertical: bool,
    ) -> Option<Bar> {
        let (width, height) = (geometry.client_width, geometry.client_height);
        let (view, total, offset) = if vertical {
            (f64::from(height), geometry.scroll_height, top)
        } else {
            (
                f64::from(width),
                f64::from(geometry.scroll_width),
                f64::from(left),
            )
        };
        let range = total - view;
        let kind = if size.classic_scrollbars {
            Kind::Legacy
        } else {
            Kind::Overlay
        };
        let along = view as f32;
        let thumb = kind.thumb(along, range as f32, offset as f32, size.scale, size.zoom)?;
        let reach = kind.reach() / size.zoom;
        let track = if vertical {
            rect(geometry.width - reach..geometry.width, 0. ..along)
        } else {
            rect(0. ..along, geometry.height - reach..geometry.height)
        };
        Some(Bar {
            vertical,
            track,
            thumb,
            kind,
            zoom: size.zoom,
            offset,
            range,
            view,
        })
    }

    /// Where the thumb is painted. `expansion` goes from 0 to 1 while one over the
    /// text grows under the pointer.
    pub fn painted(&self, expansion: f32) -> Rect {
        let (thickness, margin) = self.kind.thickness(expansion);
        let along = self.thumb.painted_start..self.thumb.painted_start + self.thumb.painted_length;
        let across = |edge: f32| {
            let end = edge - margin / self.zoom;
            end - thickness / self.zoom..end
        };
        if self.vertical {
            rect(across(self.track.right), along)
        } else {
            rect(along, across(self.track.bottom))
        }
    }

    fn along(&self, x: f32, y: f32) -> f32 {
        if self.vertical {
            y
        } else {
            x
        }
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        contains(&self.track, x, y)
    }

    /// Whether the thumb is beside a point of the track.
    pub fn is_on_thumb(&self, x: f32, y: f32) -> bool {
        self.has(x, y) && self.thumb.covers(self.along(x, y))
    }

    /// How far the view is scrolled.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// Where a press beside the thumb scrolls to: a page towards the pointer.
    pub fn page(&self, x: f32, y: f32) -> f64 {
        let page = self.view * PAGE;
        if self.along(x, y) < self.thumb.start {
            self.offset - page
        } else {
            self.offset + page
        }
    }

    pub fn grab(&self, x: f32, y: f32) -> Grab {
        Grab {
            vertical: self.vertical,
            at: self.along(x, y),
            offset: self.offset,
        }
    }

    /// How far to scroll for the thumb held by `grab` to be at a point.
    pub fn drag(&self, grab: Grab, x: f32, y: f32) -> f64 {
        // How far the thumb can move.
        let travel = self.view as f32 - self.thumb.length;
        if travel <= 0. {
            return self.offset;
        }
        let moved = self.along(x, y) - grab.at;
        grab.offset + f64::from(moved / travel) * self.range
    }
}

/// Where the pointer took hold of a thumb, and how far the view was scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grab {
    pub vertical: bool,
    at: f32,
    offset: f64,
}

fn rect(x: Range<f32>, y: Range<f32>) -> Rect {
    Rect {
        left: x.start,
        top: y.start,
        right: x.end,
        bottom: y.end,
    }
}

pub fn contains(rect: &Rect, x: f32, y: f32) -> bool {
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

/// How visible the thumbs over the text are, between 0 and 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fade {
    last: Option<Instant>,
}

impl Fade {
    /// The view scrolled, or the pointer left a bar.
    pub fn touch(&mut self, now: Instant) {
        self.last = Some(now);
    }

    pub fn opacity(&self, now: Instant) -> f32 {
        let Some(last) = self.last else {
            return 0.;
        };
        let fading = now
            .saturating_duration_since(last)
            .saturating_sub(AUTO_HIDE);
        (1. - fading.as_secs_f32() / FADE.as_secs_f32()).max(0.)
    }
}

/// How far a thumb over the text has grown that the pointer reached at `since`.
pub fn expansion(since: Instant, now: Instant) -> f32 {
    let grown = now.saturating_duration_since(since);
    (grown.as_secs_f32() / EXPAND.as_secs_f32()).min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(scroll_width: f32, scroll_height: f64) -> Geometry {
        Geometry {
            width: 880.,
            height: 692.,
            client_width: 880.,
            client_height: 692.,
            scroll_width,
            scroll_height,
            ..Geometry::default()
        }
    }

    fn size(classic_scrollbars: bool, zoom: f32) -> Size {
        Size {
            width: 880.,
            height: 692.,
            scale: 2. * zoom,
            zoom,
            classic_scrollbars,
        }
    }

    #[test]
    fn a_thumb_is_where_chromium_has_it() {
        let classic = size(true, 1.);
        let bar = Bar::new(&geometry(1505.27, 692.), &classic, 0., 400., false).unwrap();
        let thumb = bar.painted(0.);
        assert!((thumb.left - 236.8).abs() < 0.5, "{thumb:?}");
        assert!((thumb.right - 745.3).abs() < 0.5, "{thumb:?}");
        assert_eq!((thumb.top, thumb.bottom), (684., 690.));

        // One at its shortest has no room before and after it.
        let long = geometry(880., 1_740_000.);
        let thumb = Bar::new(&long, &classic, 0., 0., true).unwrap().painted(0.);
        assert_eq!((thumb.top, thumb.bottom), (0., 16.));
        assert_eq!((thumb.left, thumb.right), (872., 878.));
        assert_eq!(
            Bar::new(&geometry(880., 692.), &classic, 0., 0., true),
            None
        );
    }

    #[test]
    fn a_bar_is_as_wide_on_the_screen_in_a_zoomed_window() {
        let long = geometry(880., 1_740_000.);
        let bar = Bar::new(&long, &size(true, 2.), 0., 0., true).unwrap();
        assert_eq!((bar.track.left, bar.track.right), (874.5, 880.));
        let thumb = bar.painted(0.);
        assert_eq!((thumb.left, thumb.right), (876., 879.));
        assert_eq!((thumb.top, thumb.bottom), (0., 8.));
        assert_eq!(Lanes::needed(false, true, 2.).vertical, 5.5);
    }

    #[test]
    fn a_thumb_over_the_text_grows_under_the_pointer() {
        let bar = Bar::new(&geometry(880., 1384.), &size(false, 1.), 0., 0., true).unwrap();
        let (resting, grown) = (bar.painted(0.), bar.painted(1.));
        assert_eq!((resting.left, resting.right), (872.5, 878.5));
        assert_eq!((grown.left, grown.right), (869., 878.));
    }

    #[test]
    fn dragging_a_thumb_scrolls_by_as_much_of_the_range() {
        let bar = Bar::new(&geometry(880., 1384.), &size(true, 1.), 0., 0., true).unwrap();
        let grab = bar.grab(875., 100.);
        assert!(bar.is_on_thumb(875., 100.));
        assert_eq!(bar.drag(grab, 0., 100. + 173.), 346.);
        assert_eq!(bar.page(875., 600.), 692. * 0.875);
    }

    #[test]
    fn a_thumb_over_the_text_fades_after_the_last_scroll() {
        let start = Instant::now();
        let mut fade = Fade::default();
        assert_eq!(fade.opacity(start), 0.);
        fade.touch(start);
        assert_eq!(fade.opacity(start + AUTO_HIDE), 1.);
        assert_eq!(fade.opacity(start + AUTO_HIDE + FADE / 2), 0.5);
        assert_eq!(fade.opacity(start + AUTO_HIDE + FADE), 0.);
    }
}
