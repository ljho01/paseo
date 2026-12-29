//! The scrollbar right of the grid. Its shape and when it shows are those of VS
//! Code's, which Paseo's other terminals have through xterm.js.

use std::ops::Range;
use std::time::{Duration, Instant};

use paseo_ghostty_vt::Scrollbar;

/// How wide it is. The grid never reaches under it.
pub const WIDTH: f32 = 8.;
/// How long it stays after the last scroll with the pointer elsewhere.
pub const HIDE_DELAY: Duration = Duration::from_millis(500);

const MIN_SLIDER: f32 = 20.;
const FADE_IN: Duration = Duration::from_millis(100);
const FADE_OUT: Duration = Duration::from_millis(800);

/// Where the slider is, in logical pixels from the top of the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    /// The first row in view.
    row: u64,
    top: f32,
    length: f32,
    /// Pixels the slider moves per row scrolled.
    pixels_per_row: f32,
}

impl Slider {
    /// `None` when everything is in view. `height` is the grid's.
    pub fn new(scrollbar: Scrollbar, height: f32) -> Option<Slider> {
        let hidden = scrollbar.total.saturating_sub(scrollbar.visible);
        if hidden == 0 || height <= 0. {
            return None;
        }
        let share = scrollbar.visible as f32 / scrollbar.total as f32;
        let length = (height * share).floor().max(MIN_SLIDER).min(height);
        let pixels_per_row = (height - length) / hidden as f32;
        Some(Slider {
            row: scrollbar.offset,
            top: (scrollbar.offset as f32 * pixels_per_row).round(),
            length,
            pixels_per_row,
        })
    }

    pub fn span(&self) -> Range<f32> {
        self.top..self.top + self.length
    }

    /// Takes hold of the slider at `y`. A press beside it first brings its
    /// middle there.
    pub fn grab(&self, y: f32) -> Grab {
        let row = if self.span().contains(&y) {
            self.row
        } else {
            self.rows(y - self.length / 2.).max(0.) as u64
        };
        Grab { y, row }
    }

    /// The first row in view once the pointer that holds on at `grab` is at `y`.
    pub fn drag(&self, grab: Grab, y: f32) -> u64 {
        (grab.row as f32 + self.rows(y - grab.y)).max(0.) as u64
    }

    fn rows(&self, pixels: f32) -> f32 {
        if self.pixels_per_row <= 0. {
            return 0.;
        }
        (pixels / self.pixels_per_row).round()
    }
}

/// Where the pointer took hold of the slider, and the first row in view then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grab {
    y: f32,
    pub row: u64,
}

/// How visible the scrollbar is, between 0 and 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fade {
    shown: bool,
    /// When the last change began, and how visible it was then.
    change: Option<(Instant, f32)>,
}

impl Fade {
    pub fn set(&mut self, shown: bool, now: Instant) {
        if self.shown != shown {
            self.change = Some((now, self.opacity(now)));
            self.shown = shown;
        }
    }

    pub fn opacity(&self, now: Instant) -> f32 {
        let end = if self.shown { 1. } else { 0. };
        let Some((since, start)) = self.change else {
            return end;
        };
        start + (end - start) * self.progress(now.saturating_duration_since(since))
    }

    pub fn is_changing(&self, now: Instant) -> bool {
        self.change
            .is_some_and(|(since, _)| self.progress(now.saturating_duration_since(since)) < 1.)
    }

    fn progress(&self, elapsed: Duration) -> f32 {
        let length = if self.shown { FADE_IN } else { FADE_OUT };
        (elapsed.as_secs_f32() / length.as_secs_f32()).min(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slider(total: u64, offset: u64) -> Slider {
        let scrollbar = Scrollbar {
            total,
            offset,
            visible: 50,
        };
        Slider::new(scrollbar, 700.).unwrap()
    }

    #[test]
    fn the_slider_is_as_long_as_the_share_in_view() {
        assert_eq!(slider(100, 0).span(), 0. ..350.);
        assert_eq!(slider(100, 50).span(), 350. ..700.);
        // But never too short to take hold of.
        assert_eq!(slider(100_000, 99_950).span(), 680. ..700.);

        let nothing_hidden = Scrollbar {
            total: 50,
            offset: 0,
            visible: 50,
        };
        assert_eq!(Slider::new(nothing_hidden, 700.), None);
    }

    #[test]
    fn dragging_moves_by_the_rows_under_the_slider() {
        let slider = slider(150, 50);
        let grab = slider.grab(slider.top + 10.);
        assert_eq!(grab.row, 50);
        assert_eq!(slider.drag(grab, slider.top + 10.), 50);
        assert_eq!(slider.drag(grab, slider.top + 10. + 233.5), 100);
        assert_eq!(slider.drag(grab, -500.), 0);

        // A press below brings the middle of the slider there.
        let below = slider.grab(600.);
        assert_eq!(below.row, 104);
        assert_eq!(slider.drag(below, 600.), 104);
    }

    #[test]
    fn a_fade_turns_back_from_where_it_is() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut fade = Fade::default();
        assert_eq!(fade.opacity(start), 0.);
        assert!(!fade.is_changing(start));

        fade.set(true, start);
        assert_eq!(fade.opacity(at(50)), 0.5);
        assert!(fade.is_changing(at(50)));
        fade.set(false, at(50));
        assert_eq!(fade.opacity(at(450)), 0.25);
        assert_eq!(fade.opacity(at(850)), 0.);
        assert!(!fade.is_changing(at(850)));
    }
}
