//! Where the pages are in the window, and what moving through the book does.
//!
//! The only thing remembered is a [`Position`]: a page, and how far down it
//! the top of the window is. Everything in pixels follows from it. So nothing
//! jumps when the size of a page arrives late, when the window changes size or
//! when the mode changes.
//!
//! Lengths are in logical pixels. Page counts are small, but a strip is
//! millions of pixels long, more than an `f32` can place to the pixel.

use super::{Direction, Fit, Mode, Position};
use crate::picture::PageSize;

/// Height over width of a page whose size is not known yet.
const USUAL_RATIO: f64 = 1.5;
/// How much of the window one step moves: a bit of the previous screen stays,
/// so the eye finds its line again.
const STEP: f64 = 0.9;
/// The width of a strip that does not fill the window, relative to its height.
const COLUMN: f64 = 0.75;
/// No column is narrower than this, unless the window is.
const NARROWEST_COLUMN: f64 = 360.0;
const ZOOMS: (f64, f64) = (0.2, 5.0);
/// How far the pages are loaded ahead and behind, in heights of the window.
const AHEAD: f64 = 2.0;
const BEHIND: f64 = 1.0;
/// A pixel lost to rounding does not keep a book from being finished.
const ALMOST: f64 = 1.0;

/// A page in the window. The edges sit on whole pixels of the screen, and two
/// joined pages share theirs: no thin line shows between them.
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

#[derive(Debug, Clone)]
pub struct Reading {
    mode: Mode,
    direction: Direction,
    fit: Fit,
    zoom: f64,
    /// The space between two pages of a strip.
    gap: f64,
    view: (f64, f64),
    /// Real pixels in a logical one.
    scale: f64,
    /// Height over width of each page, once known.
    ratios: Vec<Option<f64>>,
    unknown: usize,
    /// Stands for the ratios that are not known.
    usual_ratio: f64,
    /// Where each page of the strip starts, and where the last one ends.
    tops: Vec<f64>,
    position: Position,
    /// What is in the middle of the window, as a share of the page's width.
    middle: f64,
}

impl Reading {
    /// A book of `pages` pages, opened at `position`.
    pub fn new(pages: usize, mode: Mode, direction: Direction, position: Position) -> Self {
        let mut reading = Self {
            mode,
            direction,
            fit: Fit::Page,
            zoom: 1.0,
            gap: 0.0,
            view: (1.0, 1.0),
            scale: 1.0,
            ratios: vec![None; pages.max(1)],
            unknown: pages.max(1),
            usual_ratio: USUAL_RATIO,
            tops: Vec::new(),
            position: Position::default(),
            middle: 0.5,
        };
        reading.go_to(position);
        reading.lay_out();
        reading
    }

    pub fn page_count(&self) -> usize {
        self.ratios.len()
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

    pub fn zoom(&self) -> f64 {
        self.zoom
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

    /// The share of the book behind the reader. It is 1 only at the very end.
    pub fn progress(&self) -> f64 {
        if self.is_at_end() {
            return 1.0;
        }
        let read = match self.mode {
            Mode::Page => (self.position.page + 1) as f64 / self.page_count() as f64,
            Mode::Strip => (self.top() + self.view.1) / self.content().1,
        };
        read.clamp(0.0, 0.99)
    }

    /// Whether the bottom of the last page is in the window. A size still to
    /// come could push it out, so the answer is no until all are known.
    pub fn is_at_end(&self) -> bool {
        let last = self.page_count() - 1;
        let sizes_known = match self.mode {
            Mode::Page => self.position.page == last && self.ratios[last].is_some(),
            Mode::Strip => self.unknown == 0,
        };
        sizes_known && self.top() >= self.furthest().1 - ALMOST
    }

    // What changes the layout. The place in the book stays.

    pub fn set_view(&mut self, width: f32, height: f32, scale: f32) {
        self.view = (f64::from(width).max(1.0), f64::from(height).max(1.0));
        self.scale = f64::from(scale).max(0.1);
        self.lay_out();
    }

    /// Takes the sizes that were read, `None` for a page that cannot be: it
    /// keeps a usual size, with a message inside.
    pub fn set_sizes(&mut self, sizes: impl IntoIterator<Item = (usize, Option<PageSize>)>) {
        for (page, size) in sizes {
            let ratio = size.map_or(USUAL_RATIO, |size| {
                f64::from(size.height) / f64::from(size.width.max(1))
            });
            if let Some(known) = self.ratios.get_mut(page)
                && known.replace(ratio).is_none()
            {
                self.unknown -= 1;
            }
        }
        let mut known: Vec<f64> = self.ratios.iter().copied().flatten().collect();
        if !known.is_empty() {
            let middle = known.len() / 2;
            self.usual_ratio = *known.select_nth_unstable_by(middle, f64::total_cmp).1;
        }
        self.lay_out();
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
        self.zoom = 1.0;
        self.middle = 0.5;
        self.lay_out();
    }

    pub fn set_gap(&mut self, gap: f32) {
        self.gap = f64::from(gap).max(0.0);
        self.lay_out();
    }

    /// Zooms while the point under `(x, y)` stays there: the pointer, or the
    /// middle of the window for a key.
    pub fn set_zoom(&mut self, zoom: f64, (x, y): (f32, f32)) {
        let (x, y) = (f64::from(x), f64::from(y));
        let across = (x - self.left()) / self.content().0;
        let down = self.locate(self.top() + y);

        self.zoom = zoom.clamp(ZOOMS.0, ZOOMS.1);
        self.lay_out();

        self.set_top(self.start_of(down) - y);
        self.set_left(x - across * self.content().0);
    }

    // Moving.

    /// Goes to a page, a bookmark or a saved place.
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

    /// Moves down, or up when `distance` is negative. False when the edge of
    /// the page or of the strip was already reached.
    pub fn scroll_by(&mut self, distance: f32) -> bool {
        let before = self.top();
        self.set_top(before + f64::from(distance));
        self.top() != before
    }

    /// Shows more of the right of a zoomed page, or of its left when `distance`
    /// is negative. False when that edge was already reached.
    pub fn pan_by(&mut self, distance: f32) -> bool {
        let before = self.left();
        self.set_left(before - f64::from(distance));
        self.left() != before
    }

    /// One screen further, for the space bar: across a page wider than the
    /// window, then down, then to the next page.
    pub fn advance(&mut self) -> Step {
        self.step(true)
    }

    /// One screen back, the exact opposite.
    pub fn back(&mut self) -> Step {
        self.step(false)
    }

    pub fn next_page(&mut self) -> Step {
        if self.position.page + 1 >= self.page_count() {
            return Step::End;
        }
        self.open_page(self.position.page + 1, true);
        Step::Moved
    }

    pub fn previous_page(&mut self) -> Step {
        if self.position.page == 0 {
            return Step::Start;
        }
        self.open_page(self.position.page - 1, true);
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
            (Mode::Strip, _) => self.step(forward),
            (Mode::Page, true) => self.next_page(),
            (Mode::Page, false) => self.previous_page(),
        }
    }

    fn step(&mut self, forward: bool) -> Step {
        let sign = if forward { 1.0 } else { -1.0 };
        let (width, height) = (self.view.0 as f32, self.view.1 as f32);
        let step = STEP as f32 * sign as f32;
        let edge = if forward { Step::End } else { Step::Start };

        if self.mode == Mode::Strip {
            let moved = self.scroll_by(height * step);
            return if moved { Step::Moved } else { edge };
        }

        let across = if self.direction == Direction::LeftToRight {
            width * step
        } else {
            -width * step
        };
        if self.pan_by(across) {
            return Step::Moved;
        }
        if self.scroll_by(height * step) {
            self.middle = self.side(forward);
            return Step::Moved;
        }
        let page = self.position.page;
        if forward && page + 1 < self.page_count() {
            self.open_page(page + 1, true);
        } else if !forward && page > 0 {
            self.open_page(page - 1, false);
        } else {
            return edge;
        }
        Step::Moved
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
        let top = self.top();
        self.pages_between(top, top + self.view.1)
            .map(|page| self.place(page, top))
            .collect()
    }

    /// The pages to load, the most urgent first.
    pub fn wanted(&self) -> Vec<Wanted> {
        let top = self.top();
        let bottom = top + self.view.1;
        let on_screen = self.pages_between(top, bottom);
        let last = self.page_count() - 1;
        let (after, before) = match self.mode {
            Mode::Strip => (
                self.pages_between(bottom, bottom + AHEAD * self.view.1),
                self.pages_between(top - BEHIND * self.view.1, top),
            ),
            Mode::Page => {
                let page = self.position.page;
                (
                    (page + 1).min(last + 1)..(page + 3).min(last + 1),
                    page.saturating_sub(1)..page,
                )
            }
        };
        let visible = on_screen.clone();
        on_screen
            .clone()
            .chain(after.filter(|page| *page >= on_screen.end))
            .chain(before.rev().filter(|page| *page < on_screen.start))
            .map(|page| {
                let (width, height) = self.page_size(page);
                let pixels = |length: f64| (length * self.scale).round().max(1.0) as u32;
                Wanted {
                    page,
                    width: pixels(width),
                    height: pixels(height),
                    visible: visible.contains(&page),
                }
            })
            .collect()
    }

    fn pages_between(&self, top: f64, bottom: f64) -> std::ops::Range<usize> {
        match self.mode {
            Mode::Page => self.position.page..self.position.page + 1,
            Mode::Strip => {
                let ends = &self.tops[1..];
                let first = ends.partition_point(|end| *end <= top.max(0.0));
                let starts = &self.tops[..self.page_count()];
                let after = starts.partition_point(|start| *start < bottom);
                first.min(after)..after
            }
        }
    }

    fn place(&self, page: usize, top: f64) -> Placed {
        let (width, height) = self.page_size(page);
        let start = match self.mode {
            Mode::Page => 0.0,
            Mode::Strip => self.tops[page],
        };
        let unused = (self.view.1 - self.content().1).max(0.0) / 2.0;
        let snap = |length: f64| (length * self.scale).round() / self.scale;
        let (left, up) = (snap(self.left()), snap(start - top + unused));
        Placed {
            page,
            x: left as f32,
            y: up as f32,
            width: (snap(self.left() + width) - left) as f32,
            height: (snap(start - top + unused + height) - up) as f32,
        }
    }

    // The arithmetic behind all of it.

    fn lay_out(&mut self) {
        self.tops.clear();
        self.tops.push(0.0);
        if self.mode == Mode::Page {
            return;
        }
        let mut top = 0.0;
        for page in 0..self.page_count() {
            top += self.page_size(page).1 + self.gap;
            self.tops.push(top);
        }
    }

    fn page_size(&self, page: usize) -> (f64, f64) {
        let ratio = self.ratios[page].unwrap_or(self.usual_ratio);
        let (view_width, view_height) = self.view;
        let width = match (self.mode, self.fit) {
            (_, Fit::Width) => view_width,
            (Mode::Page, Fit::Page) => view_width.min(view_height / ratio),
            (Mode::Strip, Fit::Page) => {
                view_width.min((view_height * COLUMN).max(NARROWEST_COLUMN))
            }
        } * self.zoom;
        (width, width * ratio)
    }

    /// The size of all that can be scrolled.
    fn content(&self) -> (f64, f64) {
        match self.mode {
            Mode::Page => self.page_size(self.position.page),
            Mode::Strip => (self.page_size(0).0, self.tops[self.page_count()] - self.gap),
        }
    }

    /// How far the top left corner of the window can go.
    fn furthest(&self) -> (f64, f64) {
        let (width, height) = self.content();
        (
            (width - self.view.0).max(0.0),
            (height - self.view.1).max(0.0),
        )
    }

    fn top(&self) -> f64 {
        self.start_of(self.position).clamp(0.0, self.furthest().1)
    }

    fn set_top(&mut self, top: f64) {
        self.position = self.locate(top.clamp(0.0, self.furthest().1));
    }

    /// Where the left edge of the pages is in the window.
    fn left(&self) -> f64 {
        let width = self.content().0;
        if width <= self.view.0 {
            return (self.view.0 - width) / 2.0;
        }
        (self.view.0 / 2.0 - self.middle * width).clamp(-self.furthest().0, 0.0)
    }

    fn set_left(&mut self, left: f64) {
        let width = self.content().0;
        if width > self.view.0 {
            let left = left.clamp(-self.furthest().0, 0.0);
            self.middle = (self.view.0 / 2.0 - left) / width;
        }
    }

    /// The distance from the top of the content to a place in it.
    fn start_of(&self, position: Position) -> f64 {
        let start = match self.mode {
            Mode::Page => 0.0,
            Mode::Strip => self.tops[position.page],
        };
        start + position.offset * self.page_size(position.page).1
    }

    /// The place at this distance from the top. The space under a page belongs
    /// to it, so an offset can be a little over 1.
    fn locate(&self, distance: f64) -> Position {
        let page = match self.mode {
            Mode::Page => self.position.page,
            Mode::Strip => {
                self.tops[1..self.page_count()].partition_point(|start| *start <= distance)
            }
        };
        let start = match self.mode {
            Mode::Page => 0.0,
            Mode::Strip => self.tops[page],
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

    /// The strip column is 600 wide in this window.
    #[test]
    fn a_strip_joins_its_pages() {
        let strip = reading(Mode::Strip, &[(800, 400), (400, 200), (800, 8_000)]);
        assert_eq!(
            strip.visible(),
            [
                Placed {
                    page: 0,
                    x: 200.0,
                    y: 0.0,
                    width: 600.0,
                    height: 300.0
                },
                Placed {
                    page: 1,
                    x: 200.0,
                    y: 300.0,
                    width: 600.0,
                    height: 300.0
                },
                Placed {
                    page: 2,
                    x: 200.0,
                    y: 600.0,
                    width: 600.0,
                    height: 6_000.0
                },
            ]
        );
    }

    #[test]
    fn joined_pages_share_a_whole_pixel_at_every_scale_and_place() {
        let mut strip = reading(Mode::Strip, &[(800, 333); 40]);
        for scale in [1.0, 1.25, 1.5, 1.6] {
            strip.set_view(777.0, 555.0, scale);
            for _ in 0..50 {
                strip.scroll_by(13.7);
                let pages = strip.visible();
                for pair in pages.windows(2) {
                    let edge = (pair[0].y + pair[0].height) * scale;
                    assert!((edge - pair[1].y * scale).abs() < 0.01, "a gap at {scale}");
                    assert!(
                        (edge - edge.round()).abs() < 0.01,
                        "a blurred edge at {scale}"
                    );
                }
            }
            strip.go_to(Position::default());
        }
    }

    #[test]
    fn a_size_that_arrives_late_does_not_move_the_page_being_read() {
        let mut strip = Reading::new(100, Mode::Strip, Direction::LeftToRight, at(50, 0.25));
        strip.set_view(VIEW.0, VIEW.1, 1.0);
        let before = strip.visible()[0];

        strip.set_sizes((0..50).map(|page| (page, size(800, 12_000))));
        strip.set_sizes([(50, size(800, 1_200)), (99, None)]);

        assert_eq!(strip.visible()[0], before);
        assert_eq!(strip.position(), at(50, 0.25));
    }

    #[test]
    fn the_place_survives_the_window_the_zoom_and_the_mode() {
        let mut book = reading(Mode::Strip, &[(800, 4_000); 10]);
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
        let mut book = reading(Mode::Strip, &[(600, 1_000); 5]);
        book.go_to(at(1, 0.9));
        book.set_mode(Mode::Page);
        assert_eq!(book.position(), at(2, 0.0));
    }

    /// A space between the pages must not hold the reader back.
    #[test]
    fn small_moves_cross_the_space_between_two_pages_both_ways() {
        let mut strip = reading(Mode::Strip, &[(600, 1_000); 3]);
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
    fn the_zoom_keeps_the_point_under_the_pointer() {
        for mode in [Mode::Strip, Mode::Page] {
            let mut book = reading(mode, &[(800, 1_200); 6]);
            book.set_fit(Fit::Width);
            book.scroll_by(300.0);
            let point = |book: &Reading| {
                let page = book.visible()[0];
                (
                    (700.0 - page.x) / page.width,
                    (500.0 - page.y) / page.height,
                )
            };
            let before = point(&book);
            for zoom in [1.5, 3.0, 1.2] {
                book.set_zoom(zoom, (700.0, 500.0));
                let after = point(&book);
                assert!((after.0 - before.0).abs() < 0.01, "{mode:?} {zoom}");
                assert!((after.1 - before.1).abs() < 0.01, "{mode:?} {zoom}");
            }
        }
    }

    #[test]
    fn a_page_is_shown_whole_or_as_wide_as_the_window() {
        let mut book = reading(Mode::Page, &[(800, 1_600), (1_600, 800)]);
        let page = book.visible()[0];
        assert_eq!(
            (page.x, page.y, page.width, page.height),
            (300.0, 0.0, 400.0, 800.0)
        );

        book.set_fit(Fit::Width);
        let page = book.visible()[0];
        assert_eq!((page.width, page.height), (1_000.0, 2_000.0));

        book.next_page();
        let page = book.visible()[0];
        assert_eq!((page.y, page.height), (150.0, 500.0), "centred");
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
        let mut book = reading(Mode::Page, &[(1_000, 800), (1_000, 800)]);
        book.set_direction(Direction::RightToLeft);
        book.set_zoom(2.0, (500.0, 400.0));
        book.next_page();
        book.previous_page();
        assert_eq!((book.visible()[0].x, book.visible()[0].y), (-1_000.0, 0.0));

        let mut corners = Vec::new();
        while book.position().page == 0 {
            book.advance();
            let page = book.visible()[0];
            corners.push((page.x, page.y));
        }
        assert_eq!(
            corners,
            [
                (-100.0, 0.0),
                (0.0, 0.0),
                (-1_000.0, -720.0),
                (-100.0, -720.0),
                (0.0, -720.0),
                (-1_000.0, -800.0),
                (-100.0, -800.0),
                (0.0, -800.0),
                (-1_000.0, 0.0),
            ]
        );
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
    }

    #[test]
    fn a_book_is_finished_only_when_every_size_is_known() {
        let mut strip = Reading::new(2, Mode::Strip, Direction::LeftToRight, at(1, 1.0));
        strip.set_view(VIEW.0, VIEW.1, 1.0);
        assert!(strip.progress() < 1.0);
        strip.set_sizes([(0, size(600, 600)), (1, None)]);
        assert_eq!(strip.progress(), 1.0);
        assert_eq!(strip.current_page(), 1);
    }

    #[test]
    fn a_chapter_shorter_than_the_window_is_centred_and_finished() {
        let mut strip = reading(Mode::Strip, &[(600, 200)]);
        assert_eq!(strip.visible()[0].y, 300.0);
        assert_eq!(strip.progress(), 1.0);
        assert_eq!(strip.advance(), Step::End);
        assert_eq!(strip.back(), Step::Start);
    }

    #[test]
    fn only_the_pages_near_the_window_are_wanted_and_the_visible_ones_first() {
        let mut strip = reading(Mode::Strip, &[(600, 700); 1_000]);
        strip.go_to(at(500, 0.0));
        let wanted = strip.wanted();
        let pages: Vec<usize> = wanted.iter().map(|wanted| wanted.page).collect();
        assert_eq!(pages, [500, 501, 502, 503, 499, 498]);
        assert_eq!(wanted.iter().filter(|page| page.visible).count(), 2);

        let mut book = reading(Mode::Page, &[(600, 700); 10]);
        book.set_view(600.0, 700.0, 2.0);
        assert_eq!(book.wanted()[0].width, 1_200, "in pixels of the screen");
        for (page, expected) in [(0, vec![0, 1, 2]), (5, vec![5, 6, 7, 4]), (9, vec![9, 8])] {
            book.go_to(at(page, 0.0));
            let pages: Vec<usize> = book.wanted().iter().map(|wanted| wanted.page).collect();
            assert_eq!(pages, expected);
        }
    }

    #[test]
    fn a_saved_place_that_makes_no_sense_is_brought_back_in_the_book() {
        let mut book = reading(Mode::Strip, &[(600, 700); 3]);
        for (position, expected) in [
            (at(99, 0.5), at(2, 0.5)),
            (at(1, f64::NAN), at(1, 0.0)),
            (at(1, -4.0), at(1, 0.0)),
        ] {
            book.go_to(position);
            assert_eq!(book.position(), expected);
        }
        assert_eq!(
            Reading::new(0, Mode::Page, Direction::LeftToRight, at(3, 0.0)).page_count(),
            1
        );
    }

    /// Ten thousand very long pages: 180 million pixels.
    #[test]
    fn the_end_of_a_huge_strip_is_still_placed_to_the_pixel() {
        let mut strip = reading(Mode::Strip, &[(600, 18_000); 10_000]);
        strip.go_to(at(9_999, 0.5));
        let before = strip.visible()[0].y;
        strip.scroll_by(1.0);
        assert_eq!(strip.visible()[0].y, before - 1.0);
    }
}
