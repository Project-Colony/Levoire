//! What moves a strip without a new press: a key held down, and the scroll that
//! goes on by itself.

use super::{Action, Desk, Message, Neighbour, Reader, Stage};
use crate::awake;
use crate::i18n::{t, t_with};
use crate::motion::Frames;
use crate::reader::{Direction, Mode, Stride, Which};
use colony_ui::effects_enabled;
use iced::Task;
use iced::time::{Duration, Instant};

/// A key held longer than this glides until it is let go. Before, it was a tap.
const HOLD: Duration = Duration::from_millis(250);
/// How fast, in heights of the window for each second: with the space bar, and
/// with an arrow. It is faster than tapping the same key.
const SCREEN_SPEED: f32 = 1.6;
const LINE_SPEED: f32 = 0.9;
/// The seconds that a screen takes when it scrolls by itself, and the limits.
pub const PACE: f32 = 8.0;
const PACES: (f32, f32) = (1.5, 60.0);
/// How much a notch of the wheel changes it.
const PACE_STEP: f32 = 1.15;

pub enum Running {
    Held(Held),
    /// By itself.
    Steady(Frames),
}

pub struct Held {
    forward: bool,
    speed: f32,
    since: Instant,
    frames: Frames,
    /// What a tap does.
    tap: Tap,
    /// How much of it is done already, in logical pixels.
    covered: f32,
}

enum Tap {
    /// Goes on to the end of a step, where the next drawing starts.
    Step(Stride),
    /// Moves this far.
    Line(f32),
}

impl Tap {
    fn distance(&self) -> f32 {
        match self {
            Self::Step(stride) => stride.distance,
            Self::Line(distance) => *distance,
        }
    }
}

impl Held {
    /// The part of the movement in this frame.
    fn part(&mut self, height: f32, now: Instant) -> f32 {
        let seconds = self.frames.next(now);
        let sign = if self.forward { 1.0 } else { -1.0 };
        let mut part = sign * self.speed * height * seconds;
        if self.is_tap(now)
            && let Tap::Step(stride) = &self.tap
        {
            // Not past the end of the step, or letting go would come back.
            let left = stride.distance - self.covered;
            part = if left.abs() < part.abs() { left } else { part };
        }
        self.covered += part;
        part
    }

    fn is_tap(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < HOLD
    }
}

impl Reader {
    /// A key that moves goes down. In a strip, it moves until it goes up.
    pub fn press_key(&mut self, action: Action, desk: &Desk<'_>) -> Task<Message> {
        if action != Action::Loupe(true) {
            self.end_loupe();
        }
        if self.is_steady() {
            match action {
                Action::Line(faster) => return self.change_pace(faster, desk),
                Action::Step(_) => return self.pause(desk),
                Action::Steady => {}
                _ => self.stop_running(),
            }
        }
        let left_to_right = match self.reading() {
            Some(reading) if reading.mode() == Mode::Strip && effects_enabled() => {
                reading.direction() == Direction::LeftToRight
            }
            _ => return self.act(action, desk),
        };
        match action {
            Action::Step(forward) => self.hold(forward, true, desk),
            Action::TurnLeft => self.hold(!left_to_right, true, desk),
            Action::TurnRight => self.hold(left_to_right, true, desk),
            Action::Line(down) => self.hold(down, false, desk),
            action => self.act(action, desk),
        }
    }

    fn hold(&mut self, forward: bool, is_step: bool, desk: &Desk<'_>) -> Task<Message> {
        let settled = self.settle(desk);
        let height = self.size.height;
        let Stage::Open(open) = &mut self.stage else {
            return settled;
        };
        let is_last = open.chapters.get(Which::After).is_none();
        if is_step && forward && open.chapters.current().is_at_end() && is_last {
            return Task::batch([settled, self.at_edge(true, desk)]);
        }
        let sign = if forward { 1.0 } else { -1.0 };
        let (tap, speed) = if is_step {
            let stride = open.chapters.stride(forward);
            (Tap::Step(stride), SCREEN_SPEED)
        } else {
            (Tap::Line(sign * height * super::ARROW), LINE_SPEED)
        };
        self.running = Some(Running::Held(Held {
            forward,
            speed,
            since: desk.now,
            frames: Frames::default(),
            tap,
            covered: 0.0,
        }));
        settled
    }

    /// The key goes up: the movement stops there, or ends the step of a tap.
    pub fn release_key(&mut self, desk: &Desk<'_>) -> Task<Message> {
        let held = match self.running.take() {
            Some(Running::Held(held)) => held,
            other => {
                self.running = other;
                return Task::none();
            }
        };
        if !held.is_tap(desk.now) {
            return Task::none();
        }
        let left = held.tap.distance() - held.covered;
        let task = if left * held.tap.distance() > 0.0 {
            self.glide(left, desk)
        } else {
            Task::none()
        };
        if let Tap::Step(stride) = held.tap {
            self.land_at(stride, desk);
        }
        task
    }

    /// The window lost the keyboard, or something else takes over.
    pub fn stop_running(&mut self) {
        self.running = None;
        self.awake = None;
    }

    /// Whether a key moves the strip until it is let go.
    pub fn is_held(&self) -> bool {
        matches!(self.running, Some(Running::Held(_)))
    }

    pub fn is_steady(&self) -> bool {
        matches!(self.running, Some(Running::Steady(_)))
    }

    pub(super) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The movement of this frame.
    pub(super) fn run(&mut self, desk: &Desk<'_>) -> Task<Message> {
        let height = self.size.height;
        let distance = match &mut self.running {
            None => return Task::none(),
            Some(Running::Held(held)) => held.part(height, desk.now),
            Some(Running::Steady(frames)) => {
                let seconds = frames.next(desk.now);
                if self.has_to_wait() {
                    return Task::none();
                }
                height / self.pace * seconds
            }
        };
        if distance == 0.0 {
            return Task::none();
        }
        let place = |reader: &Self| {
            let position = reader.reading().map(crate::reader::Reading::position);
            (position, reader.novel_scroll())
        };
        let before = place(self);
        let task = self.scroll(distance, desk);
        let has_moved = place(self) != before;
        if !has_moved && !self.is_next_coming() {
            self.stop_running();
        }
        task
    }

    /// The scroll by itself does not go over what is not there yet.
    fn has_to_wait(&self) -> bool {
        !self.is_text() && !matches!(&self.stage, Stage::Open(open) if !open.is_waiting())
    }

    fn is_next_coming(&self) -> bool {
        matches!(&self.stage, Stage::Open(open) if matches!(open.after, Neighbour::Opening { .. }))
    }

    // By itself.

    pub(super) fn toggle_steady(&mut self, desk: &Desk<'_>) -> Task<Message> {
        if self.is_steady() {
            return self.pause(desk);
        }
        let has_pages = self
            .reading()
            .is_none_or(|reading| reading.mode() == Mode::Page);
        if has_pages && !self.is_text() {
            self.say(t("steady_strip_only").to_string(), None, desk.now);
            return Task::none();
        }
        let settled = self.settle(desk);
        self.offer = None;
        self.panel = None;
        self.controls_held = false;
        self.controls.turn(false, desk.now);
        self.running = Some(Running::Steady(Frames::default()));
        self.say_pace(desk.now);
        let awake = Task::perform(awake::stay_awake(), |awake| {
            Message::Awake(awake.map(std::sync::Arc::new))
        });
        Task::batch([settled, awake])
    }

    /// The answer of the desktop to the request to keep the screen on.
    pub(super) fn set_awake(&mut self, awake: Option<std::sync::Arc<awake::Awake>>, now: Instant) {
        if !self.is_steady() {
            return;
        }
        if awake.is_none() && !std::mem::replace(&mut self.knows_screen, true) {
            self.say(t("steady_screen").to_string(), None, now);
        }
        self.awake = awake;
    }

    pub(super) fn pause(&mut self, desk: &Desk<'_>) -> Task<Message> {
        self.stop_running();
        self.save(desk);
        self.say(t("steady_paused").to_string(), None, desk.now);
        Task::none()
    }

    /// A notch faster, or slower.
    pub(super) fn change_pace(&mut self, faster: bool, desk: &Desk<'_>) -> Task<Message> {
        let step = if faster { 1.0 / PACE_STEP } else { PACE_STEP };
        self.set_pace(self.pace * step);
        self.say_pace(desk.now);
        Task::none()
    }

    /// The seconds for a screen, kept from one session to the next.
    pub fn pace(&self) -> f32 {
        self.pace
    }

    pub fn set_pace(&mut self, pace: f32) {
        self.pace = if pace.is_finite() {
            pace.clamp(PACES.0, PACES.1)
        } else {
            PACE
        };
    }

    fn say_pace(&mut self, now: Instant) {
        let digits = usize::from(self.pace < 10.0);
        let seconds = format!("{:.digits$}", self.pace);
        let mut seconds = seconds.strip_suffix(".0").unwrap_or(&seconds).to_string();
        if colony_ui::i18n::locale() == colony_ui::i18n::Locale::Fr {
            seconds = seconds.replace('.', ",");
        }
        let words = t_with("steady_pace", &[("seconds", &seconds)]);
        self.say_briefly(words, now);
    }
}
