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

use super::leaves::{Leaf, Pairs, leaves};
use super::{Direction, Fit, Mode, Position};
use crate::picture::{Band, Margins, PageSize, THINNEST_BAND, is_near};
use std::ops::Range;

/// Height over width of a page when no size is known yet.
const USUAL_RATIO: f64 = 1.5;
/// How much of the window one step moves when a drawing is in the way: a bit of
/// the previous screen stays, so the eye finds its line again.
const STEP: f64 = 0.88;
/// Where a step that looks for a space between two drawings starts to.
const STEP_TO_SPACE: f64 = 0.9;
/// How far back it looks.
const STEP_SEARCH: f64 = 0.35;
/// What is left of that space above the drawing, in logical pixels.
const SPACE_ABOVE: f64 = 8.0;
/// The width of a strip, as a share of the window.
const COLUMN: f64 = 0.68;
/// A strip is not enlarged more than this by itself.
const ENLARGED: f64 = 1.5;
/// The width of a document that goes on from page to page, in logical pixels: a
/// line of a printed page is easy to read then.
const DOCUMENT: f64 = 960.0;
/// The space between two of its pages.
const BETWEEN_PAGES: f64 = 12.0;
/// Below this, in logical pixels, a strip takes all of the window it can.
const NARROWEST_COLUMN: f64 = 480.0;
/// In a strip, a page with a width under this share of the usual one is a
/// notice or a credit: it is not stretched to the width of the others.
const SMALL_PAGE: f64 = 0.6;
const ZOOMS: (f64, f64) = (0.2, 5.0);
/// Two pages are side by side in a window at least this wide for its height. In
/// a narrower one they would be too small.
const WIDE_WINDOW: f64 = 1.0;
/// The height of the line left by a page that is skipped, in logical pixels.
const SKIPPED_LINE: f64 = 18.0;
/// How far the pages are loaded ahead and behind, in heights of the window.
const AHEAD: f64 = 3.0;
const BEHIND: f64 = 1.0;
/// A pixel lost to rounding does not keep a book from being finished.
pub(super) const ALMOST: f64 = 1.0;
/// Someone who saw the end and is still this near to it, in heights of the
/// window, is done with the book.
const NEAR_THE_END: f64 = 0.5;
/// The part of the window where a place that was looked for is in sight, and where
/// it is put when it was not.
const SHOWN: (f64, f64) = (0.08, 0.86);
const SHOWN_AT: f64 = 0.3;
/// How far under the place where the reading stopped someone who comes back up
/// has to be, at most, to go on from there. In heights of the window.
const BACK_TO_PLACE: f64 = 0.25;

/// A page in the window, in logical pixels, without the margins that are cut. Its
/// edges are on whole pixels of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub page: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A page to load, and the size it has on the screen with its margins, in real
/// pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub page: usize,
    pub width: u32,
    pub height: u32,
    pub visible: bool,
    /// Where the window starts and ends, counted from the top of the page.
    pub window: (i64, i64),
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

/// A place in the book as it is on the screen, to come back to exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub position: Position,
    /// What is in the middle of the window, as a share of the page's width.
    middle: f64,
}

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
    /// Over the zoom, for a look at a detail.
    magnified: f64,
    pairs: Pairs,
    cuts_margins: bool,
    /// The pages are sheets of paper drawn at any size, and not the pieces of a
    /// drawing.
    has_sheets: bool,
    /// The size of the window, in real pixels.
    view: (f64, f64),
    /// Real pixels in a logical one.
    scale: f64,

    shapes: Vec<Shape>,
    waiting: usize,
    /// Of the pages whose size is known, the one in the middle of the list.
    usual_ratio: f64,
    usual_width: Option<f64>,
    bands: Vec<Vec<Band>>,
    margins: Vec<Margins>,
    /// The pages that the reader does not want to see.
    skipped: Vec<bool>,
    /// Where each page of a strip starts and ends.
    spans: Vec<(f64, f64)>,
    /// In page mode, what each screen shows.
    leaves: Vec<Leaf>,

    position: Position,
    /// What is in the middle of the window, as a share of the page's width.
    middle: f64,
    /// The end was reached by reading, not by a jump.
    is_read: bool,
    /// The reader came in by the end, and what follows this place was not read.
    /// Reaching the end again means nothing until they are back there.
    unread_from: Option<Position>,
    /// What follows the last page of a strip: the space for a word about the
    /// next chapter, and whether that one is there to scroll into.
    band: f64,
    goes_on: bool,
}

impl Anchor {
    /// The first line of a strip.
    pub(super) fn start() -> Self {
        Self {
            position: Position::default(),
            middle: 0.5,
        }
    }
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
            magnified: 1.0,
            pairs: Pairs::Apart,
            cuts_margins: false,
            has_sheets: false,
            view: (1.0, 1.0),
            scale: 1.0,
            shapes: vec![Shape::Waiting; pages],
            waiting: pages,
            usual_ratio: USUAL_RATIO,
            usual_width: None,
            bands: vec![Vec::new(); pages],
            margins: vec![Margins::default(); pages],
            skipped: vec![false; pages],
            spans: Vec::new(),
            leaves: Vec::new(),
            position: Position::default(),
            middle: 0.5,
            is_read: false,
            unread_from: None,
            band: 0.0,
            goes_on: false,
        };
        reading.lay_out();
        reading.go_to(position);
        reading
    }

    /// For a document: in a strip its pages stay apart, each as wide as the others.
    pub fn show_sheets(&mut self) {
        self.has_sheets = true;
        self.lay_out();
    }

    /// The same way of showing a new version of the book, with so many pages. The
    /// place and the sizes are to be given again.
    pub fn renewed(&self, pages: usize) -> Self {
        let pages = pages.max(1);
        let mut reading = Self {
            shapes: vec![Shape::Waiting; pages],
            waiting: pages,
            bands: vec![Vec::new(); pages],
            margins: vec![Margins::default(); pages],
            skipped: vec![false; pages],
            unread_from: None,
            position: Position::default(),
            ..self.clone()
        };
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

    /// Where a title has to be, at most, for the reader to be in its part: page by
    /// page, anywhere on the page.
    pub fn place_of_title(&self) -> Position {
        match self.mode {
            Mode::Page => Position {
                page: self.leaf().last(),
                offset: 1.0,
            },
            Mode::Strip => self.locate(self.top() + SHOWN_AT * self.view.1),
        }
    }

    /// The pages in the middle of the window, which are the ones to name: two
    /// when they are side by side.
    pub fn current_pages(&self) -> (usize, usize) {
        let page = match self.mode {
            Mode::Page => return (self.leaf().first, self.leaf().last()),
            Mode::Strip if self.is_at_end() => self.last_page(),
            Mode::Strip => self.locate(self.top() + self.view.1 / 2.0).page,
        };
        (page, page)
    }

    /// The last page that is not skipped.
    fn last_page(&self) -> usize {
        let last = self.page_count() - 1;
        self.skipped
            .iter()
            .rposition(|skipped| !skipped)
            .unwrap_or(last)
    }

    /// The share of the book that was read. It is 1 only once the reader has
    /// come to the very end by reading, and stays near it.
    pub fn progress(&self) -> f64 {
        if self.is_read && self.screens_left() < NEAR_THE_END {
            return 1.0;
        }
        let read = match self.mode {
            Mode::Page => (self.leaf().last() + 1) as f64 / self.page_count() as f64,
            Mode::Strip => (self.top() + self.view.1) / self.length().max(1.0),
        };
        read.clamp(0.0, 0.99)
    }

    /// Whether the reader came to the end by reading, wherever they are now.
    pub fn is_read(&self) -> bool {
        self.is_read
    }

    /// Whether the bottom of the last page is in the window. A size still to
    /// come could push it out, so the answer is no until all are known.
    pub fn is_at_end(&self) -> bool {
        let last = self.last_page();
        match self.mode {
            Mode::Page => {
                self.leaf().holds(last)
                    && self.shapes[last] != Shape::Waiting
                    && self.top() >= self.furthest().1 - ALMOST
            }
            Mode::Strip => {
                self.waiting == 0 && self.top() + self.view.1 >= self.spans[last].1 - ALMOST
            }
        }
    }

    /// To call when the window has not moved for a moment. A chapter that fits
    /// in the window is not read as soon as it opens, but it is after that.
    pub fn rest(&mut self) {
        let fits = self.length() <= self.view.1 + ALMOST
            && (self.mode == Mode::Strip || self.leaves.len() == 1);
        self.read_if(fits && self.is_at_end());
    }

    /// The reader goes on from here. At the end, however it was reached, the
    /// book is read.
    pub fn go_on(&mut self) {
        self.read_if(self.is_at_end());
    }

    fn read_if(&mut self, is_over: bool) {
        self.is_read |= is_over && self.unread_from.is_none();
    }

    /// The reader came in from the chapter after this one, and had stopped at
    /// `place`, or never opened it.
    pub(super) fn come_in_by_the_end(&mut self, place: Position) {
        self.unread_from = Some(self.within(place));
    }

    /// Whether what is above the window is still to be read.
    pub fn is_seen_from_the_end(&self) -> bool {
        self.unread_from.is_some()
    }

    /// The reading goes on from here, wherever it was before.
    pub(super) fn read_from_here(&mut self) {
        self.unread_from = None;
    }

    /// To call after each move.
    fn look_for_place(&mut self) {
        let Some(place) = self.unread_from else {
            return;
        };
        let is_back = match self.mode {
            Mode::Page => self.position.page <= place.page,
            // The sizes still to come would put that place elsewhere.
            Mode::Strip => {
                let lowest = self.start_of(place) + BACK_TO_PLACE * self.view.1;
                self.waiting == 0 && self.top() <= lowest
            }
        };
        if is_back {
            self.unread_from = None;
        }
    }

    /// How many screens are left under this one, to open the next chapter in
    /// time.
    pub fn screens_left(&self) -> f64 {
        match self.mode {
            Mode::Page => (self.leaves.len() - 1 - self.leaf_index()) as f64,
            Mode::Strip => ((self.length() - self.top()) / self.view.1 - 1.0).max(0.0),
        }
    }

    /// How many screens are above this one.
    pub fn screens_read(&self) -> f64 {
        match self.mode {
            Mode::Page => self.leaf_index() as f64,
            Mode::Strip => self.top() / self.view.1,
        }
    }

    /// The width of a strip and how far it can be scrolled, in the same unit.
    pub fn strip_size(&self) -> (f64, f64) {
        (self.column(), (self.length() - self.view.1).max(0.0))
    }

    /// The part of the line that the window shows of a strip.
    pub fn shown_share(&self) -> (f64, f64) {
        let length = self.length().max(1.0);
        let end = (self.top() + self.view.1) / length;
        ((self.top() / length).min(1.0), end.min(1.0))
    }

    /// The height over the width of a page.
    pub fn page_ratio(&self, page: usize) -> f64 {
        match self.shapes[page] {
            Shape::Known { width, height } => height / width,
            Shape::Waiting | Shape::Damaged => self.usual_ratio,
        }
    }

    // The line that shows the progress.

    /// Where a place is on the line, from 0 to 1.
    pub fn share_of(&self, position: Position) -> f64 {
        let share = match self.mode {
            // The middle of the part of the line that stands for this page.
            Mode::Page => (position.page as f64 + 0.5) / self.page_count() as f64,
            Mode::Strip => self.start_of(position) / (self.length() - self.view.1).max(1.0),
        };
        share.clamp(0.0, 1.0)
    }

    /// The place under a point of the line.
    pub fn at_share(&self, share: f64) -> Position {
        let share = share.clamp(0.0, 1.0);
        match self.mode {
            Mode::Page => Position {
                page: ((share * self.page_count() as f64) as usize).min(self.page_count() - 1),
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

    /// Takes what a page showed once decoded: its empty bands, for the steps to
    /// stop there, and its margins.
    pub fn set_drawing(&mut self, page: usize, bands: &[Band], margins: Margins) {
        if let Some(known) = self.bands.get_mut(page) {
            known.clear();
            known.extend_from_slice(bands);
        }
        if let Some(known) = self.margins.get_mut(page)
            && *known != margins
        {
            *known = margins;
            if self.cuts_margins {
                self.lay_out();
            }
        }
    }

    /// Leaves out these pages, and shows all the others.
    pub fn set_skipped(&mut self, pages: &[usize]) {
        let mut skipped = vec![false; self.page_count()];
        for page in pages {
            if let Some(skipped) = skipped.get_mut(*page) {
                *skipped = true;
            }
        }
        // A book always shows something.
        if skipped.contains(&false) && skipped != self.skipped {
            self.skipped = skipped;
            self.lay_out();
        }
    }

    pub fn is_skipped(&self, page: usize) -> bool {
        self.skipped.get(page).is_some_and(|skipped| *skipped)
    }

    /// The pages left out just before and just after what is shown. Page by page,
    /// they leave no line between the others.
    pub fn skipped_around(&self) -> (Option<usize>, Option<usize>) {
        if self.mode == Mode::Strip {
            return (None, None);
        }
        let leaf = self.leaf();
        let is_skipped = |page: &usize| self.is_skipped(*page);
        let before = leaf.first.checked_sub(1).filter(is_skipped);
        (before, Some(leaf.last() + 1).filter(is_skipped))
    }

    /// Whether two pages can be side by side. A strip never has any, nor a
    /// narrow window.
    pub fn set_pairs(&mut self, pairs: Pairs) {
        self.pairs = pairs;
        self.middle = 0.5;
        self.lay_out();
    }

    /// Whether some pages are side by side now.
    pub fn has_pairs(&self) -> bool {
        self.leaves.iter().any(|leaf| leaf.second.is_some())
    }

    /// Cuts the empty borders of the pages. Those of a strip stay: each would
    /// lose another width, and the drawing would break.
    pub fn cut_margins(&mut self, cuts: bool) {
        self.cuts_margins = cuts;
        self.lay_out();
    }

    /// What is cut around a page.
    pub fn margins(&self, page: usize) -> Margins {
        if self.cuts_margins && self.mode == Mode::Page {
            self.margins[page]
        } else {
            Margins::default()
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        // The top of the window can show the last line of a page that is over.
        let page = self.current_pages().0;
        if mode == Mode::Page && page != self.position.page {
            self.position = Position { page, offset: 0.0 };
        }
        self.mode = mode;
        self.middle = 0.5;
        self.lay_out();
        if mode == Mode::Page {
            self.go_to(self.position);
        }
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

    /// Zooms while the point under `(x, y)` stays there: the pointer, or the
    /// middle of the window for a key. A strip never gets wider than the
    /// window.
    pub fn set_zoom(&mut self, zoom: f64, at: (f32, f32)) {
        let zoom = zoom.clamp(ZOOMS.0, ZOOMS.1);
        self.zoom_about(at, |reading| match reading.mode {
            Mode::Page => reading.page_zoom = zoom,
            Mode::Strip => {
                reading.strip_zoom = 1.0;
                reading.strip_zoom = zoom.min(reading.view.0 / reading.column());
            }
        });
    }

    /// Enlarges what is shown so many times, for a moment and over the zoom. A
    /// strip can be wider than the window then.
    pub(super) fn magnify(&mut self, times: f64, at: (f32, f32)) {
        self.magnified = 1.0;
        self.lay_out();
        self.zoom_about(at, |reading| reading.magnified = times);
    }

    /// The same without moving, for a chapter around the one that is read.
    pub(super) fn set_magnified(&mut self, times: f64) {
        self.magnified = times;
        self.lay_out();
    }

    fn zoom_about(&mut self, (x, y): (f32, f32), change: impl FnOnce(&mut Self)) {
        let (x, y) = (f64::from(x) * self.scale, f64::from(y) * self.scale);
        let across = (x - self.left()) / self.width();
        let down = self.locate(self.top() + y - self.unused());
        change(self);
        self.lay_out();
        self.set_top(self.start_of(down) - y + self.unused());
        self.set_left(x - across * self.width());
    }

    // Moving.

    /// Goes to a place, saved or chosen.
    pub fn go_to(&mut self, position: Position) {
        self.position = self.within(position);
        if self.mode == Mode::Page {
            let leaf = self.leaf();
            if leaf.first != self.position.page {
                let offset = if leaf.holds(self.position.page) {
                    self.position.offset
                } else {
                    0.0
                };
                self.position = Position {
                    page: leaf.first,
                    offset,
                };
            }
        }
    }

    /// Moves as little as it takes for a part of a page to show, with a few lines
    /// above it. The part is given as shares of the page: left, top, right, bottom.
    pub(super) fn show(&mut self, page: usize, part: [f32; 4]) {
        if self.mode == Mode::Page && !self.leaf().holds(page) {
            self.go_to(Position { page, offset: 0.0 });
        }
        let cut = self.margins(page);
        let share = |place: f32, before: f32, whole: f32| {
            f64::from((place - before) / whole).clamp(0.0, 1.0)
        };
        let down = |place: f32| {
            let offset = share(place, cut.top, cut.height());
            self.start_of(Position { page, offset })
        };
        let (start, end) = (down(part[1]), down(part[3]));
        let (top, height) = (self.top(), self.view.1);
        if start < top + SHOWN.0 * height || end > top + SHOWN.1 * height {
            self.set_top(start - SHOWN_AT * height);
        }
        if self.width() > self.view.0 && self.mode == Mode::Page {
            let across = |place: f32| {
                self.place_in_leaf(page)
                    + share(place, cut.left, cut.width()) * self.page_size(page).0
            };
            let (from, to) = (across(part[0]), across(part[2]));
            let left = self.left();
            if from + left < 0.0 || to + left > self.view.0 {
                self.set_left(self.view.0 / 2.0 - (from + to) / 2.0);
            }
        }
    }

    /// A place saved in another version of the book can be beyond its end.
    fn within(&self, position: Position) -> Position {
        let offset = if position.offset.is_finite() {
            position.offset.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Position {
            page: position.page.min(self.page_count() - 1),
            offset,
        }
    }

    pub fn is_at_start(&self) -> bool {
        self.position.page == 0
    }

    pub(super) fn anchor(&self) -> Anchor {
        Anchor {
            position: self.position,
            middle: self.middle,
        }
    }

    /// The place of a strip with the top of the window at `top`.
    pub(super) fn anchor_at(&self, top: f64) -> Anchor {
        Anchor {
            position: self.locate(top),
            middle: self.middle,
        }
    }

    pub(super) fn return_to(&mut self, anchor: Anchor) {
        self.position = anchor.position;
        self.middle = anchor.middle;
        self.look_for_place();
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

    /// The top of the next page.
    pub fn next_page(&mut self) -> Step {
        let next = match self.mode {
            Mode::Page => self
                .leaves
                .get(self.leaf_index() + 1)
                .map(|leaf| leaf.first),
            Mode::Strip => Some(self.position.page + 1).filter(|page| *page < self.page_count()),
        };
        let Some(next) = next else {
            return Step::End;
        };
        self.open_page(next, true);
        Step::Moved
    }

    /// The end of the page before, where the reading stopped. In a strip, its
    /// top.
    pub fn previous_page(&mut self) -> Step {
        let previous = match self.mode {
            Mode::Page => self.leaf_index().checked_sub(1),
            Mode::Strip => self.position.page.checked_sub(1),
        };
        let Some(previous) = previous else {
            return Step::Start;
        };
        let page = match self.mode {
            Mode::Page => self.leaves[previous].first,
            Mode::Strip => previous,
        };
        self.open_page(page, self.mode == Mode::Strip);
        Step::Moved
    }

    /// One screen further or back in a page, for the space bar: across one wider
    /// than the window, then down, then to the next.
    pub fn step(&mut self, forward: bool) -> Step {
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
        if forward {
            self.next_page()
        } else {
            self.previous_page()
        }
    }

    /// Where a screen further or back stops in a strip, with the top of the
    /// window at `top`, and whether a space between two drawings is there.
    pub(super) fn step_from(&self, top: f64, forward: bool) -> (f64, bool) {
        let height = self.view.1;
        let margin = |start: f64, end: f64| (end - start).min(SPACE_ABOVE * self.scale);
        let (found, otherwise) = if forward {
            let ideal = top + STEP_TO_SPACE * height;
            let found = self
                .gutters(ideal - STEP_SEARCH * height, ideal)
                .into_iter()
                .map(|(start, end)| (end - margin(start, end)).min(top + height))
                .reduce(f64::max);
            (found, top + STEP * height)
        } else {
            let ideal = top - STEP_TO_SPACE * height;
            let found = self
                .gutters(ideal, ideal + STEP_SEARCH * height)
                .into_iter()
                .map(|(start, end)| end - margin(start, end))
                .filter(|target| *target >= ideal && *target < top)
                .reduce(f64::min);
            (found, top - STEP * height)
        };
        (found.unwrap_or(otherwise), found.is_some())
    }

    /// The spaces between the drawings that end after `top` and start before
    /// `bottom`. One can go on from a page to the next.
    fn gutters(&self, top: f64, bottom: f64) -> Vec<(f64, f64)> {
        struct Run {
            start: f64,
            end: f64,
            rows: u32,
            colour: [u8; 3],
            /// It goes down to the end of its page.
            is_open: bool,
        }
        let mut runs: Vec<Run> = Vec::new();
        let pages = self.pages_between(top, bottom);
        // The start or the end of a space can be on the page around.
        let around = pages.start.saturating_sub(1)..(pages.end + 1).min(self.page_count());
        for page in around.filter(|page| !self.is_skipped(*page)) {
            let (start, end) = self.spans[page];
            let place = |share: f32| start + f64::from(share) * (end - start);
            if let Some(last) = runs.last_mut() {
                // Only the page just above can go on in this one.
                last.is_open &= self.bands[page]
                    .first()
                    .is_some_and(|band| band.start == 0.0);
            }
            for band in &self.bands[page] {
                if let Some(last) = runs.last_mut()
                    && last.is_open
                    && band.start == 0.0
                    && is_near(last.colour, band.colour)
                {
                    last.end = place(band.end);
                    last.rows += band.rows;
                    last.is_open = band.end == 1.0;
                    continue;
                }
                runs.push(Run {
                    start: place(band.start),
                    end: place(band.end),
                    rows: band.rows,
                    colour: band.colour,
                    is_open: band.end == 1.0,
                });
            }
        }
        runs.into_iter()
            .filter(|run| run.rows >= THINNEST_BAND && run.end > top && run.start <= bottom)
            .map(|run| (run.start, run.end))
            .collect()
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
        self.look_for_place();
        self.read_if(beginning && self.is_at_end());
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
    #[cfg(test)]
    pub fn visible(&self) -> Vec<Placed> {
        self.visible_from(self.top())
    }

    /// The pages to load, the most urgent first.
    #[cfg(test)]
    pub fn wanted(&self) -> Vec<Wanted> {
        self.wanted_from(self.top())
    }

    /// The same as [`Reading::visible`] with the top of the window at any
    /// distance from the start of the strip, even before it.
    pub(super) fn visible_from(&self, top: f64) -> Vec<Placed> {
        let top = (top - self.unused()).round();
        self.pages_between(top, top + self.view.1)
            .filter(|page| self.mode == Mode::Strip || !self.is_skipped(*page))
            .map(|page| {
                let (width, height) = self.page_size(page);
                let x = match self.mode {
                    Mode::Strip => self.left() + (self.width() - width) / 2.0,
                    Mode::Page => self.left() + self.place_in_leaf(page),
                };
                let logical = |length: f64| (length / self.scale) as f32;
                Placed {
                    page,
                    x: logical(x.round()),
                    y: logical(self.start_of(Position { page, offset: 0.0 }) - top),
                    width: logical(width),
                    height: logical(height),
                }
            })
            .collect()
    }

    /// How far a page is from the left edge of the two that are side by side.
    fn place_in_leaf(&self, page: usize) -> f64 {
        let leaf = self.leaf();
        let Some(second) = leaf.second else {
            return 0.0;
        };
        let (left, right) = match self.direction {
            Direction::LeftToRight => (leaf.first, second),
            Direction::RightToLeft => (second, leaf.first),
        };
        if page == right {
            self.page_size(left).0
        } else {
            0.0
        }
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
                let index = self.leaf_index();
                let pages = |leaves: Range<usize>| {
                    let leaves = &self.leaves[leaves];
                    match (leaves.first(), leaves.last()) {
                        (Some(first), Some(last)) => first.first..last.last() + 1,
                        _ => 0..0,
                    }
                };
                let count = self.leaves.len();
                (
                    pages((index + 1).min(count)..(index + 3).min(count)),
                    pages(index.saturating_sub(1)..index),
                )
            }
        };
        visible
            .clone()
            .chain(after.filter(|page| !visible.contains(page)))
            .chain(before.rev().filter(|page| !visible.contains(page)))
            .filter(|page| !self.is_skipped(*page))
            .map(|page| {
                let margins = self.margins(page);
                let (width, height) = self.page_size(page);
                let (width, height) = (
                    (width / f64::from(margins.width())).round(),
                    (height / f64::from(margins.height())).round(),
                );
                // A page that is not shown yet starts at its top.
                let above = match self.mode {
                    Mode::Strip => top - self.spans[page].0,
                    Mode::Page if visible.contains(&page) => top + f64::from(margins.top) * height,
                    Mode::Page => 0.0,
                } as i64;
                Wanted {
                    page,
                    width: width as u32,
                    height: height as u32,
                    visible: visible.contains(&page),
                    window: (above, above + self.view.1 as i64),
                }
            })
            .collect()
    }

    fn pages_between(&self, top: f64, bottom: f64) -> Range<usize> {
        match self.mode {
            Mode::Page => self.leaf().first..self.leaf().last() + 1,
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

    /// The reader is now in the next chapter: nobody goes on without the end.
    pub(super) fn finish(&mut self) {
        if self.unread_from.is_some() {
            return;
        }
        self.is_read = true;
        self.position = Position {
            page: self.last_page(),
            offset: 1.0,
        };
    }

    // The arithmetic behind all of it.

    fn lay_out(&mut self) {
        // Both ways of showing a page are ready: going from one to the other asks
        // where the page is in each.
        self.spans.clear();
        self.leaves = self.make_leaves();
        // The exact lengths are added up and each edge is then rounded, so
        // that the rounding never adds up.
        let mut exact = 0.0;
        for page in 0..self.page_count() {
            let start = exact;
            exact += if self.is_skipped(page) {
                SKIPPED_LINE * self.scale
            } else {
                self.strip_page_width(page) * self.ratio(page)
            };
            self.spans.push((f64::round(start), f64::round(exact)));
            if self.has_sheets && page + 1 < self.page_count() {
                exact += BETWEEN_PAGES * self.scale;
            }
        }
    }

    fn make_leaves(&self) -> Vec<Leaf> {
        let is_wide_window = self.view.0 >= self.view.1 * WIDE_WINDOW;
        let pairs = if is_wide_window {
            self.pairs
        } else {
            Pairs::Apart
        };
        let pages = (0..self.page_count()).filter(|page| !self.is_skipped(*page));
        leaves(pages, |page| self.ratio(page) < 1.0, pairs)
    }

    /// The place of the leaf that is shown. That of a skipped page is the next.
    fn leaf_index(&self) -> usize {
        let page = self.position.page;
        let index = self.leaves.partition_point(|leaf| leaf.last() < page);
        index.min(self.leaves.len() - 1)
    }

    fn leaf(&self) -> Leaf {
        self.leaves[self.leaf_index()]
    }

    /// The height over the width of what is shown of a page.
    fn ratio(&self, page: usize) -> f64 {
        let margins = self.margins(page);
        self.page_ratio(page) * f64::from(margins.height()) / f64::from(margins.width())
    }

    /// The width of a strip.
    fn column(&self) -> f64 {
        let window = self.view.0;
        let column = match self.fit {
            Fit::Width => window,
            Fit::Page => {
                let enlarged = match self.usual_width {
                    _ if self.has_sheets => DOCUMENT * self.scale,
                    Some(width) => width * ENLARGED,
                    None => f64::INFINITY,
                };
                (window * COLUMN)
                    .min(enlarged)
                    .max(window.min(NARROWEST_COLUMN * self.scale))
            }
        };
        ((column * self.strip_zoom).min(window) * self.magnified)
            .round()
            .max(1.0)
    }

    fn strip_page_width(&self, page: usize) -> f64 {
        let column = self.column();
        match (self.shapes[page], self.usual_width) {
            (Shape::Known { width, .. }, Some(usual))
                if width < usual * SMALL_PAGE && !self.has_sheets =>
            {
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
        // Two pages side by side have the same height.
        let leaf = self.leaf();
        let pages = if leaf.holds(page) {
            leaf
        } else {
            let index = self.leaves.partition_point(|leaf| leaf.last() < page);
            self.leaves[index.min(self.leaves.len() - 1)]
        };
        let widths: f64 = pages.pages().map(|page| 1.0 / self.ratio(page)).sum();
        let height = match self.fit {
            Fit::Width => self.view.0 / widths,
            Fit::Page => self.view.1.min(self.view.0 / widths),
        } * self.page_zoom
            * self.magnified;
        let width = height / self.ratio(page);
        (width.round().max(1.0), height.round().max(1.0))
    }

    /// The width of what is shown.
    fn width(&self) -> f64 {
        match self.mode {
            Mode::Page => self.leaf().pages().map(|page| self.page_size(page).0).sum(),
            Mode::Strip => self.column(),
        }
    }

    /// The height of what can be scrolled: a page, or all of the strip.
    fn length(&self) -> f64 {
        match self.mode {
            Mode::Page => self.page_size(self.leaf().first).1,
            Mode::Strip => self.spans.last().map_or(0.0, |(_, end)| *end),
        }
    }

    /// The space above a book smaller than the window, which is in the middle of
    /// it unless something follows.
    fn unused(&self) -> f64 {
        if self.mode == Mode::Strip && (self.band > 0.0 || self.goes_on) {
            return 0.0;
        }
        ((self.view.1 - self.length()) / 2.0).max(0.0)
    }

    /// How far the top left corner of the window can go.
    pub(super) fn furthest(&self) -> (f64, f64) {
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
        self.look_for_place();
        self.read_if(distance > 0.0 && self.is_at_end());
        self.top() != before
    }

    /// Where the left edge of the pages is in the window.
    fn left(&self) -> f64 {
        let width = self.width();
        if self.magnified != 1.0 {
            // What is under the pointer stays there, next to an edge too.
            return self.view.0 / 2.0 - self.middle * width;
        }
        if width <= self.view.0 {
            return (self.view.0 - width) / 2.0;
        }
        (self.view.0 / 2.0 - self.middle * width).clamp(-self.furthest().0, 0.0)
    }

    fn set_left(&mut self, left: f64) {
        let width = self.width();
        if self.magnified != 1.0 {
            self.middle = (self.view.0 / 2.0 - left) / width;
        } else if width > self.view.0 {
            let left = left.clamp(-self.furthest().0, 0.0);
            self.middle = (self.view.0 / 2.0 - left) / width;
        }
    }

    /// The distance from the top of the content to a place in it.
    pub(super) fn start_of(&self, position: Position) -> f64 {
        let page = position.page.min(self.page_count() - 1);
        match self.mode {
            Mode::Page => position.offset * self.length(),
            Mode::Strip => self.spans[page].0 + position.offset * self.page_size(page).1,
        }
    }

    /// The place at this distance from the top. The space under a page belongs
    /// to it, so an offset can be over 1.
    pub(super) fn locate(&self, distance: f64) -> Position {
        if self.mode == Mode::Page {
            return Position {
                page: self.leaf().first,
                offset: distance / self.length(),
            };
        }
        let after = self.spans.partition_point(|(start, _)| *start <= distance);
        let page = after.saturating_sub(1);
        Position {
            page,
            offset: (distance - self.spans[page].0) / self.page_size(page).1,
        }
    }
}

#[cfg(test)]
mod tests;
