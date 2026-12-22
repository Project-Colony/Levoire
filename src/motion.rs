//! Movements of the window. All of them are immediate when the user asks for
//! reduced motion.

use colony_ui::effects_enabled;
use iced::time::{Duration, Instant};

/// Something that comes or goes: 0 when it is away, 1 when it is there.
#[derive(Debug, Clone, Copy)]
pub struct Fade {
    there: bool,
    from: f32,
    since: Option<Instant>,
    duration: Duration,
}

impl Fade {
    pub const fn new(there: bool, duration: Duration) -> Self {
        Self {
            there,
            from: 0.0,
            since: None,
            duration,
        }
    }

    pub fn is_there(&self) -> bool {
        self.there
    }

    pub fn turn(&mut self, there: bool, now: Instant) {
        if self.there != there {
            self.from = self.value(now);
            self.there = there;
            self.since = effects_enabled().then_some(now);
        }
    }

    pub fn value(&self, now: Instant) -> f32 {
        let to = if self.there { 1.0 } else { 0.0 };
        let Some(since) = self.since else {
            return to;
        };
        let time = now.saturating_duration_since(since).as_secs_f32();
        let share = (time / self.duration.as_secs_f32()).min(1.0);
        // Quick at first, then slower.
        self.from + (to - self.from) * (1.0 - (1.0 - share).powi(3))
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|since| now.saturating_duration_since(since) < self.duration)
    }
}

/// How long a movement takes to cover most of its distance.
const EASE: f32 = 0.045;
/// A frame that comes late does not make a jump.
const LONGEST_FRAME: f32 = 0.05;

/// A distance covered a bit in each frame. A new notch of the wheel adds to
/// what is left.
#[derive(Debug, Clone, Copy, Default)]
pub struct Glide {
    left: f32,
    last: Option<Instant>,
}

impl Glide {
    /// Adds a distance. Gives back what to move at once: all of it without
    /// animations.
    #[must_use]
    pub fn push(&mut self, distance: f32) -> f32 {
        // Turning the wheel the other way stops first.
        if self.left * distance < 0.0 {
            self.left = 0.0;
        }
        self.left += distance;
        if effects_enabled() {
            0.0
        } else {
            self.finish()
        }
    }

    /// Ends the movement now, and gives what was left of it.
    #[must_use]
    pub fn finish(&mut self) -> f32 {
        self.last = None;
        std::mem::take(&mut self.left)
    }

    /// The part to move in this frame.
    pub fn frame(&mut self, now: Instant) -> f32 {
        let elapsed = self.last.replace(now).map_or(1.0 / 120.0, |last| {
            now.saturating_duration_since(last).as_secs_f32()
        });
        let part = self.left * (1.0 - (-elapsed.min(LONGEST_FRAME) / EASE).exp());
        if (self.left - part).abs() < 0.5 {
            return self.finish();
        }
        self.left -= part;
        part
    }

    pub fn is_moving(&self) -> bool {
        self.left != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_covers_its_distance_whatever_the_frames() {
        for frame in [5, 7, 80] {
            let mut glide = Glide::default();
            let mut covered = glide.push(300.0);
            let mut now = Instant::now();
            let mut frames = 0;
            while glide.is_moving() {
                covered += glide.frame(now);
                now += Duration::from_millis(frame);
                frames += 1;
            }
            assert!((covered - 300.0).abs() < 0.01, "{covered} at {frame} ms");
            assert!(frames > 2, "{frame} ms");
        }
    }

    #[test]
    fn turning_back_does_not_wait_for_the_end() {
        let mut glide = Glide::default();
        let _ = glide.push(300.0);
        let _ = glide.push(-10.0);
        assert_eq!(glide.finish(), -10.0);
        assert!(!glide.is_moving());
    }

    #[test]
    fn a_fade_goes_back_from_where_it_is() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut fade = Fade::new(false, Duration::from_millis(100));
        assert_eq!(fade.value(start), 0.0);

        fade.turn(true, start);
        let half = fade.value(at(50));
        assert!((0.5..1.0).contains(&half));
        fade.turn(false, at(50));
        assert!((fade.value(at(50)) - half).abs() < 0.001);
        assert_eq!(fade.value(at(200)), 0.0);
        assert!(!fade.is_moving(at(200)));
    }
}
