//! YeZi: eases a mouse wheel's notches in over a few frames instead of jumping whole lines at once.
//!
//! Uses only `std`, so `apps/gpui/tests/wheel_glide.rs` can run the tests on every platform.

use std::time::{Duration, Instant};

/// How long one notch takes to come to rest.
pub const GLIDE_DURATION: Duration = Duration::from_millis(140);

/// Lines scrolled along x and y.
pub type Lines = [f32; 2];

/// Lines still on their way: from `from` at `start` to `to`, with `sent` already dispatched.
#[derive(Clone, Copy, Debug)]
pub struct WheelGlide {
    start: Instant,
    from: Lines,
    to: Lines,
    sent: Lines,
}

impl WheelGlide {
    pub fn new(delta: Lines, now: Instant) -> Self {
        Self {
            start: now,
            from: [0.0; 2],
            to: delta,
            sent: [0.0; 2],
        }
    }

    /// Adds a notch. It extends the distance left, or replaces it when the wheel turned back.
    pub fn push(&mut self, delta: Lines, now: Instant) {
        let at = self.at(now);
        for axis in 0..2 {
            let turned_back = (self.to[axis] - at[axis]) * delta[axis] < 0.0;
            let base = if turned_back { at[axis] } else { self.to[axis] };
            self.to[axis] = base + delta[axis];
        }
        self.from = at;
        self.start = now;
    }

    /// Lines to scroll in the frame drawn at `now`.
    pub fn step(&mut self, now: Instant) -> Lines {
        self.advance(self.at(now))
    }

    /// All the lines not dispatched yet.
    pub fn finish(&mut self) -> Lines {
        self.advance(self.to)
    }

    pub fn is_done(&self) -> bool {
        self.sent == self.to
    }

    fn at(&self, now: Instant) -> Lines {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / GLIDE_DURATION.as_secs_f32();
        if progress >= 1.0 {
            return self.to;
        }
        let eased = 1.0 - (1.0 - progress).powi(3);
        std::array::from_fn(|axis| self.from[axis] + (self.to[axis] - self.from[axis]) * eased)
    }

    fn advance(&mut self, at: Lines) -> Lines {
        let step = std::array::from_fn(|axis| at[axis] - self.sent[axis]);
        self.sent = at;
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);

    /// Runs frames until the glide ends and returns the lines of each.
    fn play(glide: &mut WheelGlide, mut now: Instant) -> Vec<f32> {
        let mut steps = Vec::new();
        while !glide.is_done() {
            now += FRAME;
            steps.push(glide.step(now)[1]);
            assert!(steps.len() < 100, "the glide never ends");
        }
        steps
    }

    #[test]
    fn a_notch_slows_down_and_scrolls_its_full_distance() {
        let now = Instant::now();
        let mut glide = WheelGlide::new([0.0, -3.0], now);
        let steps = play(&mut glide, now);
        assert_eq!(steps.len(), 9, "140 ms at 16 ms a frame");
        assert!(steps
            .windows(2)
            .all(|pair| pair[0] < pair[1] && pair[1] <= 0.0));
        assert!((steps.iter().sum::<f32>() + 3.0).abs() < 1e-4);
    }

    #[test]
    fn notches_add_up_while_gliding() {
        let now = Instant::now();
        let mut glide = WheelGlide::new([0.0, -3.0], now);
        let first = glide.step(now + FRAME)[1];
        glide.push([0.0, -3.0], now + FRAME);
        let rest: f32 = play(&mut glide, now + FRAME).iter().sum();
        assert!((first + rest + 6.0).abs() < 1e-4);
    }

    #[test]
    fn turning_back_drops_the_distance_left() {
        let now = Instant::now();
        let mut glide = WheelGlide::new([0.0, -3.0], now);
        let first = glide.step(now + FRAME)[1];
        glide.push([0.0, 3.0], now + FRAME);
        let rest: f32 = play(&mut glide, now + FRAME).iter().sum();
        assert!((rest - 3.0).abs() < 1e-4, "{first} then {rest}");
    }

    #[test]
    fn finishing_early_sends_what_is_left_once() {
        let now = Instant::now();
        let mut glide = WheelGlide::new([2.0, 0.0], now);
        let first = glide.step(now + FRAME)[0];
        assert!((first + glide.finish()[0] - 2.0).abs() < 1e-4);
        assert!(glide.is_done());
        assert_eq!(glide.finish(), [0.0, 0.0]);
    }
}
