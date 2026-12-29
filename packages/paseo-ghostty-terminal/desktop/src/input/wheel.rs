//! Wheel and trackpad movement as whole rows. How far each goes is what Paseo's
//! other terminals do with it: xterm.js, in a viewport from VS Code.

use gpui::ScrollDelta;

use super::keys::Platform;

/// Logical pixels one line of a mouse wheel scrolls the viewport on macOS.
/// Elsewhere GPUI has already multiplied a notch by the system's lines for it.
const MAC_LINE: f32 = 50.;
const MAC_TRACKPAD_SPEED: f32 = 1.25;
/// How many times as far the wheel goes while Alt is held.
const FAST: f32 = 5.;
/// Pixels Chromium makes of one line of a mouse wheel on macOS. What a program is told
/// follows them, and not the viewport.
const MAC_PROGRAM_LINE: f64 = 40.;
/// Movements shorter than this are taken for a trackpad's, and count less toward
/// what a program is told. A slow notch of a mouse on macOS is one too.
const PROGRAM_NOTCH: f64 = 50.;
const PROGRAM_TRACKPAD_SPEED: f64 = 0.3;

/// Keeps the difference to the rows scrolled, so that slow movement adds up.
#[derive(Clone, Copy, Debug, Default)]
pub struct WheelAccumulator {
    /// In rows.
    viewport: f32,
    /// In steps. A sum on the edge of one falls to the side that it does in xterm.js,
    /// which counts in doubles.
    program: f64,
}

/// One wheel or trackpad event, and what its distance depends on.
#[derive(Clone, Copy, Debug)]
pub struct Turned {
    pub delta: ScrollDelta,
    /// How many times as large the terminal is drawn. The text follows the fingers
    /// on screen, so the same movement is fewer rows of a larger one.
    pub zoom: f32,
    pub shift: bool,
    pub alt: bool,
    pub platform: Platform,
    pub cell_height: f32,
    pub viewport_rows: u16,
    /// The rows of the history over the viewport, and those under it.
    pub above: u64,
    pub below: u64,
}

impl WheelAccumulator {
    /// The rows to scroll the viewport; positive is up.
    pub fn rows(&mut self, turned: Turned) -> i32 {
        let cell_height = turned.cell_height.max(1.);
        let fast = if turned.alt { FAST } else { 1. };
        let rows = match turned.delta {
            ScrollDelta::Pixels(moved) if moved.x.abs() > moved.y.abs() && !turned.shift => 0.,
            ScrollDelta::Pixels(moved) => {
                let speed = if turned.platform == Platform::Mac {
                    MAC_TRACKPAD_SPEED
                } else {
                    1.
                };
                let pixels = turned.vertical(f32::from(moved.x), f32::from(moved.y));
                away_from_zero(pixels * speed * fast / turned.zoom) / cell_height
            }
            ScrollDelta::Lines(moved) => {
                let lines = turned.vertical(moved.x, moved.y);
                let rows = if turned.platform == Platform::Mac {
                    away_from_zero(whole_notch(lines) * MAC_LINE * fast / turned.zoom) / cell_height
                } else {
                    lines * fast
                };
                // Windows can ask for a screen per notch, as an enormous count.
                let screen = f32::from(turned.viewport_rows.saturating_sub(1).max(1));
                rows.clamp(-screen, screen)
            }
        };
        let to = (self.viewport + rows).clamp(-(turned.below as f32), turned.above as f32);
        // The viewport is at the row nearest to where the wheel has it.
        self.viewport = 0.;
        take(&mut self.viewport, to, f32::round)
    }

    /// The step to tell a program about: 1 up, -1 down or 0. One event is never
    /// more than one step, however far it went.
    pub fn step(&mut self, turned: Turned) -> i32 {
        // xterm.js leaves the wheel with Shift to what is around the terminal.
        if turned.shift {
            return 0;
        }
        self.program += match turned.delta {
            ScrollDelta::Pixels(moved) => turned.program_rows(f64::from(moved.y)),
            ScrollDelta::Lines(moved) if turned.platform == Platform::Mac => {
                turned.program_rows(f64::from(moved.y) * MAC_PROGRAM_LINE)
            }
            ScrollDelta::Lines(moved) => f64::from(whole_notch(moved.y)),
        };
        let steps = self.program.trunc();
        self.program -= steps;
        (steps as i32).signum()
    }
}

impl Turned {
    /// Some systems turn Shift and the wheel into horizontal movement.
    fn vertical(&self, x: f32, y: f32) -> f32 {
        if y == 0. && self.shift {
            x
        } else {
            y
        }
    }

    /// What `pixels` on the screen count for a program.
    fn program_rows(&self, pixels: f64) -> f64 {
        let pixels = pixels / f64::from(self.zoom);
        let speed = if pixels.abs() < PROGRAM_NOTCH {
            PROGRAM_TRACKPAD_SPEED
        } else {
            1.
        };
        let fast = if self.alt { f64::from(FAST) } else { 1. };
        pixels * fast / f64::from(self.cell_height.max(1.)) * speed
    }
}

/// macOS reports a slow click of the wheel as a tenth of one.
fn whole_notch(lines: f32) -> f32 {
    if lines == 0. {
        0.
    } else {
        lines.signum() * lines.abs().max(1.)
    }
}

/// `pixels` as whole ones, at least one if there is any.
fn away_from_zero(pixels: f32) -> f32 {
    pixels.abs().ceil().copysign(pixels)
}

/// Adds `rows` to `pending` and takes out as many as `whole` makes of them.
fn take(pending: &mut f32, rows: f32, whole: fn(f32) -> f32) -> i32 {
    let total = *pending + rows;
    let whole = whole(total);
    *pending = total - whole;
    whole as i32
}

#[cfg(test)]
mod tests {
    use gpui::{point, px};

    use super::*;

    fn pixels(y: f32) -> ScrollDelta {
        ScrollDelta::Pixels(point(px(0.), px(y)))
    }

    fn lines(y: f32) -> ScrollDelta {
        ScrollDelta::Lines(point(0., y))
    }

    fn turned(platform: Platform, delta: ScrollDelta) -> Turned {
        Turned {
            delta,
            zoom: 1.,
            shift: false,
            alt: false,
            platform,
            cell_height: 10.,
            viewport_rows: 24,
            above: 100,
            below: 100,
        }
    }

    /// The rows each event scrolls, from a fresh accumulator.
    fn scrolled(platform: Platform, events: &[ScrollDelta]) -> Vec<i32> {
        let mut wheel = WheelAccumulator::default();
        events
            .iter()
            .map(|&delta| wheel.rows(turned(platform, delta)))
            .collect()
    }

    /// The step each event is to a program.
    fn steps(platform: Platform, events: &[ScrollDelta]) -> Vec<i32> {
        let mut wheel = WheelAccumulator::default();
        events
            .iter()
            .map(|&delta| wheel.step(turned(platform, delta)))
            .collect()
    }

    #[test]
    fn parts_of_a_row_add_up() {
        let events = [4., 4., 4., -2., -20.].map(pixels);

        assert_eq!(scrolled(Platform::Linux, &events), [0, 1, 0, 0, -2]);
    }

    #[test]
    fn a_mac_trackpad_scrolls_a_quarter_further() {
        assert_eq!(scrolled(Platform::Mac, &[pixels(40.)]), [5]);
        assert_eq!(scrolled(Platform::Linux, &[pixels(40.)]), [4]);
    }

    #[test]
    fn part_of_a_pixel_counts_as_one() {
        // 6.25 px count as 7.
        assert_eq!(scrolled(Platform::Mac, &[pixels(5.); 4]), [1, 0, 1, 1]);
        assert_eq!(scrolled(Platform::Mac, &[pixels(-5.); 4]), [-1, 0, -1, -1]);
    }

    #[test]
    fn nothing_is_kept_of_a_swipe_past_the_end() {
        let mut wheel = WheelAccumulator::default();
        let mut at_the_end = |delta| {
            wheel.rows(Turned {
                below: 0,
                ..turned(Platform::Linux, delta)
            })
        };

        assert_eq!([at_the_end(pixels(-4.)), at_the_end(pixels(6.))], [0, 1]);
    }

    #[test]
    fn a_swipe_that_goes_further_sideways_scrolls_nothing() {
        let swipe = |x| ScrollDelta::Pixels(point(px(x), px(40.)));

        assert_eq!(scrolled(Platform::Mac, &[swipe(41.), swipe(-40.)]), [0, 5]);
    }

    #[test]
    fn alt_scrolls_five_times_as_far() {
        let mut wheel = WheelAccumulator::default();
        let mut fast = |platform, delta| {
            wheel.rows(Turned {
                alt: true,
                ..turned(platform, delta)
            })
        };

        assert_eq!(fast(Platform::Mac, pixels(8.)), 5);
        assert_eq!(fast(Platform::Linux, lines(-3.)), -15);
    }

    #[test]
    fn a_wheel_notch_scrolls_as_far_as_in_a_page() {
        // Linux and Windows count the lines themselves.
        for platform in [Platform::Linux, Platform::Windows] {
            assert_eq!(scrolled(platform, &[lines(3.), lines(-3.)]), [3, -3]);
        }
        assert_eq!(scrolled(Platform::Mac, &[lines(1.), lines(-0.1)]), [5, -5]);
        assert_eq!(scrolled(Platform::Mac, &[lines(2.)]), [10]);
    }

    #[test]
    fn a_zoomed_terminal_scrolls_as_far_on_the_screen() {
        let mut wheel = WheelAccumulator::default();
        let mut zoomed = |delta| {
            wheel.rows(Turned {
                zoom: 2.,
                ..turned(Platform::Mac, delta)
            })
        };

        assert_eq!([zoomed(pixels(32.)), zoomed(lines(-2.))], [2, -5]);
    }

    #[test]
    fn a_screen_per_notch_stops_at_a_screen() {
        let events = [lines(u32::MAX as f32)];

        assert_eq!(scrolled(Platform::Windows, &events), [23]);
    }

    #[test]
    fn a_program_hears_of_one_step_at_a_time() {
        assert_eq!(steps(Platform::Linux, &[lines(3.), lines(-0.1)]), [1, -1]);
        assert_eq!(steps(Platform::Mac, &[lines(3.), lines(-1.)]), [1, -1]);
        // A trackpad has to travel three times as far.
        assert_eq!(steps(Platform::Mac, &[pixels(20.); 4]), [0, 1, 0, 1]);
        assert_eq!(steps(Platform::Mac, &[pixels(-120.)]), [-1]);
    }

    #[test]
    fn a_notch_of_a_mac_mouse_is_less_than_a_step() {
        let notches = |lines_down: f32, zoom, alt| {
            let mut wheel = WheelAccumulator::default();
            [(); 5].map(|()| {
                wheel.step(Turned {
                    cell_height: 17.,
                    zoom,
                    alt,
                    ..turned(Platform::Mac, lines(-lines_down))
                })
            })
        };

        // 40 px count as 12, which are 0.7 rows.
        assert_eq!(notches(1., 1., false), [0, -1, -1, 0, -1]);
        assert_eq!(notches(0.1, 1., false), [0; 5]);
        assert_eq!(notches(1., 1., true), [-1; 5]);
        assert_eq!(notches(2., 1., false), [-1; 5]);
        assert_eq!(notches(2., 2., false), [0, -1, -1, 0, -1]);

        // Seven times 6/7 of a step are not quite six in doubles.
        let mut wheel = WheelAccumulator::default();
        let steps = [(); 8].map(|()| {
            wheel.step(Turned {
                cell_height: 14.,
                ..turned(Platform::Mac, lines(-1.))
            })
        });
        assert_eq!(steps, [0, -1, -1, -1, -1, -1, 0, -1]);
    }

    #[test]
    fn a_program_is_not_told_of_the_wheel_with_shift() {
        let mut wheel = WheelAccumulator::default();

        for platform in [Platform::Linux, Platform::Mac] {
            for delta in [point(0., 3.), point(3., 0.)] {
                let shifted = Turned {
                    shift: true,
                    ..turned(platform, ScrollDelta::Lines(delta))
                };
                assert_eq!(wheel.step(shifted), 0);
            }
        }
    }

    #[test]
    fn shift_takes_back_a_wheel_turned_sideways() {
        let sideways = turned(Platform::Linux, ScrollDelta::Lines(point(3., 0.)));
        let mut wheel = WheelAccumulator::default();

        assert_eq!(wheel.rows(sideways), 0);
        let shifted = Turned {
            shift: true,
            ..sideways
        };
        assert_eq!(wheel.rows(shifted), 3);
    }
}
