//! Strips one after the other: scrolling past the end of a chapter continues
//! in the next one, and back up in the one before.
//!
//! The chapters are only opened when the reader comes near, so each is a
//! [`Reading`] of its own. The one under the top of the window is the current
//! one. In page mode there is nothing to join, and only that one shows.

use super::{Mode, Placed, Reading, Step, Wanted};

/// The space between two chapters, as a share of the height of the window.
const BAND: f32 = 1.0 / 3.0;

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

#[derive(Debug, Clone)]
pub struct Chapters {
    current: Reading,
    before: Option<Reading>,
    after: Option<Reading>,
}

impl Chapters {
    pub fn new(current: Reading) -> Self {
        let mut chapters = Self {
            current,
            before: None,
            after: None,
        };
        chapters.join();
        chapters
    }

    pub fn current(&self) -> &Reading {
        &self.current
    }

    /// For the moves that stay in the chapter and what they need. The others
    /// go through [`Chapters::scroll_by`], [`Chapters::advance`] and
    /// [`Chapters::back`].
    pub fn current_mut(&mut self) -> &mut Reading {
        &mut self.current
    }

    /// The chapter on this side, once opened.
    pub fn get(&self, which: Which) -> Option<&Reading> {
        match which {
            Which::Before => self.before.as_ref(),
            Which::Current => Some(&self.current),
            Which::After => self.after.as_ref(),
        }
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

    /// Moves down, or up when `distance` is negative.
    pub fn scroll_by(&mut self, distance: f32) -> (bool, Option<Crossed>) {
        self.scroll_pixels(f64::from(distance) * self.current.scale())
    }

    fn scroll_pixels(&mut self, distance: f64) -> (bool, Option<Crossed>) {
        if self.current.mode() == Mode::Strip {
            let top = self.current.top() + distance;
            let end = self.current.length_with_band();
            if distance > 0.0
                && top >= end
                && let Some(after) = self.after.take()
            {
                let mut read = std::mem::replace(&mut self.current, after);
                read.finish();
                self.before = Some(read);
                self.join();
                self.current.set_top(top - end);
                return (true, Some(Crossed::Next));
            }
            if top < 0.0
                && let Some(before) = self.before.take()
            {
                self.after = Some(std::mem::replace(&mut self.current, before));
                self.join();
                self.current.set_top(self.current.length_with_band() + top);
                return (true, Some(Crossed::Previous));
            }
        }
        let logical = distance / self.current.scale();
        (self.current.scroll_by(logical as f32), None)
    }

    /// One screen further. The start of the next chapter is a place to stop.
    pub fn advance(&mut self) -> (Step, Option<Crossed>) {
        self.step(true)
    }

    pub fn back(&mut self) -> (Step, Option<Crossed>) {
        self.step(false)
    }

    fn step(&mut self, forward: bool) -> (Step, Option<Crossed>) {
        if self.current.mode() == Mode::Page {
            let step = if forward {
                self.current.advance()
            } else {
                self.current.back()
            };
            return (step, None);
        }
        let distance = self.step_pixels(forward);
        match (self.scroll_pixels(distance), forward) {
            ((true, crossed), _) => (Step::Moved, crossed),
            ((false, _), true) => (Step::End, None),
            ((false, _), false) => (Step::Start, None),
        }
    }

    /// How far one screen goes in a strip, in logical pixels, for a window that
    /// covers the distance little by little.
    pub fn step_distance(&mut self, forward: bool) -> f32 {
        (self.step_pixels(forward) / self.current.scale()) as f32
    }

    fn step_pixels(&mut self, forward: bool) -> f64 {
        let distance = self.current.step_length(forward);
        if forward && self.after.is_some() {
            // The start of the next chapter is a place to stop.
            distance.min(self.current.length_with_band() - self.current.top())
        } else {
            distance
        }
    }

    /// The pages in the window, with their chapter.
    pub fn visible(&self) -> Vec<(Which, Placed)> {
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
        let mut wanted: Vec<_> = self
            .tops()
            .into_iter()
            .flat_map(|(which, reading, top)| {
                let pages = reading.wanted_from(top).into_iter();
                pages.map(move |page| (which, page))
            })
            .collect();
        wanted.sort_by_key(|(_, page)| !page.visible);
        wanted
    }

    /// The spaces between chapters that are in the window.
    pub fn bands(&self) -> Vec<Band> {
        if self.current.mode() == Mode::Page {
            return Vec::new();
        }
        let (_, view) = self.current.view();
        let logical = |length: f64| (length / self.current.scale()) as f32;
        self.tops()
            .into_iter()
            .filter_map(|(which, reading, top)| {
                let end = reading.length_with_band();
                let height = view * f64::from(BAND);
                let y = (end - height - top).round();
                (y < view && y + height > 0.0).then(|| Band {
                    under: which,
                    y: logical(y),
                    height: logical(height.round()),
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
mod tests {
    use super::*;
    use crate::picture::PageSize;
    use crate::reader::{Direction, Position};

    /// A chapter of pages 600 by 1 000 in a window of 600 by 900, so that the
    /// band is 300 high.
    fn chapter(pages: usize) -> Reading {
        let mut reading = Reading::new(
            pages,
            Mode::Strip,
            Direction::LeftToRight,
            Position::default(),
        );
        reading.set_view(600.0, 900.0, 1.0);
        reading.set_fit(super::super::Fit::Width);
        let size = PageSize {
            width: 600,
            height: 1_000,
        };
        reading.set_sizes((0..pages).map(|page| (page, Some(size))));
        reading
    }

    fn three(pages: [usize; 3]) -> Chapters {
        let [before, current, after] = pages.map(chapter);
        let mut chapters = Chapters::new(current);
        chapters.set_neighbour(Which::Before, before);
        chapters.set_neighbour(Which::After, after);
        chapters
    }

    fn tops(chapters: &Chapters) -> Vec<(Which, usize, f32)> {
        chapters
            .visible()
            .iter()
            .map(|(which, page)| (*which, page.page, page.y))
            .collect()
    }

    #[test]
    fn scrolling_goes_from_one_chapter_to_the_next_without_a_jump() {
        let mut chapters = three([1, 2, 2]);
        assert_eq!(chapters.scroll_by(1_900.0), (true, None));
        assert_eq!(
            tops(&chapters),
            [(Which::Current, 1, -900.0), (Which::After, 0, 400.0)]
        );
        assert_eq!(
            chapters.bands(),
            [Band {
                under: Which::Current,
                y: 100.0,
                height: 300.0
            }]
        );
        assert!(chapters.current().is_finished());

        assert_eq!(chapters.scroll_by(500.0), (true, Some(Crossed::Next)));
        assert_eq!(tops(&chapters), [(Which::Current, 0, -100.0)]);
        assert!(chapters.get(Which::After).is_none());
        assert_eq!(chapters.get(Which::Before).unwrap().progress(), 1.0);

        assert_eq!(chapters.scroll_by(-500.0), (true, Some(Crossed::Previous)));
        assert_eq!(
            tops(&chapters),
            [(Which::Current, 1, -900.0), (Which::After, 0, 400.0)]
        );
    }

    #[test]
    fn the_next_chapter_is_the_one_to_name_once_it_is_in_the_middle() {
        // The band goes from 2 000 to 2 300, and the window is 900 high.
        let mut chapters = three([1, 2, 2]);
        chapters.scroll_by(1_690.0);
        assert_eq!(chapters.in_the_middle(), Which::Current);
        chapters.scroll_by(20.0);
        assert_eq!(chapters.in_the_middle(), Which::After);
        let distance = chapters.distance_to_next();
        assert_eq!(chapters.scroll_by(distance), (true, Some(Crossed::Next)));
        assert_eq!(chapters.in_the_middle(), Which::Current);
        assert_eq!(chapters.current().current_page(), 0);
    }

    #[test]
    fn going_up_enters_the_end_of_the_chapter_before() {
        let mut chapters = three([2, 1, 1]);
        assert_eq!(chapters.scroll_by(-400.0), (true, Some(Crossed::Previous)));
        assert_eq!(
            tops(&chapters),
            [(Which::Current, 1, -900.0), (Which::After, 0, 400.0)]
        );
        // Nothing is known before this one yet.
        while chapters.scroll_by(-400.0).0 {}
        assert_eq!(tops(&chapters)[0], (Which::Current, 0, 0.0));
    }

    #[test]
    fn the_last_chapter_ends_with_its_band_at_the_bottom() {
        let mut chapters = Chapters::new(chapter(2));
        while chapters.scroll_by(700.0).0 {}
        assert_eq!(chapters.bands()[0].y, 600.0);
        assert!(chapters.current().is_finished());
        assert_eq!(chapters.advance(), (Step::End, None));
    }

    #[test]
    fn a_step_stops_at_the_start_of_the_next_chapter() {
        let mut chapters = three([1, 1, 3]);
        assert_eq!(chapters.advance(), (Step::Moved, None));
        assert_eq!(chapters.advance(), (Step::Moved, Some(Crossed::Next)));
        assert_eq!(tops(&chapters)[0], (Which::Current, 0, 0.0));
        assert_eq!(chapters.advance().0, Step::Moved);
        assert_eq!(chapters.back(), (Step::Moved, None));
        assert_eq!(chapters.back(), (Step::Moved, Some(Crossed::Previous)));
    }

    /// Chapters of one drawing must not be crossed by themselves.
    #[test]
    fn very_short_chapters_are_crossed_one_at_a_time() {
        let mut chapters = three([1, 1, 1]);
        let mut crossed = 0;
        for _ in 0..13 {
            crossed += usize::from(chapters.scroll_by(100.0).1.is_some());
        }
        assert_eq!(crossed, 1);
    }

    #[test]
    fn a_size_that_comes_for_the_chapter_above_moves_nothing() {
        let mut chapters = three([3, 2, 2]);
        chapters.scroll_by(500.0);
        let before = tops(&chapters);
        let size = PageSize {
            width: 600,
            height: 9_000,
        };
        chapters.update(Which::Before, |reading| {
            reading.set_sizes([(0, Some(size))]);
        });
        assert_eq!(tops(&chapters), before);
    }

    #[test]
    fn the_next_chapter_is_loaded_when_the_end_comes_near() {
        let mut chapters = three([5, 5, 5]);
        chapters.scroll_by(2_000.0);
        assert!(
            !chapters
                .wanted()
                .iter()
                .any(|(which, _)| *which == Which::After)
        );
        chapters.scroll_by(1_600.0);
        let wanted: Vec<_> = chapters
            .wanted()
            .into_iter()
            .map(|(which, page)| (which, page.page, page.visible))
            .collect();
        assert_eq!(
            wanted,
            [
                (Which::Current, 3, true),
                (Which::Current, 4, true),
                (Which::Current, 2, false),
                (Which::After, 0, false),
            ]
        );
    }

    #[test]
    fn page_mode_shows_one_book_only() {
        let mut chapters = three([2, 2, 2]);
        chapters.update_all(|reading| reading.set_mode(Mode::Page));
        assert_eq!(chapters.visible().len(), 1);
        assert!(chapters.bands().is_empty());
        assert_eq!(chapters.advance().0, Step::Moved);
        while chapters.advance().0 == Step::Moved {}
        assert_eq!(chapters.current().position().page, 1);
        assert_eq!(chapters.scroll_by(900.0), (false, None));
    }
}
