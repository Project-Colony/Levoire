//! Moving in the book, with the keys and with the pointer.

use super::history::Spot;
use super::{Action, Desk, Drag, Loupe, Message, Panel, Reader, Stage, open_file, thread};
use crate::i18n::t;
use crate::library::{Book, Place};
use crate::reader::{Crossed, Mode, Position, Reading, Step, Stride, Which};
use iced::mouse::ScrollDelta;
use iced::time::{Duration, Instant};
use iced::{Point, Task};

/// A pointer at rest hides after this.
const POINTER_STAYS: Duration = Duration::from_secs(2);
/// A notch of the wheel.
pub(super) const NOTCH: f32 = 110.0;
/// Turning the wheel on at the end of a page turns the page, but only after a
/// short stop.
const BEFORE_TURN: Duration = Duration::from_millis(220);
/// A jump longer than this, in screens, says how to come back.
const FAR: f64 = 10.0;
/// How much a look at a detail enlarges the page, and what the wheel makes of
/// it.
const LOUPE: f64 = 2.0;
const LOUPES: (f64, f64) = (1.25, 5.0);
const LOUPE_STEP: f64 = 1.2;

impl Reader {
    pub(super) fn scroll(&mut self, distance: f32, desk: &Desk<'_>) -> Task<Message> {
        if self.is_text() {
            return self.scroll_novel(distance, desk);
        }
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
        self.see_whether_it_is_read_here();
        self.read_on();
        if moved {
            self.offer = None;
            self.beyond = None;
        }
        self.touch(desk.now);
        Task::batch([
            self.open_neighbours(desk.library),
            self.load(),
            self.propose(),
        ])
    }

    pub(super) fn glide(&mut self, distance: f32, desk: &Desk<'_>) -> Task<Message> {
        // Another movement ends elsewhere than the last one.
        self.landing = None;
        self.land_novel();
        let now = self.glide.push(distance);
        if now == 0.0 {
            return Task::none();
        }
        self.scroll(now, desk)
    }

    /// Ends the last movement at once: the next one starts at its end.
    pub(super) fn settle(&mut self, desk: &Desk<'_>) -> Task<Message> {
        let left = self.glide.finish();
        let landing = self.landing.take();
        let task = if left == 0.0 {
            Task::none()
        } else {
            self.scroll(left, desk)
        };
        self.landing = landing;
        self.land(desk);
        task
    }

    /// The glide that was just started is a step, and ends exactly there.
    pub(super) fn land_at(&mut self, stride: Stride, desk: &Desk<'_>) {
        self.landing = stride.to;
        self.cut = stride.cut.map(|line| (line, desk.now));
        if !self.glide.is_moving() {
            self.land(desk);
        }
    }

    /// At the end of a step, puts it to the pixel where it had to stop: the
    /// frames add up to a little more or less.
    pub(super) fn land(&mut self, desk: &Desk<'_>) {
        self.land_novel();
        let (Some(stop), Stage::Open(open)) = (self.landing.take(), &mut self.stage) else {
            return;
        };
        if let Some(crossed) = open.chapters.return_to(stop).1 {
            self.crossed(crossed, desk);
        }
    }

    pub(super) fn step(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Message> {
        let settled = self.settle(desk);
        let Stage::Open(open) = &mut self.stage else {
            return settled;
        };
        let reading = open.chapters.current();
        let task = if reading.mode() == Mode::Strip {
            let is_last = open.chapters.get(Which::After).is_none();
            if forward && reading.is_at_end() && is_last {
                self.at_edge(true, desk)
            } else {
                let stride = open.chapters.stride(forward);
                let task = self.glide(stride.distance, desk);
                self.land_at(stride, desk);
                task
            }
        } else {
            let (step, crossed) = open.chapters.step(forward);
            self.after_step(step, crossed, desk)
        };
        Task::batch([settled, task])
    }

    /// The next page, or the one before.
    pub(super) fn turn(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Message> {
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let _ = self.glide.finish();
        let (step, crossed) = open.chapters.turn(forward);
        self.after_step(step, crossed, desk)
    }

    pub(super) fn after_step(
        &mut self,
        step: Step,
        crossed: Option<Crossed>,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        match step {
            Step::Moved => {
                let is_past_end = matches!(&self.stage, Stage::Open(open)
                    if open.chapters.is_past_end());
                let task = self.after_move(true, crossed, desk);
                if is_past_end && crossed.is_none() {
                    self.settle_here();
                    // The end of the book is a moment to keep.
                    self.word = None;
                    self.save(desk);
                }
                task
            }
            Step::End => self.at_edge(true, desk),
            Step::Start => self.at_edge(false, desk),
        }
    }

    /// Offers the chapter on this side, and opens it the second time.
    pub(super) fn at_edge(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Message> {
        if self.offered() == Some(forward) {
            return self.open_chapter(forward, desk);
        }
        if forward {
            // The end can be reached by a jump: going on from there is reading.
            if let Stage::Open(open) = &mut self.stage {
                open.chapters.go_on();
            }
            self.beyond = None;
            self.settle_here();
            self.touch(desk.now);
            self.save(desk);
        }
        // At the start, there is something to say only when a chapter is there.
        let is_there = self
            .next_to(self.book.id, desk.library, forward)
            .book
            .is_some();
        self.offer = (forward || is_there).then_some(forward);
        self.word = None;
        Task::none()
    }

    pub(super) fn open_chapter(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Message> {
        let Some(book) = self.next_to(self.book.id, desk.library, forward).book else {
            if self.offered().is_none() {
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
        if self.offered().is_none()
            && let Some(here) = self.here()
        {
            self.history.leave(here);
        }
        // Turning a page back into a chapter shows its end.
        let by_the_end = self.offer == Some(false);
        let at = by_the_end.then(|| Place {
            position: Position {
                page: book.pages.unwrap_or(1).saturating_sub(1),
                offset: 1.0,
            },
            ..Place::default()
        });
        let task = self.open_other(book.clone(), at, desk.now);
        if let Stage::Opening { is_by_the_end, .. } = &mut self.stage {
            *is_by_the_end = by_the_end;
        }
        task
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
        self.stop_running();
        self.landing = None;
        self.cut = None;
        self.loupe = None;
        self.proposal = None;
        self.offer = None;
        self.panel = None;
        self.bookmarks.clear();
        self.noting = false;
        self.moved = None;
        self.beyond = None;
        self.guess = None;
        self.find = None;
        self.link = None;
        self.peek = None;
        self.is_new = book.progress.opened.is_none();
        let (task, file) = open_file(&book, self.choice.mode, &self.password, Message::Opened);
        self.stage = Stage::Opening {
            since: now,
            at: at.unwrap_or_else(|| book.progress.start()),
            is_by_the_end: false,
            left: None,
            _file: file,
        };
        self.book = book;
        self.touch(now);
        task
    }

    /// Where the reader is, to come back to.
    pub(super) fn here(&self) -> Option<Spot> {
        if let Some(place) = self.novel_spot().and_then(|spot| self.novel_place(spot)) {
            return Some(Spot {
                book: self.book.id,
                place,
            });
        }
        let Stage::Open(open) = &self.stage else {
            return None;
        };
        Some(Spot {
            book: open.current.book.id,
            place: open.current.place(open.chapters.current().position()),
        })
    }

    pub(super) fn jump(&mut self, position: Position, desk: &Desk<'_>) -> Task<Message> {
        if let Some(spot) = self.spot_of(position) {
            return self.jump_novel(spot, desk);
        }
        self.end_loupe();
        self.look_elsewhere();
        self.read_from_here();
        let _ = self.glide.finish();
        self.landing = None;
        self.stop_running();
        let here = self.here();
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let before = open.chapters.current().screens_read();
        let page = open.chapters.current().current_pages().0;
        open.chapters.go_to(position);
        let far = (open.chapters.current().screens_read() - before).abs() > FAR;
        self.look_from_here();
        let has_moved = self.here() != here;
        if let Some(here) = here.filter(|_| has_moved) {
            self.history.leave(here);
        }
        if far {
            self.say_place_left(page, desk.now);
        }
        self.after_move(true, None, desk)
    }

    /// Back to the place left by the last jump, or forward again.
    pub(super) fn return_to(&mut self, back: bool, desk: &Desk<'_>) -> Task<Message> {
        self.word = None;
        let _ = self.glide.finish();
        self.landing = None;
        self.stop_running();
        let Some(here) = self.here() else {
            return Task::none();
        };
        let book = here.book;
        let Some(spot) = self.history.go(back, here) else {
            return Task::none();
        };
        if spot.book == book
            && let Some(spot) = self.spot_of(spot.place.position)
        {
            return self.return_novel(spot, back, desk);
        }
        if spot.book == book {
            self.look_elsewhere();
            self.read_from_here();
            if let Stage::Open(open) = &mut self.stage {
                open.chapters.go_to(spot.place.position);
            }
            self.look_from_here();
            return self.after_move(true, None, desk);
        }
        let Some((series, index)) = desk.library.find(spot.book) else {
            return Task::none();
        };
        let book = series.books[index].clone();
        self.save(desk);
        self.open_other(book, Some(spot.place), desk.now)
    }

    // A look at a detail.

    /// Enlarges what is under the pointer while a key is held.
    pub(super) fn set_loupe(&mut self, on: bool, desk: &Desk<'_>) -> Task<Message> {
        if !on {
            self.end_loupe();
            return self.load();
        }
        if self.loupe.is_some() {
            return Task::none();
        }
        let settled = self.settle(desk);
        self.stop_running();
        let is_there = matches!(&self.stage, Stage::Open(open) if !open.chapters.is_past_end());
        if is_there {
            self.look(LOUPE);
        }
        Task::batch([settled, self.load()])
    }

    /// The place read stays the one from before.
    pub(super) fn end_loupe(&mut self) {
        if let (Some(loupe), Stage::Open(open)) = (self.loupe.take(), &mut self.stage) {
            open.chapters.end_magnify(loupe.stop);
        }
    }

    /// Enlarges so many times about the pointer, from the usual view.
    fn look(&mut self, times: f64) {
        self.end_loupe();
        let view = self.view_size();
        let at = self
            .pointer
            .map_or((view.width / 2.0, view.height / 2.0), |at| {
                (at.x - self.inset, at.y)
            });
        if let Stage::Open(open) = &mut self.stage {
            let stop = open.chapters.magnify(times, at);
            self.loupe = Some(Loupe { stop, times });
        }
    }

    /// The pointer moved, or the wheel turned, with the key held.
    pub(super) fn follow_loupe(&mut self, notches: f32) -> Task<Message> {
        if let Some(loupe) = &self.loupe {
            let times = loupe.times * LOUPE_STEP.powf(f64::from(notches));
            self.look(times.clamp(LOUPES.0, LOUPES.1));
        }
        self.load()
    }

    // The pointer.

    /// Whether the pointer is where the controls come from. The line that shows
    /// the progress has its own place and brings nothing else.
    pub(super) fn is_near_edge(&self) -> bool {
        self.pointer.is_some_and(|at| {
            let is_at_edge = at.y < 76.0 || at.y > self.size.height - 96.0;
            is_at_edge && !thread::is_over(self, at)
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
        // The page is dragged, and a click lands, at the usual size.
        self.end_loupe();
        if self.is_steady() {
            return self.pause(desk);
        }
        let share = thread::share(self, at);
        let mut task = Task::none();
        // The line is the one of the chapter in the middle of the window.
        if share.is_some()
            && let Stage::Open(open) = &self.stage
            && open.chapters.in_the_middle() == Which::After
        {
            task = self.scroll(open.chapters.distance_to_next(), desk);
        }
        self.drag = Some(match share {
            Some(share) => Drag::Thread {
                share,
                from: at,
                moved: false,
            },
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
            Some(Drag::Thread { from, moved, .. }) => {
                let (from, moved) = (*from, *moved || from.distance(at) > 3.0);
                self.drag = Some(Drag::Thread {
                    share: thread::share_along(self, at),
                    from,
                    moved,
                });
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
                    open.chapters.pan_by(-by.x);
                }
                let _ = self.glide.finish();
                self.landing = None;
                self.scroll(-by.y, desk)
            }
            None => Task::none(),
        }
    }

    pub(super) fn release(&mut self, desk: &Desk<'_>) -> Task<Message> {
        match self.drag.take() {
            Some(Drag::Thread { share, moved, .. }) => {
                self.thread_moved(desk.now);
                let mark = thread::mark_near(self, share).filter(|_| !moved);
                let mark = mark.or_else(|| super::novel::mark_near(self, share).filter(|_| !moved));
                if let Some(spot) = self.spot_at_share(share).filter(|_| mark.is_none()) {
                    return self.jump_novel(spot, desk);
                }
                let place = self.reading().map(|reading| reading.at_share(share));
                match mark.or(place) {
                    Some(position) => self.jump(position, desk),
                    None => Task::none(),
                }
            }
            Some(Drag::Page {
                from, moved: false, ..
            }) => self.click(from, desk),
            _ => Task::none(),
        }
    }

    /// The line widens when the pointer is on it, and while it is dragged.
    pub(super) fn thread_moved(&mut self, now: Instant) {
        let is_dragged = matches!(self.drag, Some(Drag::Thread { .. }));
        // A search is made while looking at what it finds.
        let is_free = self.drag.is_none()
            && self
                .panel
                .as_ref()
                .is_none_or(|panel| *panel == Panel::Find);
        let is_over = self.pointer.is_some_and(|at| thread::is_over(self, at));
        self.wide.turn(is_dragged || (is_free && is_over), now);
    }

    /// The skipped page whose line is there.
    fn skipped_at(&self, at: Point) -> Option<(Which, usize)> {
        let lines = super::draw::skipped_lines(self);
        let mut lines = lines.into_iter();
        let (_, which, page) = lines.find(|(bounds, ..)| bounds.expand(6.0).contains(at))?;
        Some((which, page))
    }

    /// The sides of a page turn it. The middle shows or hides the controls.
    pub(super) fn click(&mut self, at: Point, desk: &Desk<'_>) -> Task<Message> {
        if self.panel.take().is_some() || self.leave_contents() {
            return Task::none();
        }
        if let Some(link) = self.link_under(at) {
            return self.follow(link, desk);
        }
        if let Some(link) = self.page_link_under(at) {
            return self.follow_link(link, desk);
        }
        if let Some((which, page)) = self.skipped_at(at) {
            return self.reveal(which, page);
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
        if self.loupe.is_some() {
            return self.follow_loupe(y / NOTCH);
        }
        if self.is_held() {
            // One thing moves the page at a time.
            self.stop_running();
        }
        if self.is_steady() {
            return if y == 0.0 {
                Task::none()
            } else {
                // Down goes on, faster.
                self.change_pace(y < 0.0, desk)
            };
        }
        if self.is_text() {
            return self.wheel_novel(delta, rested, desk);
        }
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        if x != 0.0 {
            open.chapters.pan_by(-x);
        }
        if open.chapters.current().mode() == Mode::Page {
            let mut tried: Reading = open.chapters.current().clone();
            let is_past_end = open.chapters.is_past_end();
            let is_stuck = is_past_end || !tried.scroll_by(-y);
            if y != 0.0 && !self.glide.is_moving() && is_stuck {
                // The edge of the page. The wheel turns it, but not when it
                // only meant to reach this edge.
                if !rested {
                    return Task::none();
                }
                return self.turn(y < 0.0, desk);
            }
        }
        if by_notches {
            return self.glide(-y, desk);
        }
        // A touchpad says itself how far each movement goes, and it is the only
        // one to move the page then.
        let _ = self.glide.finish();
        self.landing = None;
        self.scroll(-y, desk)
    }
}
