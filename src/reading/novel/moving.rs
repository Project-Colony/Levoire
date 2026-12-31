//! Moving in a novel: by a screen that starts with the first line not read yet,
//! line by line, and from one chapter to the next.

use super::Change;
use super::layout::{Layout, Row};
use super::{Goal, OpenNovel, TAIL};
use crate::epub::{Kind, Spot};
use crate::reading::{Action, Desk, Message as Outer, Reader, Zoom, moving::NOTCH};
use iced::Task;
use iced::mouse::ScrollDelta;

/// Less than this is a rounding.
const NEARLY: f32 = 0.6;

impl OpenNovel {
    /// Puts the window where it has to be in the chapter, once its lines are
    /// known. The place itself does not change, so a hundred changes of size end
    /// where they started.
    pub(super) fn settle(&mut self, page: f32) {
        let Some(layout) = self.layout().cloned() else {
            return;
        };
        match std::mem::replace(&mut self.goal, Goal::Top) {
            Goal::Top => {
                let row = layout.row_of(self.spot.block, self.spot.at);
                self.scroll = row.map_or(0.0, |row| {
                    row.top + self.within.min(row.bottom - row.top - 1.0)
                });
                self.scroll = self.scroll.max(0.0);
            }
            Goal::End => {
                // The end of the book shows with the words after it.
                let after = if self.is_last() { tail(&layout) } else { 0.0 };
                self.scroll = last_screen(&layout, page - after);
                self.note_place();
            }
            Goal::Show(spot) => {
                let top = layout
                    .row_of(spot.block, spot.at)
                    .map_or(0.0, |row| row.top);
                let most = furthest(&layout, page);
                self.scroll = (top - page * 0.3).clamp(0.0, most.max(0.0)).round();
                self.note_place();
            }
        }
    }

    /// The place is the first line that shows, at least in part.
    pub(super) fn note_place(&mut self) {
        let Some(layout) = self.layout() else {
            return;
        };
        let last = layout.blocks.len().checked_sub(1);
        let row = layout
            .row_after(self.scroll + NEARLY)
            .or_else(|| layout.row_of(last?, usize::MAX));
        if let Some(Row {
            block, start, top, ..
        }) = row
        {
            self.within = self.scroll - top;
            self.spot = Spot {
                chapter: self.spot.chapter,
                block,
                at: start,
            };
        }
    }

    /// Whether the last line shows whole.
    pub(super) fn is_at_end(&self, page: f32) -> bool {
        self.layout()
            .is_some_and(|layout| layout.height <= self.scroll + page + NEARLY)
    }

    /// How many screens are left in the chapter after this one.
    pub(super) fn screens_left(&self, page: f32) -> Option<usize> {
        let layout = self.layout()?;
        let left = layout.height - self.scroll - page;
        Some((left / page).ceil().max(0.0) as usize)
    }

    /// Goes to a place of the book, or to the end of a chapter.
    pub(super) fn go_to(&mut self, spot: Spot, goal: Goal, page: f32) {
        let spot = self.novel.seen(spot);
        if spot.chapter != self.spot.chapter {
            self.letters.clear();
            self.link = None;
        }
        self.spot = spot;
        self.goal = goal;
        self.within = 0.0;
        self.scroll = 0.0;
        self.steps.clear();
        self.landing = None;
        self.settle(page);
    }

    /// Where the next screen starts: at the first line that did not show whole. A
    /// title is not left alone at the foot of the window.
    fn next_screen(&self, layout: &Layout, page: f32) -> f32 {
        let end = self.scroll + page + NEARLY;
        let Some(next) = layout.row_after(end) else {
            return self.scroll;
        };
        let blocks = &self.novel.chapters[self.spot.chapter].blocks;
        let mut top = next.top;
        let mut block = next.block;
        while next.start == 0 && block > 0 && matches!(blocks[block - 1].kind, Kind::Heading(_)) {
            block -= 1;
            top = layout.blocks[block].top;
        }
        if top > self.scroll + page * 0.4 {
            top
        } else if next.top > self.scroll + 1.0 {
            next.top
        } else {
            // One line as high as the window.
            self.scroll + page
        }
    }
}

/// The most the wheel scrolls to: the end and the words after it.
fn furthest(layout: &Layout, page: f32) -> f32 {
    (layout.height + tail(layout) - page).max(0.0)
}

/// The room for the words after the end of a chapter.
fn tail(layout: &Layout) -> f32 {
    TAIL * layout.setting.size * layout.setting.line
}

/// The last screen of a chapter, for someone who comes back to it.
fn last_screen(layout: &Layout, page: f32) -> f32 {
    let top = layout.height - page;
    if top <= 0.0 {
        return 0.0;
    }
    layout.row_from(top).map_or(top, |row| row.top)
}

impl Reader {
    /// What an action does in a novel. `None` for the ones that are the same as in
    /// a comic.
    pub(in crate::reading) fn act_in_novel(
        &mut self,
        action: &Action,
        desk: &Desk<'_>,
    ) -> Option<Task<Outer>> {
        Some(match action {
            Action::Line(down) | Action::Step(down) if self.is_in_contents() => {
                self.move_in_contents(*down);
                Task::none()
            }
            Action::Step(forward) => self.step_novel(*forward, desk),
            Action::TurnLeft => self.step_novel(false, desk),
            Action::TurnRight => self.step_novel(true, desk),
            Action::Start => self.end_of_novel(false, desk),
            Action::End => self.end_of_novel(true, desk),
            // On the offer of another book, it is for this book.
            Action::Chapter(forward) if self.offered().is_none() => {
                self.turn_chapter(*forward, desk)
            }
            Action::Zoom(Zoom::In) => self.change_novel(Change::Larger, desk.now),
            Action::Zoom(Zoom::Out) => self.change_novel(Change::Smaller, desk.now),
            Action::Zoom(Zoom::Usual) => self.change_novel(Change::UsualSize, desk.now),
            Action::Novel(change) => self.change_novel(*change, desk.now),
            Action::GoTo(position) => {
                self.panel = None;
                let spot = self.spot_of(*position)?;
                self.jump_novel(spot, desk)
            }
            Action::GoToSpot(spot) => {
                self.panel = None;
                self.jump_novel(*spot, desk)
            }
            Action::Contents => {
                self.toggle_contents();
                Task::none()
            }
            Action::Follow => match self.chosen_entry() {
                Some(spot) => self.jump_novel(spot, desk),
                None => match self.link_in_focus() {
                    Some(link) => self.follow(link, desk),
                    None => Task::none(),
                },
            },
            Action::NextLink(forward) => {
                self.next_link(*forward, desk);
                Task::none()
            }
            Action::NextMatch(forward) => self.next_match(*forward, desk),
            // They are about pages.
            Action::SetMode(_)
            | Action::ToggleMode
            | Action::SetFit(_)
            | Action::ToggleFit
            | Action::SetDirection(_)
            | Action::ToggleDirection
            | Action::TogglePairs
            | Action::ShiftPairs
            | Action::ToggleMargins
            | Action::Loupe(_)
            | Action::UseAsCover => Task::none(),
            _ => return None,
        })
    }

    /// Leaves the contents, the link in focus or the search, one at a time.
    pub(in crate::reading) fn leave_novel(&mut self) -> bool {
        if self.leave_contents() {
            return true;
        }
        let link = self.novel_mut().and_then(|open| open.link.take());
        link.is_some() || self.end_find()
    }

    /// The movement of a frame. False at the end of the chapter.
    pub(in crate::reading) fn scroll_novel(
        &mut self,
        distance: f32,
        desk: &Desk<'_>,
    ) -> Task<Outer> {
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let Some(layout) = open.layout().cloned() else {
            return Task::none();
        };
        let before = open.scroll;
        // A step can end with an empty foot, as the last page of a chapter does.
        let most = if open.landing.is_some() {
            f32::MAX
        } else {
            open.steps.clear();
            furthest(&layout, page).max(before)
        };
        open.scroll = (before + distance).clamp(0.0, most);
        open.has_moved = true;
        open.read_on((open.scroll - before) / page);
        if open.scroll == before {
            let _ = self.glide.finish();
            return Task::none();
        }
        self.after_novel_move(desk)
    }

    fn after_novel_move(&mut self, desk: &Desk<'_>) -> Task<Outer> {
        if let Some(open) = self.novel_mut() {
            open.note_place();
        }
        self.offer = None;
        self.see_the_end(desk);
        self.touch(desk.now);
        self.load_novel()
    }

    /// The book is read once its last line was on the screen, unless the reader
    /// only jumped there.
    pub(super) fn see_the_end(&mut self, _desk: &Desk<'_>) {
        let page = self.page_height();
        let is_whole = self.is_whole();
        if let Some(open) = self.novel_mut() {
            // A place at the last screen, once opened again, is not the end read.
            let is_reached = open.has_moved || open.spot == open.novel.start();
            let is_over = is_reached && open.is_last() && open.is_at_end(page);
            open.is_read |= is_whole && is_over && open.look.is_none();
        }
    }

    /// Ends a movement exactly on its line.
    pub(in crate::reading) fn land_novel(&mut self) {
        if let Some(open) = self.novel_mut()
            && let Some(landing) = open.landing.take()
        {
            open.scroll = landing;
            open.note_place();
        }
    }

    fn glide_to(&mut self, top: f32, desk: &Desk<'_>) -> Task<Outer> {
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        open.landing = Some(top);
        let distance = top - open.scroll;
        let now = self.glide.push(distance);
        if now == 0.0 {
            return Task::none();
        }
        let task = self.scroll_novel(now, desk);
        self.land_novel();
        task
    }

    pub(in crate::reading) fn step_novel(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Outer> {
        let _ = self.glide.finish();
        self.land_novel();
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let Some(layout) = open.layout().cloned() else {
            return Task::none();
        };
        if forward {
            if open.is_at_end(page) {
                return self.cross(true, desk);
            }
            let next = open.next_screen(&layout, page);
            let here = open.scroll;
            open.steps.push(here);
            // A picture that did not fit makes a short step. It is a screen too.
            open.read_on(1.0 - (next - here) / page);
            return self.glide_to(next, desk);
        }
        let top = match open.steps.pop() {
            Some(top) => {
                open.read_on((open.scroll - top) / page - 1.0);
                top
            }
            None if open.scroll <= NEARLY => return self.cross(false, desk),
            None => {
                let wanted = open.scroll - page;
                let row = layout.row_from(wanted.max(0.0));
                // At least one line, whatever the lines are.
                let top = row.map_or(0.0, |row| row.top).min(open.scroll - 1.0);
                if wanted <= 0.0 { 0.0 } else { top.max(0.0) }
            }
        };
        self.glide_to(top, desk)
    }

    /// Into the next chapter by its start, or the one before by its end. Past the
    /// ends of the book, another one is offered.
    fn cross(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Outer> {
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let Some(chapter) = open.novel.next_to(open.spot.chapter, forward) else {
            if !forward {
                return self.at_edge(false, desk);
            }
            // Going on from the end is reading it, even after a jump.
            open.is_read = true;
            open.look = None;
            // The offer of another book takes the room under the last line.
            if let Some(layout) = open.layout().cloned() {
                open.scroll = open.scroll.max(furthest(&layout, page));
                open.note_place();
            }
            let task = self.at_edge(true, desk);
            return Task::batch([task, self.load_novel()]);
        };
        let spot = Spot {
            chapter,
            ..Spot::default()
        };
        let goal = if forward { Goal::Top } else { Goal::End };
        if forward {
            open.read_on(1.0);
        }
        open.has_moved = true;
        open.go_to(spot, goal, page);
        let task = self.after_novel_move(desk);
        Task::batch([task, self.arrange_novel()])
    }

    /// Goes to a place, and keeps the way back.
    pub(in crate::reading) fn jump_novel(&mut self, spot: Spot, desk: &Desk<'_>) -> Task<Outer> {
        self.leave_for(spot, Goal::Top, desk)
    }

    /// Shows a place with what is before it.
    pub(super) fn show_novel(&mut self, spot: Spot, desk: &Desk<'_>) -> Task<Outer> {
        let page = self.page_height();
        let is_in_sight = self.novel().is_some_and(|open| {
            let layout = open.layout().filter(|_| spot.chapter == open.spot.chapter);
            let row = layout.and_then(|layout| layout.row_of(spot.block, spot.at));
            row.is_some_and(|row| row.top >= open.scroll && row.bottom <= open.scroll + page)
        });
        if is_in_sight {
            return Task::none();
        }
        self.look_away();
        self.go_to_novel(spot, Goal::Show(spot), desk)
    }

    fn leave_for(&mut self, spot: Spot, goal: Goal, desk: &Desk<'_>) -> Task<Outer> {
        let here = self.here();
        self.look_away();
        let task = self.go_to_novel(spot, goal, desk);
        if let Some(here) = here.filter(|here| Some(here) != self.here().as_ref()) {
            self.history.leave(here);
        }
        task
    }

    /// Back to a place that was left, or forward again.
    pub(in crate::reading) fn return_novel(
        &mut self,
        spot: Spot,
        back: bool,
        desk: &Desk<'_>,
    ) -> Task<Outer> {
        // The reading was there, and goes on there, unless another place is kept.
        let is_looking = self.novel().is_some_and(|open| open.look.is_some());
        if is_looking || !back {
            self.look_away();
        }
        self.go_to_novel(spot, Goal::Top, desk)
    }

    fn look_away(&mut self) {
        let page = self.page_height();
        if let Some(open) = self.novel_mut() {
            open.look_away(page);
        }
    }

    fn go_to_novel(&mut self, spot: Spot, goal: Goal, desk: &Desk<'_>) -> Task<Outer> {
        let _ = self.glide.finish();
        self.stop_running();
        let page = self.page_height();
        if let Some(open) = self.novel_mut() {
            open.cursor = None;
            open.go_to(spot, goal, page);
            open.end_look_at_home();
            open.has_moved = false;
        }
        let task = self.after_novel_move(desk);
        Task::batch([task, self.arrange_novel()])
    }

    /// The next line of the contents, or the one before. Without contents, the
    /// next file is the next chapter.
    pub(in crate::reading) fn turn_chapter(
        &mut self,
        forward: bool,
        desk: &Desk<'_>,
    ) -> Task<Outer> {
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let mut spots: Vec<Spot> = open.novel.contents.iter().map(|entry| entry.spot).collect();
        if spots.is_empty() {
            let chapters = 0..open.novel.chapters.len();
            let chapters = chapters.filter(|chapter| open.novel.is_in_order(*chapter));
            spots.extend(chapters.map(|chapter| Spot {
                chapter,
                ..Spot::default()
            }));
        }
        spots.sort_unstable();
        // Someone in a chapter goes back to its start first.
        let to = if forward {
            spots.into_iter().find(|spot| *spot > open.spot)
        } else {
            spots.into_iter().rfind(|spot| *spot < open.spot)
        };
        match to {
            Some(spot) => self.jump_novel(spot, desk),
            None if forward => {
                if open.is_last() && open.is_at_end(page) {
                    return self.open_chapter(true, desk);
                }
                self.end_of_novel(true, desk)
            }
            None if open.spot > open.novel.start() => self.end_of_novel(false, desk),
            None => self.open_chapter(false, desk),
        }
    }

    pub(in crate::reading) fn wheel_novel(
        &mut self,
        delta: ScrollDelta,
        rested: bool,
        desk: &Desk<'_>,
    ) -> Task<Outer> {
        let (distance, by_notches) = match delta {
            ScrollDelta::Lines { y, .. } => (-y * NOTCH, true),
            ScrollDelta::Pixels { y, .. } => (-y, false),
        };
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let Some(layout) = open.layout() else {
            return Task::none();
        };
        let is_stuck = if distance > 0.0 {
            open.scroll >= furthest(layout, page) - NEARLY
        } else {
            open.scroll <= NEARLY
        };
        if is_stuck && distance != 0.0 && !self.glide.is_moving() {
            // The wheel turns the chapter, but not when it only meant to reach its
            // edge.
            return if rested {
                self.cross(distance > 0.0, desk)
            } else {
                Task::none()
            };
        }
        self.land_novel();
        if by_notches {
            let now = self.glide.push(distance);
            return if now == 0.0 {
                Task::none()
            } else {
                self.scroll_novel(now, desk)
            };
        }
        let _ = self.glide.finish();
        self.scroll_novel(distance, desk)
    }

    /// The ends of the book.
    fn end_of_novel(&mut self, is_end: bool, desk: &Desk<'_>) -> Task<Outer> {
        let Some(open) = self.novel() else {
            return Task::none();
        };
        if !is_end {
            return self.jump_novel(open.novel.start(), desk);
        }
        let spot = Spot {
            chapter: open.novel.last_chapter(),
            ..Spot::default()
        };
        self.leave_for(spot, Goal::End, desk)
    }
}
