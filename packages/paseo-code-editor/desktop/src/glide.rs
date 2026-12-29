//! Scrolling that takes a moment, as a browser's does after a press beside a
//! scrollbar's thumb and after a key that scrolls.

use std::time::{Duration, Instant};

/// After a key.
pub const KEY: Duration = Duration::from_millis(150);
/// After a press beside a thumb.
pub const PAGE: Duration = Duration::from_millis(100);

/// How far a view is scrolled down, and to the right.
pub type Scroll = [f64; 2];

/// It starts at the speed that the view had, and slows down to stand still.
#[derive(Clone, Debug)]
pub struct Glide {
    from: Scroll,
    /// By how much a second.
    speed: Scroll,
    to: Scroll,
    start: Instant,
    length: Duration,
}

impl Glide {
    pub fn new(from: Scroll, speed: Scroll, to: Scroll, start: Instant, length: Duration) -> Glide {
        Glide {
            from,
            speed,
            to,
            start,
            length,
        }
    }

    pub fn end(&self) -> Scroll {
        self.to
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.share(now) >= 1.
    }

    /// The part of its time that has passed.
    fn share(&self, now: Instant) -> f64 {
        let passed = now.saturating_duration_since(self.start);
        (passed.as_secs_f64() / self.length.as_secs_f64()).min(1.)
    }

    pub fn at(&self, now: Instant) -> Scroll {
        if self.is_over(now) {
            return self.to;
        }
        let s = self.share(now);
        let time = self.length.as_secs_f64();
        std::array::from_fn(|axis| {
            self.from[axis]
                + self.speed[axis] * time * (s * (s - 1.) * (s - 1.))
                + (self.to[axis] - self.from[axis]) * (s * s * (3. - 2. * s))
        })
    }

    pub fn speed_at(&self, now: Instant) -> Scroll {
        let s = self.share(now);
        let time = self.length.as_secs_f64();
        std::array::from_fn(|axis| {
            self.speed[axis] * ((3. * s - 1.) * (s - 1.))
                + (self.to[axis] - self.from[axis]) / time * (6. * s * (1. - s))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_on_at_the_speed_it_had() {
        let start = Instant::now();
        let first = Glide::new([0., 0.], [0., 0.], [40., 0.], start, KEY);
        let middle = start + KEY / 2;
        assert!((first.at(middle)[0] - 20.).abs() < 0.01);
        assert!(!first.is_over(middle));
        assert!(first.is_over(start + KEY));
        assert_eq!(first.at(start + KEY), [40., 0.]);

        let speed = first.speed_at(middle);
        let second = Glide::new(first.at(middle), speed, [80., 0.], middle, KEY);
        let soon = Duration::from_millis(1);
        let (before, after) = (first.at(middle - soon)[0], second.at(middle + soon)[0]);
        assert!((after - 20. - (20. - before)).abs() < 0.05);
        assert_eq!(second.end(), [80., 0.]);
    }
}
