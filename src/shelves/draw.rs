//! The drawing of the shelves, and the pointer over them.
//!
//! Inside a layer, iced draws rectangles, then shapes, then pictures, then
//! text, whatever the order they are given in. What goes over a cover is in a
//! layer of its own.

use super::plan::{
    BOARD, BOARD_MARGIN, BOARD_SHADOW, RIBBON_ABOVE, Row, Run, Standing, cover_words_size,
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
    Renderer, Shadow, Size, Vector,
};
use std::f32::consts::{FRAC_PI_2, PI};

/// For words on one line. iced cuts them after each letter without an end.
const ONE_LINE: Size = Size::new(10_000.0, 1_000.0);
/// How far a book comes out of its row.
pub const RISE_BY: f32 = 8.0;
const LABEL: u16 = 13;
/// The wood of the boards, the same whatever the theme, but darker at night.
const WOOD: Color = Color::from_rgb8(0xa9, 0x84, 0x5d);
const WOOD_AT_NIGHT: Color = Color::from_rgb8(0x76, 0x5a, 0x3e);
const ARROW: Size = Size::new(18.0, 44.0);

/// The shelves, over the whole place they are given, with lines of words under
/// the last one.
pub fn shelves<'a, M: 'a>(
    shelves: &'a Shelves,
    typo: Typography,
    now: Instant,
    foot: Vec<String>,
    message: fn(Message) -> M,
) -> Element<'a, M> {
    Element::new(ShelfView {
        shelves,
        typo,
        now,
        foot,
        message,
    })
}

struct ShelfView<'a, M> {
    shelves: &'a Shelves,
    typo: Typography,
    now: Instant,
    foot: Vec<String>,
    message: fn(Message) -> M,
}

/// The name above a run, which is a button for a series.
pub fn label_bounds(row: &Row, run: &Run) -> Rectangle {
    let height = colony_ui::sz(LABEL) * 1.3;
    // The letters of the interface font are 0.6 wide.
    let width = run.label.chars().count() as f32 * colony_ui::sz(LABEL) * 0.62;
    Rectangle::new(
        Point::new(run.x - 14.0, row.label_top),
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
    // a whole series goes on with the shelf under it.
    let can_move = run.shelf != Shelf::Reading && !run.goes_on;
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
        let colour = match &run.shelf {
            Shelf::Series(_) => self
                .shelves
                .library
                .find(book.id)
                .and_then(|(series, _)| series.books.iter().find_map(|book| book.colour)),
            _ => book.colour,
        };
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
        for run in &row.runs {
            self.label(renderer, row, run);
            for standing in run.books.iter().filter(|standing| !standing.facing) {
                self.spine(renderer, run, standing);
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
        let name = match &run.shelf {
            Shelf::Series(folder) => Some(folder),
            _ => None,
        };
        let is_hovered = matches!(
            (&self.shelves.hover, name),
            (Some(Target::Name(hovered)), Some(name)) if hovered == name
        );
        let bounds = label_bounds(row, run) + self.offset;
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
            quad.border.width = 1.0;
            quad.border.color = Palette::TEXT_DIM();
            renderer.fill_quad(quad, mix(Palette::TEXT_DIM(), Palette::BG_PRIMARY(), 0.85));
            return;
        }

        let mut quad = plain(bounds, radius);
        if book.problem.is_some() {
            quad.border.width = 1.5;
            quad.border.color = Palette::WARNING();
        } else if !is_full && (is_dark || is_high_contrast()) {
            // The pale colour is close to the background at night.
            quad.border.width = 1.0;
            quad.border.color = mix(tones.full, Color::WHITE, 0.15);
        }
        renderer.fill_quad(quad, if is_full { tones.full } else { tones.pale });
        let unit = self.unit();
        for y in [12.0 * unit, bounds.height - 18.0 * unit] {
            let band = Rectangle {
                x: bounds.x + 3.0 * unit,
                y: (bounds.y + y).round(),
                width: bounds.width - 6.0 * unit,
                height: (3.0 * unit).round(),
            };
            renderer.fill_quad(plain(band, 0.0), line(0.4));
        }
        if !is_full && progress.is_under_way() {
            let ribbon = Rectangle {
                x: (bounds.x + bounds.width - 7.0 * unit).round(),
                y: bounds.y - 3.0 * unit,
                width: (3.0 * unit).round(),
                height: 3.0 * unit + (bounds.height * progress.share as f32).max(10.0 * unit),
            };
            renderer.fill_quad(plain(ribbon, 0.0), Palette::ERROR_LIGHT());
        }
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
        if standing.facing || self.is_left_out(book) {
            return;
        }
        let tones = self.tones(run, book);
        let color = if book.presence != Presence::Here {
            Palette::TEXT_MUTED()
        } else if book.progress.finished || run.shelf == Shelf::Reading {
            Color::WHITE
        } else {
            tones.on_pale
        };
        let unit = self.unit();
        let size = words_size(unit, self.typo.scale);
        let words = |content: String| canvas::Text {
            content,
            color,
            size: Pixels(size),
            font: self.typo.regular,
            align_y: Vertical::Center,
            shaping: text::Shaping::Advanced,
            ..canvas::Text::default()
        };
        let foot = bounds.y + bounds.height - 25.0 * unit;

        if is_upright(&standing.words) {
            let room = bounds.height - 46.0 * unit;
            let fitting = (room / (size * 1.1)) as usize;
            for (index, letter) in standing.words.chars().take(fitting).enumerate() {
                let y = bounds.y + 20.0 * unit + (index as f32 + 0.5) * size * 1.1;
                frame.fill_text(canvas::Text {
                    position: Point::new(bounds.center_x(), y),
                    align_x: text::Alignment::Center,
                    ..words(letter.to_string())
                });
            }
            return;
        }
        frame.with_save(|frame| {
            frame.translate(Vector::new(bounds.center_x(), foot));
            frame.rotate(Radians(-FRAC_PI_2));
            frame.fill_text(words(standing.words.clone()));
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
        let has_picture = picture.is_some() && !left_out;
        match picture {
            Some(picture) if !left_out => {
                let opacity = if is_here { 1.0 } else { 0.35 };
                draw_cover(renderer, picture, bounds, radius, opacity);
            }
            _ => {
                renderer.fill_quad(plain(bounds, radius), full);
                self.blank_cover(renderer, bounds);
            }
        }
        if left_out {
            return;
        }

        renderer.with_layer(self.bounds, |renderer| {
            // The words stay legible on any picture.
            if has_picture {
                let shade = Gradient::Linear(
                    Linear::new(Radians(PI))
                        .add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, 0.72))
                        .add_stop(1.0, Color::TRANSPARENT),
                );
                let top = Rectangle {
                    height: bounds.height * 0.42,
                    ..bounds
                };
                renderer.fill_quad(plain(top, Radius::default().top(radius)), shade);
            }
            let hinge = Rectangle {
                width: 6.0 * unit,
                ..bounds
            };
            renderer.fill_quad(
                plain(hinge, Radius::default().left(radius)),
                Color::from_rgba(0.0, 0.0, 0.0, 0.2),
            );
            let size = cover_words_size(unit, self.typo.scale);
            // In the middle, or as near as the ribbon allows.
            let half = wording::width(&standing.words, size, self.typo.bold) / 2.0;
            let furthest = bounds.x + bounds.width - 23.0 * unit - half;
            self.words(
                renderer,
                standing.words.clone(),
                Point::new(
                    (bounds.center_x() + 3.0 * unit).min(furthest),
                    bounds.y + bounds.height * 0.17 - size * 1.02,
                ),
                (size, self.typo.bold, Color::WHITE),
                (text::Alignment::Center, ONE_LINE),
            );
            if book.progress.opened.is_some() && book.progress.share < 1.0 {
                self.ribbon(renderer, bounds, book.progress.share as f32);
            }
        });
    }

    /// The ribbon hangs as low as the reader has come.
    fn ribbon(&self, renderer: &mut Renderer, cover: Rectangle, share: f32) {
        let unit = self.unit();
        let above = RIBBON_ABOVE * unit;
        let shortest = 14.0 * unit;
        let ribbon = Rectangle {
            x: (cover.x + cover.width - 22.0 * unit).round(),
            y: cover.y - above,
            width: 12.0 * unit,
            height: above + shortest + share * (cover.height - shortest - 10.0 * unit),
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
        let Some((row, _, standing)) = self.shelves.plan.find(&spot.shelf, spot.book) else {
            return;
        };
        let Some((series, index)) = self.shelves.library.find(spot.book) else {
            return;
        };
        let book = &series.books[index];
        let picture = if standing.facing {
            None
        } else {
            book.cover
                .as_deref()
                .and_then(|path| self.shelves.cover(path))
        };

        let padding = 10.0;
        let cover = if picture.is_some() {
            Size::new(77.0, 110.0)
        } else {
            Size::ZERO
        };
        let words = (190.0 * self.typo.scale).min(self.bounds.width - cover.width - 60.0);
        let text_x = if picture.is_some() {
            cover.width + padding
        } else {
            0.0
        };
        let (title, line) = (self.typo.sz(13), self.typo.sz(12));
        let lines = |content: &str, size: f32, font: Font| {
            (wording::width(content, size, font) / words)
                .ceil()
                .max(1.0)
        };
        let name = wording::full_name(Some(series), book);
        // A name can have a hundred letters.
        let name = wording::fitted(&name, title, self.typo.bold, words * 2.6);
        let title_height = lines(&name, title, self.typo.bold).min(3.0) * title * 1.3;
        let state = wording::state(book);
        let state_height = (lines(&state, line, self.typo.regular) + 0.3).ceil() * line * 1.3;
        let text_height = title_height + 6.0 + state_height + line * 1.3;
        let size = Size::new(
            text_x + words + 2.0 * padding,
            cover.height.max(text_height) + 2.0 * padding,
        );

        // Above the book, or under its shelf when there is no room.
        let book_bounds = standing.bounds + self.offset;
        let above = book_bounds.y - RISE_BY - 8.0 - size.height;
        let y = if above > self.bounds.y + 4.0 && !standing.facing {
            above
        } else {
            row.base + self.offset.y + BOARD + BOARD_SHADOW + 6.0
        };
        let x = (book_bounds.center_x() - size.width / 2.0).clamp(
            self.bounds.x + 8.0,
            (self.bounds.x + self.bounds.width - size.width - 8.0).max(self.bounds.x + 8.0),
        );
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
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.25 * shown),
                        offset: Vector::new(0.0, 4.0),
                        blur_radius: 14.0,
                    },
                    ..Quad::default()
                },
                faded(Palette::BG_CARD()),
            );
            if let Some(picture) = picture {
                let place =
                    Rectangle::new(Point::new(bounds.x + padding, bounds.y + padding), cover);
                draw_cover(renderer, picture, place, 3.0, shown);
            }
            let mut at = Point::new(bounds.x + padding + text_x, bounds.y + padding);
            let area = |height: f32| (text::Alignment::Left, Size::new(words, height));
            self.words(
                renderer,
                name,
                at,
                (title, self.typo.bold, faded(Palette::TEXT_PRIMARY())),
                area(title_height),
            );
            at.y += title_height + 6.0;
            let color = if book.problem.is_some() {
                Palette::WARNING()
            } else {
                Palette::TEXT_MUTED()
            };
            self.words(
                renderer,
                state,
                at,
                (line, self.typo.regular, faded(color)),
                area(state_height),
            );
            if let Some(pages) = book.pages {
                at.y += state_height;
                self.words(
                    renderer,
                    wording::counted("count_pages", pages),
                    at,
                    (line, self.typo.regular, faded(Palette::TEXT_DIM())),
                    area(line * 1.3),
                );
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
            painter.empty_boards(renderer);
            painter.foot(renderer, &self.foot);
            if let Some(focus) = shelves.focus()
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
        });
    }
}

impl Painter<'_> {
    fn foot(&self, renderer: &mut Renderer, lines: &[String]) {
        let size = self.typo.sz(12);
        let room = self.bounds.width - 60.0;
        for (index, line) in lines.iter().enumerate() {
            let y = self.shelves.plan.foot + 4.0 + index as f32 * size * 1.45;
            self.words(
                renderer,
                wording::fitted(line, size, self.typo.regular, room),
                Point::new(self.bounds.x + 30.0, y + self.offset.y),
                (size, self.typo.regular, Palette::TEXT_DIM()),
                (text::Alignment::Left, ONE_LINE),
            );
        }
    }

    /// The furniture goes on under the last books.
    fn empty_boards(&self, renderer: &mut Renderer) {
        let unit = self.unit();
        let pitch = 208.0 * unit;
        let plan = &self.shelves.plan;
        let first = plan
            .rows
            .last()
            .map_or(plan.foot + 192.0 * unit, |row| row.base + pitch);
        let mut base = first;
        while base + self.offset.y < self.bounds.y + self.bounds.height {
            // The words at the foot of the shelves come first.
            if base + self.offset.y > self.bounds.y {
                self.board(renderer, base);
            }
            base += pitch;
        }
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

/// What the dark colour means, for the words under the shelves.
pub fn legend() -> &'static str {
    if Palette::BG_PRIMARY().is_light() {
        t("shelves_legend")
    } else {
        t("shelves_legend_night")
    }
}
