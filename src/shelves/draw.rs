//! The drawing of the shelves, and the pointer over them.
//!
//! Inside a layer, iced draws rectangles, then shapes, then pictures, then
//! text, whatever the order they are given in. What goes over a cover is in a
//! layer of its own.

use super::foot;
use super::plan::{
    AFTER_NUMBER, BOARD, BOARD_MARGIN, BOARD_SHADOW, FIRST_BOOK, Hole, Lost, RIBBON_ABOVE, Row,
    Run, SERIES_ON_COVER, SPINE_FOOT, Standing, TITLE_LINE, UPRIGHT_LINE, Words, cover_words_size,
    words_size,
};
use super::{Message, Shelf, Shelves, Spot, Target};
use crate::i18n::t;
use crate::library::{Book, Presence};
use crate::tab_order::focus_ring;
use crate::wording;
use colony_ui::Typography;
use colony_ui::fonts::glyph_font;
use colony_ui::theme::{ColorExt, Palette, contrast_ratio, is_high_contrast};
use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{Quad, Style};
use iced::advanced::text::{self, Renderer as _, Text};
use iced::advanced::widget::Tree;
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget, mouse};
use iced::alignment::Vertical;
use iced::border::Radius;
use iced::gradient::Linear;
use iced::time::Instant;
use iced::widget::canvas;
use iced::{
    Border, Color, Element, Event, Font, Gradient, Length, Pixels, Point, Radians, Rectangle,
    Renderer, Size, Vector,
};
use std::f32::consts::{FRAC_PI_2, PI};
use std::ffi::OsStr;

/// For words on one line. iced cuts them after each letter without an end.
const ONE_LINE: Size = Size::new(10_000.0, 1_000.0);
/// How far a book comes out of its row.
pub const RISE_BY: f32 = 8.0;
const LABEL: u16 = 13;
/// How much of the space above the first shelf the header leaves free.
pub const HEADER_EDGE: f32 = 12.0;
/// The height of a line on a cover, next to the size of its letters.
const LINE: f32 = 1.25;
/// The wood of the boards, the same whatever the theme, but darker at night.
const WOOD: Color = Color::from_rgb8(0xa9, 0x84, 0x5d);
const WOOD_AT_NIGHT: Color = Color::from_rgb8(0x76, 0x5a, 0x3e);
/// The paper around a new book, and what is printed on it: the same whatever
/// the theme.
const PAPER: Color = Color::from_rgb8(0xf7, 0xf2, 0xe6);
const ON_PAPER: Color = Color::from_rgb8(0x3a, 0x2f, 0x2a);
const ARROW: Size = Size::new(18.0, 44.0);
/// The line that shows how far down the shelves are.
const SCROLLBAR: f32 = 4.0;
/// How far a card is from what is in it.
const CARD_PADDING: f32 = 10.0;

/// The shelves, over the whole place they are given. `has_keyboard` is false
/// while a button has it.
pub fn shelves<'a, M: 'a>(
    shelves: &'a Shelves,
    typo: Typography,
    now: Instant,
    has_keyboard: bool,
    message: fn(Message) -> M,
) -> Element<'a, M> {
    Element::new(ShelfView {
        shelves,
        typo,
        now,
        has_keyboard,
        message,
    })
}

struct ShelfView<'a, M> {
    shelves: &'a Shelves,
    typo: Typography,
    now: Instant,
    has_keyboard: bool,
    message: fn(Message) -> M,
}

/// The name above a run, which is a button for a series.
pub fn label_bounds(row: &Row, run: &Run, unit: f32) -> Rectangle {
    let height = colony_ui::sz(LABEL) * 1.3;
    // The letters of the interface font are 0.6 wide.
    let width = run.label.chars().count() as f32 * colony_ui::sz(LABEL) * 0.62;
    Rectangle::new(
        // The first ones line up with the name of the program.
        Point::new(run.x - FIRST_BOOK * unit + 2.0, row.label_top),
        Size::new(width, height),
    )
}

/// The arrows at the ends of a run that has more books, with their direction.
pub fn arrows(row: &Row, run: &Run, margin: f32) -> impl Iterator<Item = (bool, Rectangle)> {
    let y = row.base - 58.0 - ARROW.height / 2.0;
    let before = (run.visible.start > 0).then(|| {
        let x = (run.x - ARROW.width - 1.0).max(margin - ARROW.width);
        (false, Rectangle::new(Point::new(x, y), ARROW))
    });
    let after = (run.visible.end < run.all.len()).then(|| {
        let x = run.x + run.width + 1.0;
        (true, Rectangle::new(Point::new(x, y), ARROW))
    });
    // The spines of the first shelf that do not show are in the runs below, and
    // the books of a series are all there, in volumes or on the next shelf.
    let can_move = matches!(
        run.shelf,
        Shelf::Alone | Shelf::Novels(_) | Shelf::Documents(_)
    ) && !run.goes_on;
    before.into_iter().chain(after).filter(move |_| can_move)
}

fn mix(from: Color, to: Color, share: f32) -> Color {
    let channel = |from: f32, to: f32| from + (to - from) * share;
    Color {
        r: channel(from.r, to.r),
        g: channel(from.g, to.g),
        b: channel(from.b, to.b),
        a: channel(from.a, to.a),
    }
}

/// The colour of a book that is not there.
fn grey() -> Color {
    mix(Palette::TEXT_DIM(), Palette::BG_PRIMARY(), 0.85)
}

/// Words that stay legible on it.
fn on_grey() -> Color {
    let wanted = if is_high_contrast() { 7.0 } else { 4.5 };
    let (from, to) = (Palette::TEXT_MUTED(), Palette::TEXT_PRIMARY());
    (0..=10)
        .map(|step| mix(from, to, step as f32 / 10.0))
        .find(|words| contrast_ratio(*words, grey()) >= wanted)
        .unwrap_or(to)
}

/// The outline of a book whose file is gone.
fn dashed(frame: &mut canvas::Frame, bounds: Rectangle, radius: f32) {
    let inside = bounds.shrink(0.75);
    let outline = canvas::Path::rounded_rectangle(inside.position(), inside.size(), radius.into());
    let stroke = canvas::Stroke {
        line_dash: canvas::LineDash {
            segments: &[4.0, 3.0],
            offset: 0,
        },
        ..canvas::Stroke::default()
            .with_color(on_grey())
            .with_width(1.5)
    };
    frame.stroke(&outline, stroke);
}

/// `color`, darker until white is legible on it.
fn under_white(color: Color) -> Color {
    (0..=10)
        .map(|step| mix(color, Color::BLACK, step as f32 / 10.0))
        .find(|color| contrast_ratio(Color::WHITE, *color) >= 4.5)
        .unwrap_or(Color::BLACK)
}

/// The colours of a book.
struct Tones {
    full: Color,
    /// For a book that is not read yet: closer to the background.
    pale: Color,
    /// The words on the pale colour.
    on_pale: Color,
}

impl Tones {
    fn new(colour: Option<[u8; 3]>) -> Self {
        let background = Palette::BG_PRIMARY();
        let full = colour.map_or_else(
            || under_white(Palette::TEXT_MUTED()),
            |[red, green, blue]| Color::from_rgb8(red, green, blue),
        );
        let pale = mix(
            full,
            background,
            if background.is_light() { 0.55 } else { 0.62 },
        );
        let end = if pale.is_light() {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let wanted = if is_high_contrast() { 7.0 } else { 4.5 };
        let on_pale = (0..=10)
            .map(|step| mix(full, end, step as f32 / 10.0))
            .find(|words| contrast_ratio(*words, pale) >= wanted)
            .unwrap_or(end);
        Self {
            full,
            pale,
            on_pale,
        }
    }
}

/// The colour of a book bound in cloth, among those of the approved drawing. It
/// goes with the name of its file or of its series, so it never changes.
fn cloth(name: &OsStr) -> [u8; 3] {
    const CLOTHS: [[u8; 3]; 7] = [
        [0x2f, 0x4a, 0x66],
        [0x4a, 0x6b, 0x57],
        [0x9b, 0x4a, 0x5a],
        [0x6d, 0x5a, 0x8c],
        [0x2f, 0x75, 0xa8],
        [0xa8, 0x55, 0x3e],
        [0x66, 0x71, 0x3f],
    ];
    let sum = crc32fast::hash(name.as_encoded_bytes());
    CLOTHS[sum as usize % CLOTHS.len()]
}

struct Painter<'a> {
    shelves: &'a Shelves,
    typo: Typography,
    now: Instant,
    /// From the content of the shelves to the window.
    offset: Vector,
    bounds: Rectangle,
}

fn plain(bounds: Rectangle, radius: impl Into<Radius>) -> Quad {
    Quad {
        bounds,
        border: Border::default().rounded(radius),
        ..Quad::default()
    }
}

/// Whether all these books are gone from the disk.
fn is_gone(books: &[Book]) -> bool {
    let mut books = books.iter();
    books.all(|book| book.presence == Presence::Missing)
}

/// Whether these books are read, without those that are gone.
fn is_read(books: &[Book]) -> bool {
    let mut books = books
        .iter()
        .filter(|book| book.presence != Presence::Missing);
    books.all(|book| book.progress.finished)
}

/// Where chapters are lacking in a volume: a notch above its words.
fn hole_bounds(volume: Rectangle, free: f32, hole: &Hole, unit: f32) -> Rectangle {
    let width = (volume.width * (hole.across.end - hole.across.start)).max(4.0 * unit);
    let x = (volume.x + volume.width * hole.across.start).min(volume.x + volume.width - width);
    Rectangle {
        x: x.round(),
        y: volume.y,
        width: width.round(),
        height: (free - 6.0 * unit).max(12.0 * unit).round(),
    }
}

impl Painter<'_> {
    fn unit(&self) -> f32 {
        self.shelves.plan.unit
    }

    /// The book of a standing, with its series.
    fn book(&self, standing: &Standing) -> Option<&Book> {
        let (series, index) = self.shelves.library.find(standing.id)?;
        Some(&series.books[index])
    }

    /// A run is one colour, so that what is read shows at a glance. Books that
    /// stand alone have their own.
    fn tones(&self, run: &Run, book: &Book) -> Tones {
        let series = self.shelves.library.find(book.id);
        let series = series.map(|(series, _)| series);
        let series = series.filter(|series| !series.is_alone());
        let colour = match (&run.shelf, series) {
            (Shelf::Series(_), Some(series)) => series.books.iter().find_map(|book| book.colour),
            _ => book.colour,
        };
        // Without a cover, a novel still has a colour.
        let colour = colour.or_else(|| {
            let own = || book.path.file_name().unwrap_or_default();
            let name = series.map_or_else(own, |series| OsStr::new(&series.name));
            (book.is_novel || book.is_document).then(|| cloth(name))
        });
        Tones::new(colour)
    }

    /// Whether a search leaves this book out.
    fn is_left_out(&self, book: &Book) -> bool {
        self.shelves
            .query()
            .is_some_and(|query| !query.trim().is_empty())
            && !self.shelves.matches.contains(&book.id)
    }

    fn words(
        &self,
        renderer: &mut Renderer,
        content: String,
        at: Point,
        (size, font, color): (f32, Font, Color),
        (align_x, bounds): (text::Alignment, Size),
    ) {
        renderer.fill_text(
            Text {
                content,
                bounds,
                size: Pixels(size),
                line_height: text::LineHeight::default(),
                font,
                align_x,
                align_y: Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::WordOrGlyph,
            },
            at,
            color,
            self.bounds,
        );
    }

    fn board(&self, renderer: &mut Renderer, base: f32) {
        let y = base + self.offset.y;
        let board = Rectangle {
            x: self.bounds.x + BOARD_MARGIN,
            y,
            width: (self.bounds.width - 2.0 * BOARD_MARGIN).max(1.0),
            height: BOARD,
        };
        let shadow = Rectangle {
            y: y + BOARD,
            height: BOARD_SHADOW,
            ..board
        };
        let (wood, shade) = wood();
        renderer.fill_quad(plain(shadow, 0.0), shade);
        renderer.fill_quad(plain(board, 0.0), wood);
    }

    fn row(&self, renderer: &mut Renderer, row: &Row) {
        self.board(renderer, row.base);
        let is_first = std::ptr::eq(row, &self.shelves.plan.rows[0]);
        if is_first && self.shelves.finds_nothing() {
            self.words(
                renderer,
                t("search_nothing").to_string(),
                Point::new(BOARD_MARGIN + 2.0, row.label_top) + self.offset,
                (
                    self.typo.sz(LABEL),
                    self.typo.regular,
                    Palette::TEXT_PRIMARY(),
                ),
                (text::Alignment::Left, ONE_LINE),
            );
        }
        for run in &row.runs {
            if !is_first || !self.shelves.finds_nothing() {
                self.label(renderer, row, run);
            }
            for (place, _) in &run.gaps {
                self.gap(renderer, *place + self.offset);
            }
            for standing in run.books.iter().filter(|standing| !standing.facing) {
                if standing.is_volume() {
                    self.volume(renderer, run, standing);
                } else {
                    self.spine(renderer, run, standing);
                }
            }
        }
        self.spine_words(renderer, row);
        for run in &row.runs {
            for standing in run.books.iter().filter(|standing| standing.facing) {
                self.cover(renderer, run, standing);
            }
        }
    }

    fn label(&self, renderer: &mut Renderer, row: &Row, run: &Run) {
        let is_hovered =
            matches!(&self.shelves.hover, Some(Target::Name(shelf)) if *shelf == run.shelf);
        let bounds = label_bounds(row, run, self.unit()) + self.offset;
        let color = if is_hovered {
            Palette::TEXT_PRIMARY()
        } else {
            Palette::TEXT_MUTED()
        };
        self.words(
            renderer,
            run.label.clone(),
            bounds.position(),
            (self.typo.sz(LABEL), self.typo.regular, color),
            (text::Alignment::Left, ONE_LINE),
        );
        if is_hovered {
            let line = Rectangle {
                y: bounds.y + bounds.height,
                height: 1.0,
                ..bounds
            };
            renderer.fill_quad(plain(line, 0.0), color);
        }
        for (forward, arrow) in arrows(row, run, BOARD_MARGIN) {
            let arrow = arrow + self.offset;
            let is_hovered = self.shelves.hover == Some(Target::More(run.shelf.clone(), forward));
            if is_hovered {
                renderer.fill_quad(plain(arrow, 6.0), Palette::BG_CARD_HOVER());
            }
            let glyph = if forward { "\u{f054}" } else { "\u{f053}" };
            let size = 12.0;
            self.words(
                renderer,
                glyph.to_string(),
                Point::new(arrow.center_x(), arrow.center_y() - size * 0.65),
                (size, glyph_font(), color),
                (text::Alignment::Center, ONE_LINE),
            );
        }
    }

    /// Where a book is drawn: out of its row, or behind the others.
    fn place(&self, run: &Run, standing: &Standing, left_out: bool) -> Rectangle {
        let spot = Spot {
            shelf: run.shelf.clone(),
            book: standing.id,
        };
        let mut bounds = standing.bounds + self.offset;
        bounds.y -= (self.shelves.risen(&spot, self.now) * RISE_BY).round();
        if left_out {
            let sunk = 14.0 * self.unit();
            bounds.y += sunk;
            bounds.height -= sunk;
        }
        bounds
    }

    fn spine(&self, renderer: &mut Renderer, run: &Run, standing: &Standing) {
        let Some(book) = self.book(standing) else {
            return;
        };
        let left_out = self.is_left_out(book);
        let bounds = self.place(run, standing, left_out);
        let tones = self.tones(run, book);
        let progress = &book.progress;
        // On the first shelf, all have been opened.
        let is_full = progress.finished || run.shelf == Shelf::Reading;
        let is_dark = !Palette::BG_PRIMARY().is_light();
        let radius = 2.0 * self.unit();

        let line = |alpha: f32| Color::from_rgba(1.0, 1.0, 1.0, alpha);
        if left_out {
            let color = mix(tones.pale, Palette::BG_PRIMARY(), 0.6);
            renderer.fill_quad(plain(bounds, radius), color);
            return;
        }
        if book.presence != Presence::Here {
            let mut quad = plain(bounds, radius);
            // The outline of a file that is gone is drawn with the words.
            if book.presence == Presence::Away {
                quad.border.width = 1.0;
                quad.border.color = Palette::TEXT_DIM();
            }
            renderer.fill_quad(quad, grey());
            if book.is_marked {
                self.thread(renderer, bounds);
            }
            return;
        }

        let mut quad = plain(bounds, radius);
        if book.is_damaged() {
            quad.border.width = 1.5;
            quad.border.color = Palette::WARNING();
        } else if !is_full && (is_dark || is_high_contrast()) {
            // The pale colour is close to the background at night.
            quad.border.width = 1.0;
            quad.border.color = mix(tones.full, Color::WHITE, 0.15);
        }
        renderer.fill_quad(quad, if is_full { tones.full } else { tones.pale });
        let unit = self.unit();
        let foot = bounds.height - 18.0 * unit;
        for y in [12.0 * unit, foot] {
            // The paper band is over the second one.
            if y == foot && book.is_new {
                continue;
            }
            let band = Rectangle {
                x: bounds.x + 3.0 * unit,
                y: (bounds.y + y).round(),
                width: bounds.width - 6.0 * unit,
                height: (3.0 * unit).round(),
            };
            renderer.fill_quad(plain(band, 0.0), line(0.4));
        }
        if book.is_new {
            self.paper(renderer, run, bounds);
        }
        if book.is_marked {
            self.thread(renderer, bounds);
        }
        if progress.is_under_way()
            && let Words::Spine { free, .. } = &standing.words
        {
            // It stays above the words, whatever is read.
            let room = free - 4.0 * unit;
            self.spine_ribbon(renderer, bounds, room * progress.share as f32);
        }
    }

    /// The ribbon of a book under way, this long.
    fn spine_ribbon(&self, renderer: &mut Renderer, bounds: Rectangle, length: f32) {
        let unit = self.unit();
        let ribbon = Rectangle {
            x: (bounds.x + bounds.width - 7.0 * unit).round(),
            y: bounds.y - 3.0 * unit,
            width: (3.0 * unit).round(),
            height: 3.0 * unit + length.max(6.0 * unit),
        };
        renderer.fill_quad(plain(ribbon, 0.0), Palette::ERROR_LIGHT());
    }

    /// The empty place of a book that is absent.
    fn gap(&self, renderer: &mut Renderer, bounds: Rectangle) {
        // The dust left on the shelf.
        let mark = Rectangle {
            y: bounds.y + bounds.height - 1.0,
            height: 1.0,
            ..bounds
        };
        renderer.fill_quad(plain(mark, 0.0), Palette::TEXT_DIM());
    }

    /// Several chapters bound together, with a fine line for each one.
    fn volume(&self, renderer: &mut Renderer, run: &Run, standing: &Standing) {
        let books = self.books(run, standing);
        let Some(first) = books.first() else {
            return;
        };
        let left_out = self.is_out(run, standing);
        let bounds = self.place(run, standing, left_out);
        let tones = self.tones(run, first);
        let unit = self.unit();
        let radius = 3.0 * unit;
        if left_out {
            let color = mix(tones.pale, Palette::BG_PRIMARY(), 0.6);
            renderer.fill_quad(plain(bounds, radius), color);
            return;
        }
        let is_read = is_read(books);
        let is_away = books.iter().all(|book| book.presence == Presence::Away);
        let is_gone = is_gone(books);
        let mut quad = plain(bounds, radius);
        if is_gone {
            // Its outline is drawn with the words.
        } else if is_away {
            quad.border.width = 1.0;
            quad.border.color = Palette::TEXT_DIM();
        } else if books.iter().any(Book::is_damaged) {
            quad.border.width = 1.5;
            quad.border.color = Palette::WARNING();
        } else if !is_read {
            quad.border.width = 1.0;
            quad.border.color = mix(tones.full, tones.pale, 0.45);
        }
        let is_grey = is_away || is_gone;
        let color = match (is_grey, is_read) {
            (true, _) => grey(),
            (false, true) => tones.full,
            (false, false) => tones.pale,
        };
        renderer.fill_quad(quad, color);

        let fine = if is_read && !is_grey {
            Color::from_rgba(1.0, 1.0, 1.0, 0.3)
        } else {
            tones.on_pale.scale_alpha(0.28)
        };
        let Words::Spine { free, .. } = &standing.words else {
            return;
        };
        // No more lines than there are chapters, nor than can be told apart.
        let inside = bounds.width - 8.0 * unit;
        let most = (inside / (3.0 * unit).max(3.0)) as usize;
        let lines = standing.ranks.len().min(most).max(2);
        for index in 0..lines {
            let line = Rectangle {
                x: (bounds.x + 4.0 * unit + inside * index as f32 / (lines - 1) as f32).round(),
                y: bounds.y + 12.0 * unit,
                width: 1.0,
                height: (free - 18.0 * unit).max(6.0 * unit),
            };
            renderer.fill_quad(plain(line, 0.0), fine);
        }
        if !is_gone {
            for hole in &standing.holes {
                let color = match hole.what {
                    Lost::Gone => grey(),
                    Lost::Absent => Palette::BG_PRIMARY(),
                };
                renderer.fill_quad(plain(hole_bounds(bounds, *free, hole, unit), 0.0), color);
            }
        }
        if books.iter().any(|book| book.is_new) {
            self.paper(renderer, run, bounds);
        } else {
            let band = Rectangle {
                x: bounds.x + 3.0 * unit,
                y: (bounds.y + bounds.height - 18.0 * unit).round(),
                width: bounds.width - 6.0 * unit,
                height: (3.0 * unit).round(),
            };
            renderer.fill_quad(plain(band, 0.0), fine);
        }
        if books.iter().any(|book| book.is_marked) {
            self.thread(renderer, bounds);
        }
        if books.iter().any(|book| book.progress.is_under_way()) {
            // Only that there is one: the card says how many.
            self.spine_ribbon(renderer, bounds, 0.0);
        }
    }

    /// Whether a search leaves out all that stands here.
    fn is_out(&self, run: &Run, standing: &Standing) -> bool {
        if standing.is_volume() {
            let mut books = self.books(run, standing).iter();
            books.all(|book| self.is_left_out(book))
        } else {
            self.book(standing)
                .is_some_and(|book| self.is_left_out(book))
        }
    }

    fn books(&self, run: &Run, standing: &Standing) -> &[Book] {
        let found = run.all.get(standing.ranks.start);
        let series = found.and_then(|id| self.shelves.library.find(*id));
        series
            .and_then(|(series, first)| series.books.get(first..first + standing.ranks.len()))
            .unwrap_or_default()
    }

    /// The band of paper around a book that has just arrived, or a volume with
    /// one. Its number is on it.
    fn paper(&self, renderer: &mut Renderer, run: &Run, bounds: Rectangle) {
        // The same for all the books of the shelf, whatever their number.
        let has_paper = |standing: &Standing| {
            !standing.is_volume() || self.books(run, standing).iter().any(|book| book.is_new)
        };
        let above = |standing: &Standing| match &standing.words {
            Words::Spine { free, .. } if has_paper(standing) => Some(*free),
            _ => None,
        };
        let free = run.books.iter().filter_map(above).fold(f32::MAX, f32::min);
        let unit = self.unit();
        let top = (free - 5.0 * unit).clamp(bounds.height * 0.4, bounds.height * 0.7);
        let paper = Rectangle {
            y: (bounds.y + top).round(),
            height: bounds.height - top - 9.0 * unit,
            ..bounds
        };
        renderer.fill_quad(plain(paper, 0.0), PAPER);
        for y in [paper.y, paper.y + paper.height - 2.0 * unit] {
            let edge = Rectangle {
                y,
                height: 2.0 * unit,
                ..paper
            };
            renderer.fill_quad(plain(edge, 0.0), Palette::ERROR_LIGHT());
        }
    }

    /// What hangs under a book with bookmarks.
    fn thread(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let unit = self.unit();
        let thread = Rectangle {
            x: (bounds.x + 4.0 * unit).round(),
            y: bounds.y + bounds.height - 9.0 * unit,
            width: (2.5 * unit).round().max(2.0),
            height: 9.0 * unit + BOARD,
        };
        renderer.fill_quad(plain(thread, 0.0), Palette::ERROR_LIGHT());
    }

    /// The numbers and titles on the spines of a row. They stand on their side,
    /// so each letter is a shape: they are kept from one frame to the next.
    fn spine_words(&self, renderer: &mut Renderer, row: &Row) {
        let resting = |run: &Run, standing: &Standing| {
            let is_out = self
                .shelves
                .risen
                .iter()
                .any(|(spot, _)| spot.book == standing.id && spot.shelf == run.shelf);
            !is_out
        };
        let area = Size::new(self.bounds.width, row.base);
        let kept = row.words.draw(renderer, area, |frame| {
            for run in &row.runs {
                for (place, numbers) in &run.gaps {
                    self.write_in_gap(frame, *place, numbers);
                }
                for standing in &run.books {
                    if resting(run, standing) {
                        self.write_on_spine(frame, run, standing, standing.bounds);
                    }
                }
            }
        });
        let mut apart = canvas::Frame::new(renderer, area);
        for run in &row.runs {
            for standing in &run.books {
                if !resting(run, standing) {
                    let mut bounds = self.place(run, standing, false);
                    bounds.x -= self.offset.x;
                    bounds.y -= self.offset.y;
                    self.write_on_spine(&mut apart, run, standing, bounds);
                }
            }
        }
        let apart = apart.into_geometry();
        renderer.with_translation(self.offset, |renderer| {
            renderer.draw_geometry(kept);
            renderer.draw_geometry(apart);
        });
    }

    fn write_on_spine(
        &self,
        frame: &mut canvas::Frame,
        run: &Run,
        standing: &Standing,
        bounds: Rectangle,
    ) {
        let Some(book) = self.book(standing) else {
            return;
        };
        if standing.facing || self.is_out(run, standing) {
            return;
        }
        let tones = self.tones(run, book);
        let books = if standing.is_volume() {
            self.books(run, standing)
        } else {
            std::slice::from_ref(book)
        };
        if is_gone(books) {
            dashed(frame, bounds, 2.0 * self.unit());
        } else if let Words::Spine { free, .. } = &standing.words {
            let gone = standing.holes.iter().filter(|hole| hole.what == Lost::Gone);
            for hole in gone {
                dashed(frame, hole_bounds(bounds, *free, hole, self.unit()), 0.0);
            }
        }
        let color = if is_gone(books) || books.iter().all(|book| book.presence == Presence::Away) {
            on_grey()
        } else if books.iter().any(|book| book.is_new) {
            ON_PAPER
        } else if is_read(books) || run.shelf == Shelf::Reading {
            Color::WHITE
        } else {
            tones.on_pale
        };
        let unit = self.unit();
        let size = words_size(unit, self.typo.scale);
        let words = |content: String, size: f32| canvas::Text {
            content,
            color,
            size: Pixels(size),
            font: self.typo.regular,
            align_y: Vertical::Center,
            shaping: text::Shaping::Advanced,
            ..canvas::Text::default()
        };
        let Words::Spine {
            number,
            title,
            size: title_size,
            ..
        } = &standing.words
        else {
            return;
        };
        let mut foot = bounds.y + bounds.height - SPINE_FOOT * unit;
        let on_its_side = |frame: &mut canvas::Frame, at: Point, content: &str, size: f32| {
            frame.with_save(|frame| {
                frame.translate(Vector::new(at.x, at.y));
                frame.rotate(Radians(-FRAC_PI_2));
                frame.fill_text(words(content.to_string(), size));
            });
        };
        let middle = bounds.center_x();
        if !number.is_empty() {
            on_its_side(frame, Point::new(middle, foot), number, size);
            foot -= wording::width(number, size, self.typo.regular) + AFTER_NUMBER * unit;
        }
        let title = match &title[..] {
            [title] if is_upright(title) => title,
            lines => {
                // The first one is on the left, where the letters have their top.
                let line = title_size * TITLE_LINE;
                let first = middle - line * (lines.len() as f32 - 1.0) / 2.0;
                for (rank, words) in lines.iter().enumerate() {
                    let at = Point::new(first + line * rank as f32, foot);
                    on_its_side(frame, at, words, *title_size);
                }
                return;
            }
        };
        let line = size * UPRIGHT_LINE;
        let top = foot - title.chars().count() as f32 * line;
        for (index, letter) in title.chars().enumerate() {
            frame.fill_text(canvas::Text {
                position: Point::new(bounds.center_x(), top + (index as f32 + 0.5) * line),
                align_x: text::Alignment::Center,
                ..words(letter.to_string(), size)
            });
        }
    }

    /// The number of an absent book, in its place.
    fn write_in_gap(&self, frame: &mut canvas::Frame, bounds: Rectangle, numbers: &str) {
        frame.with_save(|frame| {
            let foot = bounds.y + bounds.height - SPINE_FOOT * self.unit();
            frame.translate(Vector::new(bounds.center_x(), foot));
            frame.rotate(Radians(-FRAC_PI_2));
            frame.fill_text(canvas::Text {
                content: numbers.to_string(),
                color: Palette::TEXT_MUTED(),
                size: Pixels(words_size(self.unit(), self.typo.scale)),
                font: self.typo.regular,
                align_y: Vertical::Center,
                shaping: text::Shaping::Advanced,
                ..canvas::Text::default()
            });
        });
    }

    fn cover(&self, renderer: &mut Renderer, run: &Run, standing: &Standing) {
        let Some(book) = self.book(standing) else {
            return;
        };
        let left_out = self.is_left_out(book);
        let bounds = self.place(run, standing, left_out);
        let tones = self.tones(run, book);
        let is_here = book.presence == Presence::Here;
        let full = if is_here && !left_out {
            tones.full
        } else {
            mix(tones.full, Palette::BG_PRIMARY(), 0.75)
        };
        let unit = self.unit();
        let radius = 3.0 * unit;
        let picture = book
            .cover
            .as_deref()
            .and_then(|path| self.shelves.cover(path));
        let Words::Cover {
            series,
            book: words,
        } = &standing.words
        else {
            return;
        };
        let size = cover_words_size(unit, self.typo.scale);
        let lines = [
            (series, size * SERIES_ON_COVER, self.typo.regular),
            (words, size, self.typo.bold),
        ];
        let words_height: f32 = lines
            .iter()
            .map(|(lines, size, _)| lines.len() as f32 * size * LINE)
            .sum();
        let plate = Rectangle {
            y: bounds.y + bounds.height - words_height - 11.0 * unit,
            height: words_height + 11.0 * unit,
            ..bounds
        };
        match picture {
            Some(picture) if !left_out => {
                let opacity = if is_here { 1.0 } else { 0.35 };
                draw_cover(renderer, picture, bounds, radius, opacity);
            }
            _ => {
                renderer.fill_quad(plain(bounds, radius), full);
                let above = Size::new(bounds.width, bounds.height - plate.height);
                self.blank_cover(renderer, Rectangle::new(bounds.position(), above));
            }
        }
        if left_out {
            return;
        }

        renderer.with_layer(self.bounds, |renderer| {
            // The words stay legible on any picture, and leave its own title,
            // which is most often at the top.
            renderer.fill_quad(
                plain(plate, Radius::default().bottom(radius)),
                Color::from_rgba(0.0, 0.0, 0.0, 0.74),
            );
            let hinge = Rectangle {
                width: 6.0 * unit,
                ..bounds
            };
            renderer.fill_quad(
                plain(hinge, Radius::default().left(radius)),
                Color::from_rgba(0.0, 0.0, 0.0, 0.2),
            );
            let mut at = Point::new(bounds.center_x() + 2.0 * unit, plate.y + 5.0 * unit);
            for (lines, size, font) in lines {
                for line in lines {
                    self.words(
                        renderer,
                        line.clone(),
                        at,
                        (size, font, Color::WHITE),
                        (text::Alignment::Center, ONE_LINE),
                    );
                    at.y += size * LINE;
                }
            }
            if book.progress.opened.is_some() && book.progress.share < 1.0 {
                let free = Size::new(bounds.width, bounds.height - plate.height);
                let above = Rectangle::new(bounds.position(), free);
                self.ribbon(renderer, above, book.progress.share as f32);
            }
        });
    }

    /// The ribbon hangs as low as the reader has come, on the part of the cover
    /// above the words.
    fn ribbon(&self, renderer: &mut Renderer, cover: Rectangle, share: f32) {
        let unit = self.unit();
        let above = RIBBON_ABOVE * unit;
        let shortest = 14.0 * unit;
        let ribbon = Rectangle {
            x: (cover.x + cover.width - 22.0 * unit).round(),
            y: cover.y - above,
            width: 12.0 * unit,
            height: above + shortest + share * (cover.height - shortest - 4.0 * unit).max(0.0),
        };
        renderer.fill_quad(plain(ribbon, 0.0), Palette::ERROR_LIGHT());
    }

    /// The cover of a book whose first page is not a picture, or not read yet.
    fn blank_cover(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let (width, height) = (bounds.width, bounds.height);
        let hill = canvas::Path::new(|path| {
            path.move_to(Point::new(width * 0.12, height * 0.62));
            path.quadratic_curve_to(
                Point::new(width * 0.5, height * 0.25),
                Point::new(width * 0.88, height * 0.62),
            );
            path.line_to(Point::new(width * 0.88, height * 0.8));
            path.line_to(Point::new(width * 0.12, height * 0.8));
            path.close();
        });
        frame.fill(&hill, Color::from_rgba(1.0, 1.0, 1.0, 0.18));
        let hill = frame.into_geometry();
        renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
            renderer.draw_geometry(hill);
        });
    }

    /// What a book is, next to it: its cover, its title, how far it is read.
    fn card(&self, renderer: &mut Renderer) {
        let Some((spot, shown)) = self.shelves.card(self.now) else {
            return;
        };
        let Some((row, run, standing)) = self.shelves.plan.find(&spot.shelf, spot.book) else {
            return;
        };
        let Some((series, index)) = self.shelves.library.find(spot.book) else {
            return;
        };
        let book = &series.books[index];
        let books = &series.books[index..(index + standing.ranks.len()).min(series.books.len())];
        let picture = if standing.facing || standing.is_volume() {
            None
        } else {
            book.cover
                .as_deref()
                .and_then(|path| self.shelves.cover(path))
        };

        let cover = if picture.is_some() {
            Size::new(77.0, 110.0)
        } else {
            Size::ZERO
        };
        let text_x = if picture.is_some() {
            cover.width + CARD_PADDING
        } else {
            0.0
        };
        let room = (230.0 * self.typo.scale).min(self.bounds.width - cover.width - 60.0);
        let (title, line) = (self.typo.sz(13), self.typo.sz(12));
        let name = match books {
            [first, .., last] if standing.is_volume() => wording::volume_name(series, first, last),
            _ => wording::full_name(Some(series), book),
        };
        // A name can have a hundred letters.
        let name = wording::fitted(&name, title, self.typo.bold, room * 2.6);
        let quiet = Palette::TEXT_MUTED();
        let warned = |is_damaged| {
            if is_damaged {
                Palette::WARNING()
            } else {
                quiet
            }
        };
        let absent = (standing.absent > 0)
            .then(|| wording::counted("volume_absent", standing.absent))
            .map(|words| (words, quiet));
        let (state, more, hint) = if standing.is_volume() {
            let facts = wording::volume_facts(books, standing.absent);
            let is_damaged = books.iter().any(Book::is_damaged);
            (
                (wording::count_read(books), quiet),
                facts.map(|facts| (facts, warned(is_damaged))),
                "card_volume",
            )
        } else {
            let length = book
                .letters
                .map(|letters| (wording::length(letters), quiet));
            let pages = book.pages.filter(|_| length.is_none()).map(|pages| {
                if book.is_partial {
                    (wording::damage(pages), warned(true))
                } else {
                    (wording::counted("count_pages", pages), quiet)
                }
            });
            let state = (wording::state(book), warned(book.is_damaged()));
            (state, length.or(pages), "card_hint")
        };
        let absent = absent.filter(|_| !standing.is_volume());
        let author = book.author.clone().filter(|_| !standing.is_volume());
        let author = author.map(|author| (author, quiet));
        let hint = (t(hint).to_string(), quiet);
        let lines: Vec<_> = [(name, title, self.typo.bold, Palette::TEXT_PRIMARY())]
            .into_iter()
            .chain(
                [author, Some(state), more, absent, Some(hint)]
                    .into_iter()
                    .flatten()
                    .map(|(words, color)| (words, line, self.typo.regular, color)),
            )
            .map(|(words, size, font, color)| {
                let taken = wording::size_in(&words, size, font, room);
                (words, (size, font, color), taken)
            })
            .collect();
        // As wide as its longest line, with a pixel for the rounding.
        let widest = lines.iter().map(|(.., taken)| taken.width);
        let words = widest.fold(0.0, f32::max).ceil() + 1.0;
        let between = 4.0;
        let height: f32 = lines.iter().map(|(.., taken)| taken.height + between).sum();
        let size = Size::new(
            text_x + words + 2.0 * CARD_PADDING,
            cover.height.max(height - between) + 2.0 * CARD_PADDING,
        );

        let book_bounds = standing.bounds + self.offset;
        let x = (book_bounds.center_x() - size.width / 2.0).clamp(
            self.bounds.x + 8.0,
            (self.bounds.x + self.bounds.width - size.width - 8.0).max(self.bounds.x + 8.0),
        );
        // Above the book, or under its shelf when there is no room. The name of
        // the series stays in sight: the card goes under the shelf for it too, or
        // to the right of the name when the window ends there.
        let above = book_bounds.y - RISE_BY - 8.0 - size.height;
        let below = row.base + self.offset.y + BOARD + BOARD_SHADOW + 6.0;
        let header = self.bounds.y + self.shelves.room.1 - HEADER_EDGE;
        let name = label_bounds(row, run, self.unit()) + self.offset;
        let hides_name = Rectangle::new(Point::new(x, above), size).intersects(&name);
        let fits_below = below + size.height < self.bounds.y + self.bounds.height;
        let fits_above = above > header + 4.0 && !standing.facing;
        let beside_name = name.x + name.width + 8.0;
        let fits_beside = beside_name + size.width + 8.0 < self.bounds.x + self.bounds.width;
        let (x, y) = match (fits_above, hides_name) {
            (true, false) => (x, above),
            (true, true) if !fits_below => (if fits_beside { beside_name } else { x }, above),
            _ => (x, below),
        };
        let slide = (1.0 - shown) * 6.0;
        let bounds = Rectangle::new(Point::new(x.round(), (y + slide).round()), size);
        let faded = |color: Color| color.scale_alpha(shown);

        renderer.with_layer(self.bounds, |renderer| {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border {
                        color: faded(Palette::BORDER_SUBTLE()),
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Quad::default()
                },
                faded(Palette::BG_CARD()),
            );
            let mut at = bounds.position() + Vector::new(CARD_PADDING, CARD_PADDING);
            if let Some(picture) = picture {
                draw_cover(renderer, picture, Rectangle::new(at, cover), 3.0, shown);
            }
            at.x += text_x;
            for (content, (size, font, color), taken) in lines {
                self.words(
                    renderer,
                    content,
                    at,
                    (size, font, faded(color)),
                    (text::Alignment::Left, Size::new(room, taken.height + size)),
                );
                at.y += taken.height + between;
            }
        });
    }
}

/// Fills `bounds` with the picture, whose edges can be cut.
fn draw_cover(
    renderer: &mut Renderer,
    picture: &iced::advanced::image::Handle,
    bounds: Rectangle,
    radius: f32,
    opacity: f32,
) {
    let iced::advanced::image::Handle::Rgba { width, height, .. } = picture else {
        return;
    };
    let (width, height) = (*width as f32, *height as f32);
    let scale = (bounds.width / width).max(bounds.height / height);
    let size = Size::new(width * scale, height * scale);
    let whole = Rectangle::new(
        Point::new(
            bounds.center_x() - size.width / 2.0,
            bounds.center_y() - size.height / 2.0,
        ),
        size,
    );
    let mut image = Image::new(picture.clone()).opacity(opacity);
    image.border_radius = radius.into();
    renderer.draw_image(image, whole, bounds);
}

/// Korean, Japanese and Chinese are written from top to bottom.
pub fn is_upright(words: &str) -> bool {
    let first = words.chars().next();
    first.is_some_and(|letter| {
        matches!(letter, '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}')
    })
}

impl<M> Widget<M, iced::Theme, Renderer> for ShelfView<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let at = cursor.position_in(layout.bounds());
        let target = at.and_then(|at| self.shelves.target_at(at));
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                if target != self.shelves.hover =>
            {
                shell.publish((self.message)(Message::Pointer(target)));
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if at.is_some() => {
                let over = at.and_then(|at| self.shelves.shelf_at(at));
                shell.publish((self.message)(Message::Wheel(*delta, over)));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let message = match (button, target) {
                    (mouse::Button::Left, Some(target)) => Message::Press(target),
                    (mouse::Button::Right, Some(Target::Book(spot))) => Message::Menu(spot),
                    _ => return,
                };
                shell.publish((self.message)(message));
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let at = cursor.position_in(layout.bounds());
        match at.and_then(|at| self.shelves.target_at(at)) {
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::None,
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &iced::Theme,
        _style: &Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let shelves = self.shelves;
        let painter = Painter {
            shelves,
            typo: self.typo,
            now: self.now,
            offset: Vector::new(bounds.x, (bounds.y - shelves.scroll).round()),
            bounds,
        };
        renderer.fill_quad(plain(bounds, 0.0), Palette::BG_PRIMARY());
        renderer.with_layer(bounds, |renderer| {
            for row in &shelves.plan.rows {
                let top = row.label_top + painter.offset.y - 20.0;
                let bottom = row.base + painter.offset.y + BOARD + BOARD_SHADOW;
                if bottom > bounds.y && top < bounds.y + bounds.height {
                    painter.row(renderer, row);
                }
            }
            if let Some(base) = shelves.plan.empty_board {
                painter.board(renderer, base);
            }
            painter.foot(renderer);
            if let Some(focus) = shelves.focus()
                && self.has_keyboard
                && let Some((_, run, standing)) = shelves.plan.find(&focus.shelf, focus.book)
            {
                let place = painter.place(run, standing, false);
                renderer.with_layer(bounds, |renderer| {
                    let mut ring = focus_ring(place);
                    ring.border.radius = 4.0.into();
                    renderer.fill_quad(ring, Color::TRANSPARENT);
                });
            }
            painter.card(renderer);
            painter.edges(renderer);
        });
    }
}

impl Painter<'_> {
    fn foot(&self, renderer: &mut Renderer) {
        let size = foot::text_size(&self.typo);
        let shown = self.shelves.opened();
        let series = self.shelves.library.series.iter();
        let tones = Tones::new(
            series
                .filter(|series| match shown {
                    Some(shelf) => *shelf == Shelf::Series(series.folder.clone()),
                    None => !series.is_alone(),
                })
                .find_map(|series| series.books.iter().find_map(|book| book.colour)),
        );
        for item in &self.shelves.plan.foot {
            let mut bounds = item.bounds + self.offset;
            let is_hovered = item.is_link() && self.shelves.hover == Some(Target::Foot(item.kind));
            if let foot::Kind::Sample(sample) = item.kind {
                let (spine, after) = foot::sample(&self.typo);
                let top = bounds.y + (size * 1.3 - spine.height) / 2.0;
                let place = Rectangle::new(Point::new(bounds.x, top), spine);
                self.sample(renderer, sample, place, &tones);
                bounds.x += spine.width + after;
            }
            let color = if is_hovered {
                Palette::TEXT_PRIMARY()
            } else {
                Palette::TEXT_MUTED()
            };
            if item.is_link() {
                let line = Rectangle {
                    y: bounds.y + size * 1.3 + 1.0,
                    height: 1.0,
                    ..bounds
                };
                renderer.fill_quad(plain(line, 0.0), color);
            }
            self.words(
                renderer,
                item.words.clone(),
                bounds.position(),
                (size, self.typo.regular, color),
                (text::Alignment::Left, ONE_LINE),
            );
        }
    }

    /// A small spine of the legend, drawn as the large ones are.
    fn sample(
        &self,
        renderer: &mut Renderer,
        sample: foot::Sample,
        place: Rectangle,
        tones: &Tones,
    ) {
        let mut quad = plain(place, 1.0);
        let (color, border) = match sample {
            foot::Sample::Read | foot::Sample::Marked => (tones.full, None),
            foot::Sample::Unread | foot::Sample::New => (tones.pale, Some(tones.full)),
            foot::Sample::Damaged => (tones.pale, Some(Palette::WARNING())),
            foot::Sample::Gone => (grey(), None),
            foot::Sample::Absent => {
                self.gap(renderer, place);
                let size = place.height * 0.75;
                self.words(
                    renderer,
                    "5".to_string(),
                    Point::new(place.center_x(), place.y - size * 0.05),
                    (size, self.typo.regular, Palette::TEXT_MUTED()),
                    (text::Alignment::Center, ONE_LINE),
                );
                return;
            }
        };
        if let Some(color) = border {
            quad.border.width = if sample == foot::Sample::Damaged {
                1.5
            } else {
                1.0
            };
            quad.border.color = color;
        }
        renderer.fill_quad(quad, color);
        match sample {
            foot::Sample::New => {
                let paper = Rectangle {
                    x: place.x - 1.0,
                    y: place.y + place.height * 0.45,
                    width: place.width + 2.0,
                    height: place.height * 0.4,
                };
                let mut paper = plain(paper, 0.0);
                paper.border.width = 1.0;
                paper.border.color = Palette::ERROR_LIGHT();
                renderer.fill_quad(paper, PAPER);
            }
            foot::Sample::Marked => {
                let thread = Rectangle {
                    x: (place.x + place.width * 0.3).round(),
                    y: place.y + place.height * 0.6,
                    width: 2.0,
                    height: place.height * 0.6,
                };
                renderer.fill_quad(plain(thread, 0.0), Palette::ERROR_LIGHT());
            }
            foot::Sample::Gone => {
                let mut frame = canvas::Frame::new(renderer, place.size());
                dashed(&mut frame, Rectangle::with_size(place.size()), 1.0);
                let outline = frame.into_geometry();
                renderer.with_translation(Vector::new(place.x, place.y), |renderer| {
                    renderer.draw_geometry(outline);
                });
            }
            _ => {}
        }
    }

    /// What says that there is more above and below.
    fn edges(&self, renderer: &mut Renderer) {
        let shelves = self.shelves;
        let furthest = shelves.furthest();
        if furthest <= 0.0 {
            return;
        }
        renderer.with_layer(self.bounds, |renderer| {
            let header = shelves.room.1 - HEADER_EDGE;
            if shelves.scroll > 0.0 {
                let background = Palette::BG_PRIMARY();
                let fade = Gradient::Linear(
                    Linear::new(Radians(PI))
                        .add_stop(0.0, background)
                        .add_stop(1.0, background.scale_alpha(0.0)),
                );
                let under = Rectangle {
                    y: self.bounds.y + header,
                    height: 16.0,
                    ..self.bounds
                };
                renderer.fill_quad(plain(under, 0.0), fade);
            }
            let track = (self.bounds.height - header - 8.0).max(1.0);
            let length =
                (track * self.bounds.height / shelves.plan.height).clamp(24.0, track.max(24.0));
            let bar = Rectangle {
                x: self.bounds.x + self.bounds.width - SCROLLBAR - 6.0,
                y: self.bounds.y + header + 4.0 + (track - length) * shelves.scroll / furthest,
                width: SCROLLBAR,
                height: length,
            };
            let color = Palette::TEXT_MUTED().scale_alpha(0.5);
            renderer.fill_quad(plain(bar, SCROLLBAR / 2.0), color);
        });
    }
}

/// The colours of a board and of its shadow.
pub fn wood() -> (Color, Color) {
    if Palette::BG_PRIMARY().is_light() {
        (WOOD, Color::from_rgba8(0, 0, 0, 0.133))
    } else {
        (WOOD_AT_NIGHT, Color::from_rgba8(0, 0, 0, 0.35))
    }
}
