//! Chapters one after the other: reading past the end of one goes on in the
//! next, and back up in the one before.
//!
//! The chapters are only opened when the reader comes near, so each is a
//! [`Reading`] of its own. The one under the top of the window is the current
//! one. Between two of them is a band for the words that say which one ends and
//! which one starts. In a strip it takes a part of the window, and in page mode
//! it is a page like the others.

use super::layout::{ALMOST, Anchor};
use super::{Mode, Placed, Position, Reading, Step, Wanted};

/// The space between two chapters of a strip, as a share of the height of the
/// window.
const BAND: f32 = 1.0 / 3.0;
/// In page mode, the chapter around is loaded when so many screens are left.
const NEAR: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Which {
    Before,
    Current,
    After,
}

/// Whether a move went into another chapter, which is now the current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crossed {
    Next,
    Previous,
}

/// The space between two chapters, in logical pixels, for the words that tell
/// which one ends and which one starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    /// The chapter that ends here.
    pub under: Which,
    pub y: f32,
    pub height: f32,
}

/// A place where the reading stopped. It stays the same when the chapters around
/// come and go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    /// Counted from the chapter opened first.
    chapter: i64,
    anchor: Anchor,
    is_past_end: bool,
}

/// A step through a strip, for a window that covers the distance little by
/// little.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stride {
    /// In logical pixels, up when it is negative.
    pub distance: f32,
    /// Where it ends exactly. `None` when nothing is there.
    pub to: Option<Stop>,
    /// The line at the bottom of the window before it, when it cuts a drawing.
    pub cut: Option<Line>,
}

/// A line of the drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    chapter: i64,
    position: Position,
}

#[derive(Debug, Clone)]
pub struct Chapters {
    current: Reading,
    before: Option<Reading>,
    after: Option<Reading>,
    /// The number of the current chapter, counted from the one opened first.
    number: i64,
    /// In page mode, the band after the last page is on the screen.
    is_past_end: bool,
    /// The steps made, from and to, to undo them exactly.
    steps: Vec<(Stop, Stop)>,
}

impl Chapters {
    pub fn new(current: Reading) -> Self {
        let mut chapters = Self {
            current,
            before: None,
            after: None,
            number: 0,
            is_past_end: false,
            steps: Vec::new(),
        };
        chapters.join();
        chapters
    }

    pub fn current(&self) -> &Reading {
        &self.current
    }

    /// The chapter on this side, once opened.
    pub fn get(&self, which: Which) -> Option<&Reading> {
        match which {
            Which::Before => self.before.as_ref(),
            Which::Current => Some(&self.current),
            Which::After => self.after.as_ref(),
        }
    }

    /// Whether the page after the last one, which tells what comes next, is on
    /// the screen.
    pub fn is_past_end(&self) -> bool {
        self.is_past_end
    }

    /// The chapter in the middle of the window. The next one takes that place
    /// when the space above it does.
    pub fn in_the_middle(&self) -> Which {
        let half_band = (self.current.view().1 * f64::from(BAND)) / 2.0;
        let middle = self.current.top() + self.current.view().1 / 2.0;
        let is_past = middle >= self.current.length_with_band() - half_band;
        if self.after.is_some() && self.current.mode() == Mode::Strip && is_past {
            Which::After
        } else {
            Which::Current
        }
    }

    /// How far to scroll to be in the next chapter, just after its start.
    pub fn distance_to_next(&self) -> f32 {
        let distance = self.current.length_with_band() - self.current.top();
        (distance / self.current.scale()) as f32 + 1.0
    }

    /// Puts an opened chapter next to the current one.
    pub fn set_neighbour(&mut self, which: Which, reading: Reading) {
        match which {
            Which::Before => self.before = Some(reading),
            Which::Current => self.current = reading,
            Which::After => self.after = Some(reading),
        }
        self.join();
    }

    /// Changes one of the chapters: a size or the empty bands of a page came.
    pub fn update(&mut self, which: Which, change: impl FnOnce(&mut Reading)) {
        let reading = match which {
            Which::Before => self.before.as_mut(),
            Which::Current => Some(&mut self.current),
            Which::After => self.after.as_mut(),
        };
        if let Some(reading) = reading {
            change(reading);
        }
        self.join();
    }

    /// Changes all of them the same way: the window, the mode, the zoom.
    pub fn update_all(&mut self, change: impl Fn(&mut Reading)) {
        [&mut self.before, &mut self.after]
            .into_iter()
            .flatten()
            .chain([&mut self.current])
            .for_each(change);
        self.is_past_end &= self.current.mode() == Mode::Page;
        self.join();
    }

    /// Tells each chapter what is under it.
    fn join(&mut self) {
        let band = (self.current.view().1 / self.current.scale()) as f32 * BAND;
        let goes_on = self.after.is_some();
        self.current.set_band(band, goes_on);
        if let Some(before) = &mut self.before {
            before.set_band(band, true);
        }
        if let Some(after) = &mut self.after {
            after.set_band(band, false);
        }
    }

    // Moving.

    /// Goes to another place of the current chapter.
    pub fn go_to(&mut self, position: Position) {
        self.is_past_end = false;
        self.current.go_to(position);
    }

    /// Shows a part of a page of the current chapter.
    pub fn show(&mut self, page: usize, part: [f32; 4]) {
        self.is_past_end = false;
        self.current.show(page, part);
    }

    /// The end of the chapter was reached by a jump, and the reader goes on.
    pub fn go_on(&mut self) {
        self.current.go_on();
    }

    /// The current chapter was entered by its end. The reading of it stopped at
    /// `place`: until the reader is back there, going down again reads nothing.
    pub fn come_in_by_the_end(&mut self, place: Position) {
        self.current.come_in_by_the_end(place);
    }

    /// The reader chose this place: the reading goes on from here.
    pub fn read_from_here(&mut self) {
        self.current.read_from_here();
    }

    /// Nothing moved for a moment.
    pub fn rest(&mut self) {
        self.current.rest();
    }

    /// Shows more of the right of a zoomed page, or of its left.
    pub fn pan_by(&mut self, distance: f32) -> bool {
        self.current.pan_by(distance)
    }

    /// Moves down, or up when `distance` is negative.
    pub fn scroll_by(&mut self, distance: f32) -> (bool, Option<Crossed>) {
        if self.is_past_end {
            return (false, None);
        }
        let distance = f64::from(distance) * self.current.scale();
        if self.current.mode() == Mode::Strip {
            let top = self.current.top() + distance;
            let end = self.current.length_with_band();
            if distance > 0.0 && top >= end && self.enter_next() {
                self.current.set_top(top - end);
                return (true, Some(Crossed::Next));
            }
            if top < 0.0 && self.enter_previous() {
                self.current.set_top(self.current.length_with_band() + top);
                return (true, Some(Crossed::Previous));
            }
        }
        let logical = distance / self.current.scale();
        (self.current.scroll_by(logical as f32), None)
    }

    /// False when it is not there.
    fn enter_next(&mut self) -> bool {
        let Some(after) = self.after.take() else {
            return false;
        };
        let mut read = std::mem::replace(&mut self.current, after);
        // Whatever the speed.
        read.finish();
        self.before = Some(read);
        self.number += 1;
        self.is_past_end = false;
        self.join();
        true
    }

    fn enter_previous(&mut self) -> bool {
        let Some(before) = self.before.take() else {
            return false;
        };
        self.after = Some(std::mem::replace(&mut self.current, before));
        self.number -= 1;
        self.is_past_end = false;
        self.join();
        true
    }

    fn stop(&self) -> Stop {
        Stop {
            chapter: self.number,
            anchor: self.current.anchor(),
            is_past_end: self.is_past_end,
        }
    }

    /// Goes to a stop exactly, in this chapter or the one around. False when it
    /// is in a chapter that is not here any more.
    pub fn return_to(&mut self, stop: Stop) -> (bool, Option<Crossed>) {
        let crossed = match stop.chapter - self.number {
            0 => None,
            1 if self.enter_next() => Some(Crossed::Next),
            -1 if self.enter_previous() => Some(Crossed::Previous),
            _ => return (false, None),
        };
        self.current.return_to(stop.anchor);
        self.is_past_end = stop.is_past_end;
        (true, crossed)
    }

    /// Whether what is on the screen is this stop, to the pixel.
    fn is_at(&self, stop: &Stop) -> bool {
        let here = self.stop();
        stop.chapter == here.chapter
            && stop.is_past_end == here.is_past_end
            && match self.current.mode() {
                Mode::Page => stop.anchor == here.anchor,
                Mode::Strip => {
                    let top = self.current.start_of(stop.anchor.position);
                    (top - self.current.top()).abs() < ALMOST
                }
            }
    }

    /// The last step made, when nothing moved since: going back undoes it.
    fn step_to_undo(&mut self) -> Option<Stop> {
        let (from, to) = self.steps.pop()?;
        if self.is_at(&to) {
            return Some(from);
        }
        self.steps.clear();
        None
    }

    /// One screen further or back, page by page.
    pub fn step(&mut self, forward: bool) -> (Step, Option<Crossed>) {
        if !forward && let Some(stop) = self.step_to_undo() {
            let (done, crossed) = self.return_to(stop);
            if done {
                return (Step::Moved, crossed);
            }
        }
        let from = self.stop();
        let (step, crossed) = self.turn_with(forward, |reading| reading.step(forward));
        if forward && step == Step::Moved {
            self.steps.push((from, self.stop()));
        }
        (step, crossed)
    }

    /// The next page or the one before, whatever is left of this one.
    pub fn turn(&mut self, forward: bool) -> (Step, Option<Crossed>) {
        self.turn_with(forward, |reading| {
            if forward {
                reading.next_page()
            } else {
                reading.previous_page()
            }
        })
    }

    /// Moves in the pages of the chapter, then to the page that tells what comes
    /// next, then into it.
    fn turn_with(
        &mut self,
        forward: bool,
        turn: impl FnOnce(&mut Reading) -> Step,
    ) -> (Step, Option<Crossed>) {
        if self.is_past_end {
            if !forward {
                self.is_past_end = false;
                return (Step::Moved, None);
            }
            if self.enter_next() {
                self.current.go_to(Position::default());
                return (Step::Moved, Some(Crossed::Next));
            }
            return (Step::End, None);
        }
        match turn(&mut self.current) {
            Step::End => {
                self.current.go_on();
                self.is_past_end = true;
                (Step::Moved, None)
            }
            Step::Start if self.enter_previous() => {
                self.is_past_end = true;
                (Step::Moved, Some(Crossed::Previous))
            }
            step => (step, None),
        }
    }

    /// Where one screen goes in a strip: to a space between two drawings, or to
    /// the start of the next chapter. Going back undoes the last step.
    pub fn stride(&mut self, forward: bool) -> Stride {
        let (top, height) = (self.current.top(), self.current.view().1);
        if !forward && let Some(stop) = self.step_to_undo() {
            let start = self.current.start_of(stop.anchor.position);
            let from = match (stop.chapter - self.number, &self.before) {
                (0, _) => Some(start),
                (-1, Some(before)) => {
                    let start = before.start_of(stop.anchor.position);
                    Some(start - before.length_with_band())
                }
                _ => None,
            };
            if let Some(from) = from {
                return Stride {
                    distance: self.logical(from - top),
                    to: Some(stop),
                    cut: None,
                };
            }
        }

        let end = self.current.length_with_band();
        let (target, found) = match &self.before {
            // The spaces of the chapter above.
            Some(before) if !forward && top < height => {
                let above = before.length_with_band();
                let (target, found) = before.step_from(top + above, false);
                (target - above, found)
            }
            _ => self.current.step_from(top, forward),
        };
        // The start of the next chapter is a place to stop.
        let is_next = forward && self.after.is_some() && target >= end;
        let (target, to) = if is_next {
            let start = Anchor::start();
            (end, Some((self.number + 1, start)))
        } else if target < 0.0 && self.before.is_some() {
            (target, None)
        } else {
            let target = target.clamp(0.0, self.current.furthest().1);
            (target, Some((self.number, self.current.anchor_at(target))))
        };
        let to = to.map(|(chapter, anchor)| Stop {
            chapter,
            anchor,
            is_past_end: false,
        });
        let moves = (target - top).abs() >= ALMOST;
        if forward
            && moves
            && let Some(to) = to
        {
            self.steps.push((self.stop(), to));
        }
        let cuts = moves && forward && !found && !is_next && top + height < end;
        Stride {
            distance: self.logical(target - top),
            to,
            cut: cuts.then(|| Line {
                chapter: self.number,
                position: self.current.locate(top + height),
            }),
        }
    }

    fn logical(&self, distance: f64) -> f32 {
        (distance / self.current.scale()) as f32
    }

    /// Where a line of the drawing is in the window, in logical pixels.
    pub fn y_of(&self, line: Line) -> Option<f32> {
        let y = match line.chapter - self.number {
            0 => self.current.start_of(line.position),
            -1 => {
                let before = self.before.as_ref()?;
                before.start_of(line.position) - before.length_with_band()
            }
            _ => return None,
        };
        Some(self.logical(y - self.current.top()))
    }

    // Looking closer.

    /// Enlarges the page about a point of the window, and gives the place to
    /// return to after that.
    pub fn magnify(&mut self, times: f64, at: (f32, f32)) -> Stop {
        let stop = self.stop();
        self.set_magnified(times);
        self.current.magnify(times, at);
        stop
    }

    /// Goes back to the usual size, at a place given by [`Chapters::magnify`].
    pub fn end_magnify(&mut self, stop: Stop) {
        self.set_magnified(1.0);
        // A move ends the look before it goes to another chapter.
        if stop.chapter == self.number {
            self.return_to(stop);
        }
    }

    fn set_magnified(&mut self, times: f64) {
        self.update_all(|reading| reading.set_magnified(times));
    }

    // What to draw and what to load.

    /// The pages in the window, with their chapter.
    pub fn visible(&self) -> Vec<(Which, Placed)> {
        if self.is_past_end {
            return Vec::new();
        }
        self.tops()
            .into_iter()
            .flat_map(|(which, reading, top)| {
                let pages = reading.visible_from(top).into_iter();
                pages.map(move |page| (which, page))
            })
            .collect()
    }

    /// The pages to load, the most urgent first.
    pub fn wanted(&self) -> Vec<(Which, Wanted)> {
        let mut chapters = self.tops();
        if self.current.mode() == Mode::Page {
            if self.current.screens_left() < NEAR {
                chapters.extend(self.after.iter().map(|after| (Which::After, after, 0.0)));
            }
            if self.current.is_at_start() {
                chapters.extend(
                    self.before
                        .iter()
                        .map(|before| (Which::Before, before, 0.0)),
                );
            }
        }
        let mut wanted: Vec<_> = chapters
            .into_iter()
            .flat_map(|(which, reading, top)| {
                let pages = reading.wanted_from(top).into_iter();
                let is_shown = which == Which::Current || reading.mode() == Mode::Strip;
                pages.map(move |page| {
                    let visible = page.visible && is_shown;
                    (which, Wanted { visible, ..page })
                })
            })
            .collect();
        // What is above the window was already read.
        let is_above = |page: &Wanted| page.window.0 >= i64::from(page.height);
        wanted.sort_by_key(|(_, page)| (!page.visible, is_above(page)));
        wanted
    }

    /// The spaces between chapters that are in the window.
    pub fn bands(&self) -> Vec<Band> {
        let (_, view) = self.current.view();
        if self.current.mode() == Mode::Page {
            let whole = Band {
                under: Which::Current,
                y: 0.0,
                height: self.logical(view),
            };
            return self.is_past_end.then_some(whole).into_iter().collect();
        }
        self.tops()
            .into_iter()
            .filter_map(|(which, reading, top)| {
                let end = reading.length_with_band();
                let height = view * f64::from(BAND);
                let y = (end - height - top).round();
                (y < view && y + height > 0.0).then(|| Band {
                    under: which,
                    y: self.logical(y),
                    height: self.logical(height.round()),
                })
            })
            .collect()
    }

    /// The chapters, the current one first, with the top of the window as each
    /// of them counts it.
    fn tops(&self) -> Vec<(Which, &Reading, f64)> {
        let top = self.current.top();
        let mut tops = vec![(Which::Current, &self.current, top)];
        if self.current.mode() == Mode::Page {
            return tops;
        }
        if let Some(after) = &self.after {
            tops.push((Which::After, after, top - self.current.length_with_band()));
        }
        if let Some(before) = &self.before {
            tops.push((Which::Before, before, top + before.length_with_band()));
        }
        tops
    }
}

#[cfg(test)]
mod tests;
