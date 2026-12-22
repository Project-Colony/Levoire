//! Where the pages are in the window, and what moving through the book does.
//!
//! The only thing remembered is a [`Position`]: a page, and how far down it
//! the top of the window is. Everything in pixels follows from it. So nothing
//! jumps when the size of a page arrives late, when the window changes size or
//! when the mode changes.
//!
//! Inside, lengths are in real pixels of the screen, and the pages sit on
//! whole ones: joined pages share their edge, so no line of the background
//! shows between them. What comes in and goes out is in logical pixels. A strip
//! is millions of pixels long, more than an `f32` can place to the pixel.

use super::{Direction, Fit, Mode, Position};
use crate::picture::PageSize;
use std::ops::Range;

/// Height over width of a page when no size is known yet.
const USUAL_RATIO: f64 = 1.5;
/// How much of the window one step moves: a bit of the previous screen stays,
/// so the eye finds its line again.
const STEP: f64 = 0.88;
/// How far back a step looks for a space between two drawings to stop at.
const STEP_SEARCH: f64 = 0.35;
/// What is left of that space above the drawing, in logical pixels.
const SPACE_ABOVE: f64 = 8.0;
/// The width of a strip, as a share of the window.
const COLUMN: f64 = 0.68;
/// A strip is not enlarged more than this by itself.
const ENLARGED: f64 = 1.5;
/// Below this, in logical pixels, a strip takes all of the window it can.
const NARROWEST_COLUMN: f64 = 480.0;
/// In a strip, a page with a width under this share of the usual one is a
/// notice or a credit: it is not stretched to the width of the others.
const SMALL_PAGE: f64 = 0.6;
const ZOOMS: (f64, f64) = (0.2, 5.0);
/// How far the pages are loaded ahead and behind, in heights of the window.
const AHEAD: f64 = 2.0;
const BEHIND: f64 = 1.0;
/// A pixel lost to rounding does not keep a book from being finished.
const ALMOST: f64 = 1.0;
/// How many places can be gone back to.
const JUMPS: usize = 50;

/// A page in the window, in logical pixels. Its edges are on whole pixels of
/// the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub page: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A page to load, and the size it has on the screen, in its real pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub page: usize,
    pub width: u32,
    pub height: u32,
    pub visible: bool,
}

/// What a move did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Moved,
    /// The book has nothing before this. Time to offer the previous one.
    Start,
    /// The book has nothing after this. Time to offer the next one.
    End,
}

/// An empty band across a page, between two drawings: where it starts and ends
/// as shares of the height of the page.
pub type Gutter = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    /// Its size is still to come.
    Waiting,
    Known {
        width: f64,
        height: f64,
    },
    /// Its size cannot be read. It keeps a usual one, with a message inside.
    Damaged,
}

#[derive(Debug, Clone)]
pub struct Reading {
    mode: Mode,
    direction: Direction,
    fit: Fit,
    page_zoom: f64,
    strip_zoom: f64,
    /// The space between two pages of a strip, in logical pixels.
    gap: f64,
    /// The size of the window, in real pixels.
    view: (f64, f64),
    /// Real pixels in a logical one.
    scale: f64,

    shapes: Vec<Shape>,
    waiting: usize,
    /// Of the pages whose size is known, the one in the middle of the list.
    usual_ratio: f64,
    usual_width: Option<f64>,
    gutters: Vec<Vec<Gutter>>,
    /// Where each page of a strip starts and ends.
    spans: Vec<(f64, f64)>,

    position: Position,
    /// What is in the middle of the window, as a share of the page's width.
    middle: f64,
    /// Reached by reading, not by a jump.
    finished: bool,
    /// The places left by a jump, the last one at the end.
    left_places: Vec<Position>,
    /// The steps down a strip, from and to, to undo them exactly.
    steps: Vec<(Position, Position)>,
    /// What follows the last page of a strip: the space for a word about the
    /// next chapter, and whether that one is there to scroll into.
    band: f64,
    goes_on: bool,
}

impl Reading {
    /// A book of `pages` pages, opened at `position`.
    pub fn new(pages: usize, mode: Mode, direction: Direction, position: Position) -> Self {
        let pages = pages.max(1);
        let mut reading = Self {
            mode,
            direction,
            fit: Fit::Page,
            page_zoom: 1.0,
            strip_zoom: 1.0,
            gap: 0.0,
            view: (1.0, 1.0),
            scale: 1.0,
            shapes: vec![Shape::Waiting; pages],
            waiting: pages,
            usual_ratio: USUAL_RATIO,
            usual_width: None,
            gutters: vec![Vec::new(); pages],
            spans: Vec::new(),
            position: Position::default(),
            middle: 0.5,
            finished: false,
            left_places: Vec::new(),
            steps: Vec::new(),
            band: 0.0,
            goes_on: false,
        };
        reading.go_to(position);
        reading.lay_out();
        reading
    }

    pub fn page_count(&self) -> usize {
        self.shapes.len()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn fit(&self) -> Fit {
        self.fit
    }

    /// The zoom of the current mode: a strip has its own.
    pub fn zoom(&self) -> f64 {
        match self.mode {
            Mode::Page => self.page_zoom,
            Mode::Strip => self.strip_zoom,
        }
    }

    /// Where the reader is, to save it or to put a bookmark.
    pub fn position(&self) -> Position {
        self.position
    }

    /// The page in the middle of the window, which is the one to name.
    pub fn current_page(&self) -> usize {
        match self.mode {
            Mode::Page => self.position.page,
            Mode::Strip if self.is_at_end() => self.page_count() - 1,
            Mode::Strip => self.locate(self.top() + self.view.1 / 2.0).page,
        }
    }

    /// The share of the book that was read. It is 1 only once the reader has
    /// come to the very end by reading.
    pub fn progress(&self) -> f64 {
        if self.is_finished() {
            return 1.0;
        }
        let read = match self.mode {
            Mode::Page => (self.position.page + 1) as f64 / self.page_count() as f64,
            Mode::Strip => (self.top() + self.view.1) / self.length().max(1.0),
        };
        read.clamp(0.0, 0.99)
    }

    /// Whether the reader came to the end, and is still there.
    pub fn is_finished(&self) -> bool {
        self.finished && self.is_at_end()
    }

    /// Whether the bottom of the last page is in the window. A size still to
    /// come could push it out, so the answer is no until all are known.
    pub fn is_at_end(&self) -> bool {
        let last = self.page_count() - 1;
        match self.mode {
            Mode::Page => {
                self.position.page == last
                    && self.shapes[last] != Shape::Waiting
                    && self.top() >= self.furthest().1 - ALMOST
            }
            Mode::Strip => self.waiting == 0 && self.top() + self.view.1 >= self.length() - ALMOST,
        }
    }

    /// To call when the window has not moved for a moment. A chapter that fits
    /// in the window is not read as soon as it opens, but it is after that.
    pub fn rest(&mut self) {
        self.finished |= self.is_at_end();
    }

    /// How many screens are left under this one, to open the next chapter in
    /// time.
    pub fn screens_left(&self) -> f64 {
        match self.mode {
            Mode::Page => (self.page_count() - 1 - self.position.page) as f64,
            Mode::Strip => ((self.length() - self.top()) / self.view.1 - 1.0).max(0.0),
        }
    }

    // The line that shows the progress.

    /// Where a place is on the line, from 0 to 1.
    pub fn share_of(&self, position: Position) -> f64 {
        let share = match self.mode {
            Mode::Page => position.page as f64 / (self.page_count() - 1).max(1) as f64,
            Mode::Strip => self.start_of(position) / (self.length() - self.view.1).max(1.0),
        };
        share.clamp(0.0, 1.0)
    }

    /// The place under a point of the line.
    pub fn at_share(&self, share: f64) -> Position {
        let share = share.clamp(0.0, 1.0);
        match self.mode {
            Mode::Page => Position {
                page: (share * (self.page_count() - 1) as f64).round() as usize,
                offset: 0.0,
            },
            Mode::Strip => self.locate(share * (self.length() - self.view.1).max(0.0)),
        }
    }

    // What changes the layout. The place in the book stays.

    /// The size of the window, in logical pixels, and how many real ones each
    /// has.
    pub fn set_view(&mut self, width: f32, height: f32, scale: f32) {
        self.scale = f64::from(scale).max(0.1);
        let pixels = |length: f32| (f64::from(length) * self.scale).round().max(1.0);
        self.view = (pixels(width), pixels(height));
        self.lay_out();
    }

    /// Takes the sizes that were read, `None` for a page that has none.
    pub fn set_sizes(&mut self, sizes: impl IntoIterator<Item = (usize, Option<PageSize>)>) {
        for (page, size) in sizes {
            let Some(shape) = self.shapes.get_mut(page) else {
                continue;
            };
            self.waiting -= usize::from(*shape == Shape::Waiting);
            *shape = size.map_or(Shape::Damaged, |size| Shape::Known {
                width: f64::from(size.width.max(1)),
                height: f64::from(size.height.max(1)),
            });
        }
        let (mut widths, mut ratios): (Vec<f64>, Vec<f64>) = self
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Known { width, height } => Some((width, height / width)),
                _ => None,
            })
            .unzip();
        if !ratios.is_empty() {
            let middle = ratios.len() / 2;
            self.usual_ratio = *ratios.select_nth_unstable_by(middle, f64::total_cmp).1;
            self.usual_width = Some(*widths.select_nth_unstable_by(middle, f64::total_cmp).1);
        }
        self.lay_out();
    }

    /// Takes the empty bands found in a page once decoded, for the steps to
    /// stop there.
    pub fn set_gutters(&mut self, page: usize, gutters: &[Gutter]) {
        if let Some(known) = self.gutters.get_mut(page) {
            known.clear();
            known.extend_from_slice(gutters);
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        // The top of the window can show the last line of a page that is over.
        let page = self.current_page();
        if mode == Mode::Page && page != self.position.page {
            self.position = Position { page, offset: 0.0 };
        }
        self.mode = mode;
        self.middle = 0.5;
        self.lay_out();
    }

    pub fn set_direction(&mut self, direction: Direction) {
        self.direction = direction;
    }

    pub fn set_fit(&mut self, fit: Fit) {
        self.fit = fit;
        self.page_zoom = 1.0;
        self.strip_zoom = 1.0;
        self.middle = 0.5;
        self.lay_out();
    }

    pub fn set_gap(&mut self, gap: f32) {
        self.gap = f64::from(gap).max(0.0);
        self.lay_out();
    }

    /// Zooms while the point under `(x, y)` stays there: the pointer, or the
    /// middle of the window for a key. A strip never gets wider than the
    /// window.
    pub fn set_zoom(&mut self, zoom: f64, (x, y): (f32, f32)) {
        let (x, y) = (f64::from(x) * self.scale, f64::from(y) * self.scale);
        let across = (x - self.left()) / self.width();
        let down = self.locate(self.top() + y);

        let zoom = zoom.clamp(ZOOMS.0, ZOOMS.1);
        match self.mode {
            Mode::Page => self.page_zoom = zoom,
            Mode::Strip => {
                self.strip_zoom = 1.0;
                self.strip_zoom = zoom.min(self.view.0 / self.column());
            }
        }
        self.lay_out();

        self.set_top(self.start_of(down) - y);
        self.set_left(x - across * self.width());
    }

    // Moving.

    /// Goes to a saved place. The one left is forgotten.
    pub fn go_to(&mut self, position: Position) {
        let offset = if position.offset.is_finite() {
            position.offset.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.position = Position {
            page: position.page.min(self.page_count() - 1),
            offset,
        };
    }

    /// Goes to a bookmark, a page number, the start or the end, and remembers
    /// the place left.
    pub fn jump_to(&mut self, position: Position) {
        let left = self.position;
        self.go_to(position);
        if self.position != left {
            if self.left_places.len() == JUMPS {
                self.left_places.remove(0);
            }
            self.left_places.push(left);
        }
    }

    /// Returns to the place left by the last jump. False when there is none.
    pub fn return_back(&mut self) -> bool {
        let place = self.left_places.pop();
        if let Some(place) = place {
            self.position = place;
        }
        place.is_some()
    }

    /// The place [`Reading::return_back`] goes to, to show it.
    pub fn left_place(&self) -> Option<Position> {
        self.left_places.last().copied()
    }

    /// Moves down, or up when `distance` is negative. False when the edge of
    /// the page or of the strip was already reached.
    pub fn scroll_by(&mut self, distance: f32) -> bool {
        self.scroll_pixels(f64::from(distance) * self.scale)
    }

    /// Shows more of the right of a zoomed page, or of its left when `distance`
    /// is negative. False when that edge was already reached.
    pub fn pan_by(&mut self, distance: f32) -> bool {
        let before = self.left();
        self.set_left(before - f64::from(distance) * self.scale);
        self.left() != before
    }

    /// One screen further, for the space bar: across a page wider than the
    /// window, then down, then to the next page. In a strip, it stops where a
    /// drawing starts.
    pub fn advance(&mut self) -> Step {
        self.step(true)
    }

    /// One screen back.
    pub fn back(&mut self) -> Step {
        self.step(false)
    }

    /// The top of the next page.
    pub fn next_page(&mut self) -> Step {
        if self.position.page + 1 >= self.page_count() {
            return Step::End;
        }
        self.open_page(self.position.page + 1, true);
        Step::Moved
    }

    /// The end of the page before, where the reading stopped. In a strip, its
    /// top.
    pub fn previous_page(&mut self) -> Step {
        if self.position.page == 0 {
            return Step::Start;
        }
        self.open_page(self.position.page - 1, self.mode == Mode::Strip);
        Step::Moved
    }

    /// The left arrow: back, or forward in a book read from right to left.
    pub fn turn_left(&mut self) -> Step {
        self.turn(self.direction == Direction::RightToLeft)
    }

    pub fn turn_right(&mut self) -> Step {
        self.turn(self.direction == Direction::LeftToRight)
    }

    fn turn(&mut self, forward: bool) -> Step {
        match (self.mode, forward) {
            // A strip goes down, whatever the direction of the book.
            (Mode::Strip, _) => self.step(forward == (self.direction == Direction::LeftToRight)),
            (Mode::Page, true) => self.next_page(),
            (Mode::Page, false) => self.previous_page(),
        }
    }

    fn step(&mut self, forward: bool) -> Step {
        let edge = if forward { Step::End } else { Step::Start };
        if self.mode == Mode::Strip {
            let length = self.step_length(forward);
            let moved = self.scroll_pixels(length);
            return if moved { Step::Moved } else { edge };
        }

        let sign = if forward { STEP } else { -STEP };
        let to_the_right = (self.direction == Direction::LeftToRight) == forward;
        let before = self.left();
        self.set_left(before - self.view.0 * if to_the_right { STEP } else { -STEP });
        if self.left() != before {
            return Step::Moved;
        }
        if self.scroll_pixels(self.view.1 * sign) {
            self.middle = self.side(forward);
            return Step::Moved;
        }
        let page = self.position.page;
        if forward && page + 1 < self.page_count() {
            self.open_page(page + 1, true);
        } else if !forward && page > 0 {
            self.open_page(page - 1, false);
        } else {
            self.finished |= forward && self.is_at_end();
            return edge;
        }
        Step::Moved
    }

    /// How far a step goes in a strip. Going back undoes the last step when
    /// nothing else moved since.
    pub(super) fn step_length(&mut self, forward: bool) -> f64 {
        let (top, height) = (self.top(), self.view.1);
        if !forward {
            if let Some((from, to)) = self.steps.pop()
                && (self.start_of(to) - top).abs() < ALMOST
            {
                return self.start_of(from).max(0.0) - top;
            }
            self.steps.clear();
        }

        let margin = |start: f64, end: f64| (end - start).min(SPACE_ABOVE * self.scale);
        let target = if forward {
            let ideal = top + STEP * height;
            self.gutters_between(ideal - STEP_SEARCH * height, ideal)
                .map(|(start, end)| (end - margin(start, end)).min(top + height))
                .reduce(f64::max)
                .unwrap_or(ideal)
        } else {
            let ideal = top - STEP * height;
            self.gutters_between(ideal, ideal + STEP_SEARCH * height)
                .map(|(start, end)| end - margin(start, end))
                .filter(|target| *target >= ideal && *target < top)
                .reduce(f64::min)
                .unwrap_or(ideal)
        };
        if forward {
            let from = self.position;
            let to = self.locate(target.clamp(0.0, self.furthest().1));
            self.steps.push((from, to));
        }
        target - top
    }

    /// The empty bands of the strip that end after `top` and start before
    /// `bottom`.
    fn gutters_between(&self, top: f64, bottom: f64) -> impl Iterator<Item = (f64, f64)> {
        self.pages_between(top, bottom)
            .flat_map(|page| {
                let (start, end) = self.spans[page];
                let place = move |share: f32| start + f64::from(share) * (end - start);
                self.gutters[page]
                    .iter()
                    .map(move |(from, to)| (place(*from), place(*to)))
            })
            .filter(move |(start, end)| *end > top && *start <= bottom)
    }

    /// Opens a page at its beginning, or at its end when coming back.
    fn open_page(&mut self, page: usize, beginning: bool) {
        self.position = Position {
            page,
            offset: if beginning { 0.0 } else { 1.0 },
        };
        if self.mode == Mode::Page {
            self.middle = self.side(beginning);
            // Bounds the offset now that the height of the page is known.
            self.set_top(self.top());
        }
        self.finished |= beginning && self.is_at_end();
    }

    /// The side where the reading of a wide page begins, or ends.
    fn side(&self, beginning: bool) -> f64 {
        if beginning == (self.direction == Direction::LeftToRight) {
            0.0
        } else {
            1.0
        }
    }

    // What to draw and what to load.

    /// The pages that show in the window, in order.
    pub fn visible(&self) -> Vec<Placed> {
        self.visible_from(self.top())
    }

    /// The pages to load, the most urgent first.
    pub fn wanted(&self) -> Vec<Wanted> {
        self.wanted_from(self.top())
    }

    /// The same as [`Reading::visible`] with the top of the window at any
    /// distance from the start of the strip, even before it.
    pub(super) fn visible_from(&self, top: f64) -> Vec<Placed> {
        // A book smaller than the window is in the middle of it, unless
        // something follows.
        let unused = if self.band > 0.0 || self.goes_on {
            0.0
        } else {
            ((self.view.1 - self.length()) / 2.0).max(0.0)
        };
        let top = (top - unused).round();
        self.pages_between(top, top + self.view.1)
            .map(|page| {
                let (width, height) = self.page_size(page);
                let x = (self.left() + (self.width() - width) / 2.0).round();
                let logical = |length: f64| (length / self.scale) as f32;
                Placed {
                    page,
                    x: logical(x),
                    y: logical(self.start_of(Position { page, offset: 0.0 }) - top),
                    width: logical(width),
                    height: logical(height),
                }
            })
            .collect()
    }

    pub(super) fn wanted_from(&self, top: f64) -> Vec<Wanted> {
        let bottom = top + self.view.1;
        let visible = self.pages_between(top, bottom);
        let (after, before) = match self.mode {
            Mode::Strip => (
                self.pages_between(bottom, bottom + AHEAD * self.view.1),
                self.pages_between(top - BEHIND * self.view.1, top),
            ),
            Mode::Page => {
                let page = self.position.page;
                let count = self.page_count();
                (
                    page + 1..(page + 3).min(count).max(page + 1),
                    page.saturating_sub(1)..page,
                )
            }
        };
        visible
            .clone()
            .chain(after.filter(|page| !visible.contains(page)))
            .chain(before.rev().filter(|page| !visible.contains(page)))
            .map(|page| {
                let (width, height) = self.page_size(page);
                Wanted {
                    page,
                    width: width as u32,
                    height: height as u32,
                    visible: visible.contains(&page),
                }
            })
            .collect()
    }

    fn pages_between(&self, top: f64, bottom: f64) -> Range<usize> {
        match self.mode {
            Mode::Page => self.position.page..self.position.page + 1,
            Mode::Strip => {
                let first = self.spans.partition_point(|(_, end)| *end <= top);
                let after = self.spans.partition_point(|(start, _)| *start < bottom);
                first.min(after)..after
            }
        }
    }

    // What the chapters around need to know. See `chapters.rs`.

    /// Leaves this space under the strip, in logical pixels. `goes_on` when
    /// another strip follows, so that this one can leave the window entirely.
    pub(super) fn set_band(&mut self, band: f32, goes_on: bool) {
        self.band = (f64::from(band) * self.scale).round();
        self.goes_on = goes_on;
    }

    /// Where the next strip starts, in real pixels from the top of this one.
    pub(super) fn length_with_band(&self) -> f64 {
        self.length() + self.band
    }

    pub(super) fn scale(&self) -> f64 {
        self.scale
    }

    pub(super) fn view(&self) -> (f64, f64) {
        self.view
    }

    /// The end of this chapter was read, and the reader is now in the next.
    pub(super) fn finish(&mut self) {
        self.finished = true;
        self.position = Position {
            page: self.page_count() - 1,
            offset: 1.0,
        };
    }

    // The arithmetic behind all of it.

    fn lay_out(&mut self) {
        self.spans.clear();
        if self.mode == Mode::Page {
            return;
        }
        // The exact lengths are added up and each edge is then rounded, so
        // that the rounding never adds up.
        let gap = (self.gap * self.scale).round();
        let mut exact = 0.0;
        for page in 0..self.page_count() {
            let gaps = gap * page as f64;
            let start = exact;
            exact += self.strip_page_width(page) * self.ratio(page);
            self.spans
                .push((f64::round(start) + gaps, f64::round(exact) + gaps));
        }
    }

    fn ratio(&self, page: usize) -> f64 {
        match self.shapes[page] {
            Shape::Known { width, height } => height / width,
            Shape::Waiting | Shape::Damaged => self.usual_ratio,
        }
    }

    /// The width of a strip.
    fn column(&self) -> f64 {
        let window = self.view.0;
        let column = match self.fit {
            Fit::Width => window,
            Fit::Page => {
                let enlarged = self
                    .usual_width
                    .map_or(f64::INFINITY, |width| width * ENLARGED);
                (window * COLUMN)
                    .min(enlarged)
                    .max(window.min(NARROWEST_COLUMN * self.scale))
            }
        };
        (column * self.strip_zoom).min(window).round().max(1.0)
    }

    fn strip_page_width(&self, page: usize) -> f64 {
        let column = self.column();
        match (self.shapes[page], self.usual_width) {
            (Shape::Known { width, .. }, Some(usual)) if width < usual * SMALL_PAGE => {
                (column * width / usual).round().max(1.0)
            }
            _ => column,
        }
    }

    fn page_size(&self, page: usize) -> (f64, f64) {
        if self.mode == Mode::Strip {
            let (start, end) = self.spans[page];
            return (self.strip_page_width(page), (end - start).max(1.0));
        }
        let ratio = self.ratio(page);
        let width = match self.fit {
            Fit::Width => self.view.0,
            Fit::Page => self.view.0.min(self.view.1 / ratio),
        } * self.page_zoom;
        (width.round().max(1.0), (width * ratio).round().max(1.0))
    }

    /// The width of what is shown.
    fn width(&self) -> f64 {
        match self.mode {
            Mode::Page => self.page_size(self.position.page).0,
            Mode::Strip => self.column(),
        }
    }

    /// The height of what can be scrolled: a page, or all of the strip.
    fn length(&self) -> f64 {
        match self.mode {
            Mode::Page => self.page_size(self.position.page).1,
            Mode::Strip => self.spans.last().map_or(0.0, |(_, end)| *end),
        }
    }

    /// How far the top left corner of the window can go.
    fn furthest(&self) -> (f64, f64) {
        let down = match self.mode {
            Mode::Strip if self.goes_on => self.length_with_band(),
            Mode::Strip => self.length_with_band() - self.view.1,
            Mode::Page => self.length() - self.view.1,
        };
        ((self.width() - self.view.0).max(0.0), down.max(0.0))
    }

    pub(super) fn top(&self) -> f64 {
        self.start_of(self.position).clamp(0.0, self.furthest().1)
    }

    pub(super) fn set_top(&mut self, top: f64) {
        self.position = self.locate(top.clamp(0.0, self.furthest().1));
    }

    fn scroll_pixels(&mut self, distance: f64) -> bool {
        let before = self.top();
        self.set_top(before + distance);
        self.finished |= distance > 0.0 && self.is_at_end();
        self.top() != before
    }

    /// Where the left edge of the pages is in the window.
    fn left(&self) -> f64 {
        let width = self.width();
        if width <= self.view.0 {
            return (self.view.0 - width) / 2.0;
        }
        (self.view.0 / 2.0 - self.middle * width).clamp(-self.furthest().0, 0.0)
    }

    fn set_left(&mut self, left: f64) {
        let width = self.width();
        if width > self.view.0 {
            let left = left.clamp(-self.furthest().0, 0.0);
            self.middle = (self.view.0 / 2.0 - left) / width;
        }
    }

    /// The distance from the top of the content to a place in it.
    fn start_of(&self, position: Position) -> f64 {
        let page = position.page.min(self.page_count() - 1);
        let start = match self.mode {
            Mode::Page => 0.0,
            Mode::Strip => self.spans[page].0,
        };
        start + position.offset * self.page_size(page).1
    }

    /// The place at this distance from the top. The space under a page belongs
    /// to it, so an offset can be over 1.
    fn locate(&self, distance: f64) -> Position {
        let (page, start) = match self.mode {
            Mode::Page => (self.position.page, 0.0),
            Mode::Strip => {
                let after = self.spans.partition_point(|(start, _)| *start <= distance);
                let page = after.saturating_sub(1);
                (page, self.spans[page].0)
            }
        };
        Position {
            page,
            offset: (distance - start) / self.page_size(page).1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: (f32, f32) = (1_000.0, 800.0);

    fn size(width: u32, height: u32) -> Option<PageSize> {
        Some(PageSize { width, height })
    }

    /// In this window, a strip of pages 400 wide has a column of 600.
    fn reading(mode: Mode, sizes: &[(u32, u32)]) -> Reading {
        let mut reading = Reading::new(
            sizes.len(),
            mode,
            Direction::LeftToRight,
            Position::default(),
        );
        reading.set_view(VIEW.0, VIEW.1, 1.0);
        reading.set_sizes(
            sizes
                .iter()
                .enumerate()
                .map(|(page, (width, height))| (page, size(*width, *height))),
        );
        reading
    }

    fn at(page: usize, offset: f64) -> Position {
        Position { page, offset }
    }

    fn placed(page: usize, x: f32, y: f32, width: f32, height: f32) -> Placed {
        Placed {
            page,
            x,
            y,
            width,
            height,
        }
    }

    fn close(left: Position, right: Position) {
        assert_eq!(left.page, right.page);
        assert!(
            (left.offset - right.offset).abs() < 1e-3,
            "{left:?} {right:?}"
        );
    }

    #[test]
    fn a_strip_joins_its_pages() {
        let strip = reading(
            Mode::Strip,
            &[(400, 200), (800, 400), (100, 50), (400, 4_000), (400, 10)],
        );
        assert_eq!(
            strip.visible(),
            [
                placed(0, 200.0, 0.0, 600.0, 300.0),
                placed(1, 200.0, 300.0, 600.0, 300.0),
                placed(2, 425.0, 600.0, 150.0, 75.0),
                placed(3, 200.0, 675.0, 600.0, 6_000.0),
            ],
            "the notice on the third page is not stretched"
        );
    }

    /// The hairlines seen in other readers come from edges between two pixels.
    #[test]
    fn joined_pages_share_a_whole_pixel_at_every_width_and_scale() {
        let sizes: Vec<_> = (0..40).map(|page| (400, 151 + page * 7)).collect();
        for scale in [1.0, 1.25, 1.5, 1.6, 2.0] {
            let mut strip = reading(Mode::Strip, &sizes);
            for width in (300..1_500).step_by(41) {
                strip.set_view(width as f32, 555.0, scale);
                strip.go_to(Position::default());
                while strip.scroll_by(123.4) {
                    let pages = strip.visible();
                    for page in &pages {
                        for edge in [page.x, page.y, page.width, page.height] {
                            let pixels = edge * scale;
                            assert!((pixels - pixels.round()).abs() < 0.01, "{page:?}");
                        }
                    }
                    for pair in pages.windows(2) {
                        let edge = (pair[0].y + pair[0].height - pair[1].y) * scale;
                        assert!(edge.abs() < 0.01, "a line of {edge} px at {width}");
                    }
                }
            }
        }
    }

    /// A page that changed height by a pixel while moving would shimmer.
    #[test]
    fn a_page_keeps_its_size_while_the_strip_moves() {
        let mut strip = reading(Mode::Strip, &[(400, 333); 10]);
        strip.set_view(777.0, 500.0, 1.25);
        let heights: Vec<f32> = (0..200)
            .filter_map(|_| {
                strip.scroll_by(1.3);
                let page = strip.visible().into_iter().find(|placed| placed.page == 1);
                page.map(|page| page.height)
            })
            .collect();
        assert!(heights.windows(2).all(|pair| pair[0] == pair[1]));
    }

    #[test]
    fn a_size_that_arrives_late_does_not_move_the_page_being_read() {
        let mut strip = Reading::new(100, Mode::Strip, Direction::LeftToRight, at(50, 0.25));
        strip.set_view(VIEW.0, VIEW.1, 1.0);
        strip.set_sizes([(50, size(400, 600))]);
        let before = strip.visible()[0];

        strip.set_sizes((0..50).map(|page| (page, size(400, 6_000))));
        strip.set_sizes([(51, size(400, 100)), (99, None)]);

        assert_eq!(strip.visible()[0], before);
        assert_eq!(strip.position(), at(50, 0.25));
    }

    #[test]
    fn the_place_survives_the_window_the_zoom_and_the_mode() {
        let mut book = reading(Mode::Strip, &[(400, 2_000); 10]);
        book.go_to(at(4, 0.5));
        book.set_view(300.0, 500.0, 2.0);
        book.set_fit(Fit::Width);
        assert_eq!(book.position(), at(4, 0.5));
        book.set_mode(Mode::Page);
        book.set_mode(Mode::Strip);
        assert_eq!(book.position(), at(4, 0.5));
    }

    #[test]
    fn leaving_the_strip_opens_the_page_in_the_middle_of_the_window() {
        let mut book = reading(Mode::Strip, &[(400, 600); 5]);
        book.go_to(at(1, 0.9));
        book.set_mode(Mode::Page);
        assert_eq!(book.position(), at(2, 0.0));
    }

    /// A space between the pages must not hold the reader back.
    #[test]
    fn small_moves_cross_the_space_between_two_pages_both_ways() {
        let mut strip = reading(Mode::Strip, &[(400, 600); 3]);
        strip.set_gap(20.0);
        while strip.position().page == 0 {
            assert!(strip.scroll_by(3.0));
        }
        for _ in 0..20 {
            assert!(strip.scroll_by(-3.0));
        }
        assert_eq!(strip.position().page, 0);
    }

    #[test]
    fn a_strip_has_a_comfortable_width_and_stays_in_the_window() {
        let width = |view: f32, native: u32, fit| {
            let mut strip = reading(Mode::Strip, &[(native, 1_000); 3]);
            strip.set_view(view, 800.0, 1.0);
            strip.set_fit(fit);
            strip.visible()[0].width
        };
        assert_eq!(width(1_000.0, 800, Fit::Page), 680.0);
        assert_eq!(width(3_840.0, 800, Fit::Page), 1_200.0, "not too blurred");
        assert_eq!(width(600.0, 800, Fit::Page), 480.0);
        assert_eq!(width(200.0, 800, Fit::Page), 200.0);
        assert_eq!(width(3_840.0, 800, Fit::Width), 3_840.0);

        let mut strip = reading(Mode::Strip, &[(800, 1_000); 3]);
        strip.set_zoom(4.0, (0.0, 0.0));
        assert_eq!(strip.visible()[0].width, 1_000.0);
        assert!(strip.zoom() < 1.5, "so that one step back shows");
    }

    #[test]
    fn the_zoom_keeps_the_point_under_the_pointer() {
        for (mode, zooms) in [
            (Mode::Strip, [0.5, 1.4, 0.9]),
            (Mode::Page, [1.5, 3.0, 1.2]),
        ] {
            let mut book = reading(mode, &[(400, 600); 6]);
            if mode == Mode::Page {
                book.set_fit(Fit::Width);
            }
            book.scroll_by(2_500.0);
            let point = |book: &Reading| {
                let pages = book.visible();
                let page = pages.iter().rfind(|page| page.y <= 400.0).unwrap();
                (
                    (500.0 - page.x) / page.width,
                    (400.0 - page.y) / page.height,
                )
            };
            let before = point(&book);
            for zoom in zooms {
                book.set_zoom(zoom, (500.0, 400.0));
                let after = point(&book);
                assert!((after.0 - before.0).abs() < 0.01, "{mode:?} {zoom}");
                assert!((after.1 - before.1).abs() < 0.01, "{mode:?} {zoom}");
            }
        }
    }

    #[test]
    fn each_mode_keeps_its_own_zoom() {
        let mut book = reading(Mode::Strip, &[(400, 600); 3]);
        book.set_zoom(0.5, (0.0, 0.0));
        book.set_mode(Mode::Page);
        assert_eq!(book.zoom(), 1.0);
        book.set_zoom(3.0, (0.0, 0.0));
        book.next_page();
        assert_eq!(book.zoom(), 3.0, "from one page to the next");
        book.set_mode(Mode::Strip);
        assert_eq!(book.zoom(), 0.5);
    }

    #[test]
    fn a_page_is_shown_whole_or_as_wide_as_the_window() {
        let mut book = reading(Mode::Page, &[(800, 1_600), (1_600, 800)]);
        assert_eq!(book.visible(), [placed(0, 300.0, 0.0, 400.0, 800.0)]);
        book.set_fit(Fit::Width);
        assert_eq!(book.visible(), [placed(0, 0.0, 0.0, 1_000.0, 2_000.0)]);
        book.next_page();
        assert_eq!(book.visible(), [placed(1, 0.0, 150.0, 1_000.0, 500.0)]);
    }

    #[test]
    fn the_space_bar_goes_through_a_tall_page_and_back() {
        let mut book = reading(Mode::Page, &[(1_000, 1_500), (1_000, 1_500)]);
        book.set_fit(Fit::Width);

        assert_eq!(book.advance(), Step::Moved);
        assert_eq!(book.position().page, 0);
        assert_eq!(book.advance(), Step::Moved);
        assert_eq!(book.position(), at(1, 0.0));
        assert_eq!(book.advance(), Step::Moved);
        assert_eq!(book.progress(), 1.0);
        assert_eq!(book.advance(), Step::End);

        while book.position().page == 1 {
            assert_eq!(book.back(), Step::Moved);
        }
        assert_eq!(book.visible()[0].y, -700.0, "the bottom of the page before");
        assert_eq!(book.back(), Step::Moved);
        assert_eq!(book.back(), Step::Start);
        assert_eq!(book.position(), at(0, 0.0));
    }

    #[test]
    fn a_zoomed_page_is_crossed_in_the_reading_direction() {
        let mut book = reading(Mode::Page, &[(1_000, 800), (1_000, 800), (1_000, 800)]);
        book.set_direction(Direction::RightToLeft);
        book.set_zoom(2.0, (500.0, 400.0));
        book.next_page();
        let corner = |book: &Reading| (book.visible()[0].x, book.visible()[0].y);
        assert_eq!(corner(&book), (-1_000.0, 0.0), "the top right one");

        let mut corners = Vec::new();
        while book.position().page == 1 {
            book.advance();
            corners.push(corner(&book));
        }
        assert_eq!(
            corners,
            [
                (-120.0, 0.0),
                (0.0, 0.0),
                (-1_000.0, -704.0),
                (-120.0, -704.0),
                (0.0, -704.0),
                (-1_000.0, -800.0),
                (-120.0, -800.0),
                (0.0, -800.0),
                (-1_000.0, 0.0),
            ]
        );
        book.previous_page();
        assert_eq!(corner(&book), (0.0, -800.0), "where the reading stopped");
    }

    #[test]
    fn a_step_down_a_strip_stops_where_a_drawing_starts_and_comes_back() {
        let mut strip = reading(Mode::Strip, &[(400, 2_000); 3]);
        // A page is 3 000 high: this space is from 600 to 660.
        strip.set_gutters(0, &[(0.0, 0.01), (0.2, 0.22)]);
        assert_eq!(strip.advance(), Step::Moved);
        assert_eq!(strip.visible()[0].y, -652.0);
        assert_eq!(strip.advance(), Step::Moved);
        assert_eq!(strip.visible()[0].y, -1_356.0, "no space to stop at");

        assert_eq!(strip.back(), Step::Moved);
        assert_eq!(strip.visible()[0].y, -652.0);
        assert_eq!(strip.back(), Step::Moved);
        assert_eq!(strip.visible()[0].y, 0.0);
        assert_eq!(strip.back(), Step::Start);

        // After another move, back is a step of its own.
        strip.advance();
        strip.scroll_by(500.0);
        strip.back();
        assert_eq!(strip.visible()[0].y, -652.0);
    }

    /// Nothing can be skipped, even by a space higher than the window.
    #[test]
    fn a_step_never_goes_past_what_was_on_the_screen() {
        let mut strip = reading(Mode::Strip, &[(400, 2_000); 3]);
        strip.set_gutters(0, &[(0.1, 0.9)]);
        strip.advance();
        assert_eq!(strip.visible()[0].y, -800.0);
    }

    #[test]
    fn the_arrows_follow_the_direction_of_the_book() {
        let mut book = reading(Mode::Page, &[(800, 1_200); 3]);
        assert_eq!(book.turn_left(), Step::Start);
        assert_eq!(book.turn_right(), Step::Moved);
        book.set_direction(Direction::RightToLeft);
        assert_eq!(book.turn_left(), Step::Moved);
        assert_eq!(book.position().page, 2);
        assert_eq!(book.turn_left(), Step::End);
        assert_eq!(book.turn_right(), Step::Moved);

        book.set_mode(Mode::Strip);
        let top = book.position();
        book.turn_right();
        assert_ne!(
            book.position(),
            top,
            "a strip always goes down to the right"
        );
    }

    #[test]
    fn a_book_is_read_by_reading_it_and_not_by_opening_or_jumping() {
        let end = at(1, 1.0);
        let mut strip = Reading::new(2, Mode::Strip, Direction::LeftToRight, end);
        strip.set_view(VIEW.0, VIEW.1, 1.0);
        strip.scroll_by(10.0);
        assert!(strip.progress() < 1.0, "a size to come can push the end");
        strip.set_sizes([(0, size(400, 600)), (1, None)]);
        assert!(!strip.is_finished(), "only opened there");
        assert_eq!(strip.current_page(), 1);
        strip.scroll_by(10.0);
        assert_eq!(strip.progress(), 1.0);

        let mut strip = reading(Mode::Strip, &[(400, 2_000); 4]);
        strip.jump_to(at(3, 1.0));
        assert!(strip.is_at_end() && !strip.is_finished());
        strip.jump_to(at(0, 0.0));
        while strip.scroll_by(5_000.0) {}
        assert!(strip.is_finished(), "however fast");
    }

    #[test]
    fn a_chapter_shorter_than_the_window_is_read_after_a_rest() {
        let mut strip = reading(Mode::Strip, &[(400, 200)]);
        assert_eq!(strip.visible()[0].y, 250.0, "in the middle");
        assert!(strip.is_at_end() && !strip.is_finished());
        strip.rest();
        assert_eq!(strip.progress(), 1.0);
        assert_eq!(strip.back(), Step::Start);
        assert_eq!(strip.advance(), Step::End);
    }

    #[test]
    fn a_jump_can_be_undone() {
        let mut book = reading(Mode::Strip, &[(400, 600); 9]);
        assert!(!book.return_back());
        book.go_to(at(2, 0.5));
        book.jump_to(at(8, 0.0));
        book.jump_to(at(0, 0.0));
        book.jump_to(at(0, 0.0));
        assert_eq!(book.left_place(), Some(at(8, 0.0)));
        assert!(book.return_back());
        assert!(book.return_back());
        assert_eq!(book.position(), at(2, 0.5));
        assert!(!book.return_back());

        for page in 0..200 {
            book.jump_to(at(page % 9, 0.0));
        }
        assert_eq!(book.left_places.len(), JUMPS);
    }

    #[test]
    fn the_line_leads_to_the_place_it_shows() {
        for mode in [Mode::Strip, Mode::Page] {
            let book = reading(mode, &[(400, 3_000), (400, 300), (400, 900)]);
            for share in [0.0, 0.5, 1.0] {
                let place = book.at_share(share);
                assert!((book.share_of(place) - share).abs() < 1e-9, "{mode:?}");
            }
            assert_eq!(book.at_share(-3.0), at(0, 0.0));
        }
        let short = reading(Mode::Strip, &[(400, 100)]);
        assert_eq!(short.at_share(1.0), at(0, 0.0));
    }

    #[test]
    fn only_the_pages_near_the_window_are_wanted_and_the_visible_ones_first() {
        let mut strip = reading(Mode::Strip, &[(600, 700); 1_000]);
        // The column is 680 wide, so a page is 793 high.
        strip.go_to(at(500, 0.5));
        let wanted = strip.wanted();
        let pages: Vec<usize> = wanted.iter().map(|wanted| wanted.page).collect();
        assert_eq!(pages, [500, 501, 502, 503, 499]);
        assert_eq!(wanted.iter().filter(|page| page.visible).count(), 2);
        assert_eq!(strip.screens_left().round(), 494.0);

        let mut book = reading(Mode::Page, &[(600, 700); 10]);
        book.set_view(600.0, 700.0, 2.0);
        let first = book.wanted()[0];
        assert_eq!((first.width, first.height), (1_200, 1_400), "real pixels");
        for (page, expected) in [(0, vec![0, 1, 2]), (5, vec![5, 6, 7, 4]), (9, vec![9, 8])] {
            book.go_to(at(page, 0.0));
            let pages: Vec<usize> = book.wanted().iter().map(|wanted| wanted.page).collect();
            assert_eq!(pages, expected);
        }
    }

    #[test]
    fn a_saved_place_that_makes_no_sense_is_brought_back_in_the_book() {
        let mut book = reading(Mode::Strip, &[(400, 700); 3]);
        for (position, expected) in [
            (at(99, 0.5), at(2, 0.5)),
            (at(1, f64::NAN), at(1, 0.0)),
            (at(1, -4.0), at(1, 0.0)),
        ] {
            book.go_to(position);
            assert_eq!(book.position(), expected);
        }
        let empty = Reading::new(0, Mode::Page, Direction::LeftToRight, at(3, 0.0));
        assert_eq!(empty.page_count(), 1);
    }

    /// Ten thousand very long pages: 180 million pixels.
    #[test]
    fn the_end_of_a_huge_strip_is_still_placed_to_the_pixel() {
        let mut strip = reading(Mode::Strip, &[(400, 12_000); 10_000]);
        strip.go_to(at(9_999, 0.5));
        let before = strip.visible()[0].y;
        strip.scroll_by(1.0);
        assert_eq!(strip.visible()[0].y, before - 1.0);
        close(strip.position(), at(9_999, 9_001.0 / 18_000.0));
    }
}
