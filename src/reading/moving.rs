//! Moving in the book, with the keys and with the pointer.

use super::draw;
use super::{Action, Desk, Drag, Message, Reader, Stage, open_file};
use crate::i18n::t;
use crate::library::Book;
use crate::library::Place;
use crate::reader::{Crossed, Mode, Position, Step, Which};
use iced::mouse::ScrollDelta;
use iced::time::{Duration, Instant};
use iced::{Point, Task};

/// A pointer at rest hides after this.
const POINTER_STAYS: Duration = Duration::from_secs(2);
/// A notch of the wheel.
const NOTCH: f32 = 110.0;
/// Turning the wheel on at the end of a page turns the page, but only after a
/// short stop.
const BEFORE_TURN: Duration = Duration::from_millis(220);

impl Reader {
    pub(super) fn scroll(&mut self, distance: f32, desk: &Desk<'_>) -> Task<Message> {
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let (moved, crossed) = open.chapters.scroll_by(distance);
        if !moved {
            // The end: nothing more to wait for.
            let _ = self.glide.finish();
        }
        self.after_move(moved, crossed, desk)
    }

    pub(super) fn after_move(
        &mut self,
        moved: bool,
        crossed: Option<Crossed>,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        if let Some(crossed) = crossed {
            self.crossed(crossed, desk);
        }
        if moved {
            self.offer = None;
            self.beyond = None;
        }
        self.touch(desk.now);
        Task::batch([self.open_neighbours(desk.library), self.load()])
    }

    pub(super) fn glide(&mut self, distance: f32, desk: &Desk<'_>) -> Task<Message> {
        let now = self.glide.push(distance);
        if now == 0.0 {
            return Task::none();
        }
        self.scroll(now, desk)
    }

    pub(super) fn step(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Message> {
        // The rest of the last movement first: this step starts at its end.
        let left = self.glide.finish();
        let settle = if left == 0.0 {
            Task::none()
        } else {
            self.scroll(left, desk)
        };
        let Stage::Open(open) = &mut self.stage else {
            return settle;
        };
        let reading = open.chapters.current();
        let task = if reading.mode() == Mode::Strip {
            let is_at_end =
                forward && reading.is_at_end() && open.chapters.get(Which::After).is_none();
            let distance = open.chapters.step_distance(forward);
            if is_at_end {
                self.at_edge(true, desk)
            } else {
                self.glide(distance, desk)
            }
        } else {
            let step = if forward {
                open.chapters.advance().0
            } else {
                open.chapters.back().0
            };
            self.after_step(step, desk)
        };
        Task::batch([settle, task])
    }

    pub(super) fn after_step(&mut self, step: Step, desk: &Desk<'_>) -> Task<Message> {
        match step {
            Step::Moved => self.after_move(true, None, desk),
            Step::End => self.at_edge(true, desk),
            Step::Start => self.at_edge(false, desk),
        }
    }

    /// Offers the chapter on this side, and opens it the second time.
    pub(super) fn at_edge(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Message> {
        if self.offer == Some(forward) {
            return self.open_chapter(forward, desk);
        }
        if forward {
            // The end can be reached by a jump: going on from there is reading.
            if let Stage::Open(open) = &mut self.stage {
                open.chapters.current_mut().rest();
            }
            self.beyond = None;
            self.touch(desk.now);
            self.save(desk);
        }
        // At the start, there is something to say only when a chapter is there.
        let is_there = desk.library.around(self.book.id, forward).0.is_some();
        self.offer = (forward || is_there).then_some(forward);
        self.word = None;
        Task::none()
    }

    pub(super) fn open_chapter(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Message> {
        let Some(book) = desk.library.around(self.book.id, forward).0 else {
            if self.offer.is_none() {
                let word = if forward {
                    "reading_last_one"
                } else {
                    "reading_first_one"
                };
                self.say(t(word).to_string(), None, desk.now);
            }
            return Task::none();
        };
        self.save(desk);
        // Turning a page back into a chapter shows its end, where the reading
        // stopped.
        let at = (self.offer == Some(false)).then(|| Place {
            position: Position {
                page: book.pages.unwrap_or(1).saturating_sub(1),
                offset: 0.0,
            },
            ..Place::default()
        });
        self.open_other(book.clone(), at, desk.now)
    }

    /// Shows another book in the same place of the window: where the reader left
    /// it, or `at` another place.
    pub(super) fn open_other(
        &mut self,
        book: Book,
        at: Option<Place>,
        now: Instant,
    ) -> Task<Message> {
        let _ = self.glide.finish();
        self.offer = None;
        self.panel = None;
        self.bookmarks.clear();
        self.noting = false;
        self.moved = None;
        self.beyond = None;
        self.guess = None;
        self.is_new = book.progress.opened.is_none();
        let (task, file) = open_file(&book, self.choice.mode, Message::Opened);
        self.stage = Stage::Opening {
            since: now,
            at: at.unwrap_or_else(|| book.progress.start()),
            left: None,
            _file: file,
        };
        self.book = book;
        self.touch(now);
        task
    }

    pub(super) fn jump(&mut self, position: Position, desk: &Desk<'_>) -> Task<Message> {
        let _ = self.glide.finish();
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        open.chapters.current_mut().jump_to(position);
        self.after_move(true, None, desk)
    }

    // The pointer.

    /// Whether the pointer is where the controls come from.
    pub(super) fn is_near_edge(&self) -> bool {
        self.pointer.is_some_and(|at| {
            at.y < 76.0 || at.y > self.size.height - 96.0 || at.x > self.size.width - 64.0
        })
    }

    pub(super) fn can_hide_pointer(&self) -> bool {
        self.is_whole() && self.panel.is_none() && !self.controls.is_there()
    }

    /// Whether the pointer hides, to leave the page alone.
    pub(super) fn is_pointer_hidden(&self, now: Instant) -> bool {
        self.can_hide_pointer() && now.saturating_duration_since(self.pointer_moved) > POINTER_STAYS
    }

    pub(super) fn press(&mut self, at: Point, desk: &Desk<'_>) -> Task<Message> {
        self.pointer_moved = desk.now;
        let share = draw::thread_share(self, at);
        let mut task = Task::none();
        // The line is the one of the chapter in the middle of the window.
        if share.is_some()
            && let Stage::Open(open) = &self.stage
            && open.chapters.in_the_middle() == Which::After
        {
            task = self.scroll(open.chapters.distance_to_next(), desk);
        }
        self.drag = Some(match share {
            Some(share) => Drag::Thread(share),
            None => Drag::Page {
                from: at,
                last: at,
                moved: false,
            },
        });
        task
    }

    pub(super) fn drag_to(&mut self, at: Point, desk: &Desk<'_>) -> Task<Message> {
        match &mut self.drag {
            Some(Drag::Thread(_)) => {
                let share = draw::share_along(self, at);
                self.drag = Some(Drag::Thread(share));
                Task::none()
            }
            Some(Drag::Page { from, last, moved }) => {
                *moved |= from.distance(at) > 6.0;
                if !*moved {
                    return Task::none();
                }
                let by = at - *last;
                *last = at;
                if let Stage::Open(open) = &mut self.stage {
                    open.chapters.current_mut().pan_by(-by.x);
                }
                self.scroll(-by.y, desk)
            }
            None => Task::none(),
        }
    }

    pub(super) fn release(&mut self, desk: &Desk<'_>) -> Task<Message> {
        match self.drag.take() {
            Some(Drag::Thread(share)) => match self.reading() {
                Some(reading) => {
                    let position = reading.at_share(share);
                    self.jump(position, desk)
                }
                None => Task::none(),
            },
            Some(Drag::Page {
                from, moved: false, ..
            }) => self.click(from, desk),
            _ => Task::none(),
        }
    }

    /// The sides of a page turn it. The middle shows or hides the controls.
    pub(super) fn click(&mut self, at: Point, desk: &Desk<'_>) -> Task<Message> {
        if self.panel.take().is_some() {
            return Task::none();
        }
        let side = at.x / self.size.width.max(1.0);
        let is_page = self
            .reading()
            .is_some_and(|reading| reading.mode() == Mode::Page);
        if is_page && side < 0.33 {
            return self.act(Action::TurnLeft, desk);
        }
        if is_page && side > 0.67 {
            return self.act(Action::TurnRight, desk);
        }
        let show = !self.controls.is_there();
        self.controls_held = show;
        self.controls_used = desk.now;
        self.controls.turn(show, desk.now);
        Task::none()
    }

    pub(super) fn wheel(&mut self, delta: ScrollDelta, desk: &Desk<'_>) -> Task<Message> {
        let rested = self
            .last_wheel
            .replace(desk.now)
            .is_none_or(|last| desk.now.saturating_duration_since(last) > BEFORE_TURN);
        let (x, y, by_notches) = match delta {
            ScrollDelta::Lines { x, y } => (x * NOTCH, y * NOTCH, true),
            ScrollDelta::Pixels { x, y } => (x, y, false),
        };
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let reading = open.chapters.current_mut();
        if x != 0.0 {
            reading.pan_by(-x);
        }
        if reading.mode() == Mode::Page {
            let mut tried = reading.clone();
            if y != 0.0 && !self.glide.is_moving() && !tried.scroll_by(-y) {
                // The edge of the page. The wheel turns it, but not when it
                // only meant to reach this edge.
                if !rested {
                    return Task::none();
                }
                let step = if y < 0.0 {
                    reading.next_page()
                } else {
                    reading.previous_page()
                };
                return self.after_step(step, desk);
            }
        }
        if by_notches {
            self.glide(-y, desk)
        } else {
            self.scroll(-y, desk)
        }
    }
}
