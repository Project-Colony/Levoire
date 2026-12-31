//! The thin line at the edge that shows the progress. Under the pointer it widens
//! into small pictures of the whole chapter, to go anywhere in it.

use super::draw::{NIGHT, PageView, WORDS, draw_picture, plain};
use super::{Chapter, Drag, Open, Reader};
use crate::reader::{Direction, Mode, Part, Position, Reading, Which};
use crate::wording;
use colony_ui::fonts::glyph_font;
use colony_ui::theme::Palette;
use iced::advanced::Renderer as _;
use iced::advanced::renderer::Quad;
use iced::{Border, Color, Point, Rectangle, Renderer, Size, Vector};

const CLOSED_EYE: &str = "\u{f070}";
/// The line, and its distance from the edge.
pub const THIN: f32 = 4.0;
/// How near the edge the pointer has to come for the line to widen.
const ZONE: f32 = 12.0;
/// Once it is wide.
pub const WIDE: f32 = 56.0;
/// The space around it that keeps it wide.
const AROUND: f32 = 10.0;
/// The height of a small picture for its width, and the other way round under a
/// book read page by page.
const TALL: f32 = 1.3;
/// The most a short chapter is enlarged to fill its pictures.
const ENLARGED: f64 = 3.0;
/// The picture of the place where the reader goes, while the line is dragged.
const PREVIEW: Size = Size::new(132.0, 176.0);
/// How near a mark a click goes to the mark itself.
const NEAR_MARK: f32 = 6.0;

/// Whether the line is on the right side, or under the page.
pub fn is_upright(reader: &Reader) -> bool {
    reader
        .reading()
        .is_none_or(|reading| reading.mode() == Mode::Strip)
}

/// Whether the pointer is on the line, wide or not.
pub fn is_over(reader: &Reader, at: Point) -> bool {
    let zone = if reader.wide.is_there() {
        WIDE + AROUND
    } else {
        ZONE
    };
    let from_edge = if is_upright(reader) {
        reader.size.width - at.x
    } else {
        reader.size.height - at.y
    };
    let has_line = reader.reading().is_some() || reader.is_text();
    let is_near = from_edge < zone || super::novel::is_on_a_name(reader, at);
    reader.is_whole() && has_line && is_near
}

/// The place in the book under the pointer, when it is on the line.
pub fn share(reader: &Reader, at: Point) -> Option<f64> {
    is_over(reader, at).then(|| share_along(reader, at))
}

/// The same, however far the pointer went from the line.
pub fn share_along(reader: &Reader, at: Point) -> f64 {
    let share = if is_upright(reader) {
        at.y / reader.size.height
    } else {
        at.x / reader.size.width
    };
    let share = f64::from(share.clamp(0.0, 1.0));
    if is_backward(reader) {
        1.0 - share
    } else {
        share
    }
}

/// The mark next to a click: a click there goes to the very start of a part, or
/// to a bookmark.
pub fn mark_near(reader: &Reader, share: f64) -> Option<Position> {
    let super::Stage::Open(open) = &reader.stage else {
        return None;
    };
    let reading = open.chapters.current();
    let length = if is_upright(reader) {
        reader.size.height
    } else {
        reader.size.width
    };
    let parts = open.current.parts.iter().map(|part| part.position);
    let bookmarks = reader.bookmarks.iter();
    parts
        .chain(bookmarks.map(|bookmark| bookmark.place.position))
        .map(|position| {
            let apart = (reading.share_of(position) - share).abs() as f32 * length;
            (apart, position)
        })
        .filter(|(apart, _)| *apart <= NEAR_MARK)
        .min_by(|left, right| left.0.total_cmp(&right.0))
        .map(|(_, position)| position)
}

/// The line goes from the right to the left with the pages.
fn is_backward(reader: &Reader) -> bool {
    !is_upright(reader)
        && reader
            .reading()
            .is_some_and(|reading| reading.direction() == Direction::RightToLeft)
}

/// The parts that the line shows: the widest ones. A document whose title is the
/// only line at the top of its contents shows the ones under it.
fn ticks(parts: &[Part]) -> impl Iterator<Item = &Part> {
    let widest = parts.iter().map(|part| part.level).min().unwrap_or(0);
    let count = parts.iter().filter(|part| part.level == widest).count();
    let level = if count == 1 && parts.len() > 1 {
        widest + 1
    } else {
        widest
    };
    parts.iter().filter(move |part| part.level <= level)
}

/// The line is full at the end of the book, and starts with something.
fn read_share(reading: &Reading) -> f64 {
    match reading.mode() {
        Mode::Page => (reading.current_pages().1 + 1) as f64 / reading.page_count() as f64,
        Mode::Strip => reading.share_of(reading.position()),
    }
}

/// Where the line is.
struct Rail {
    bounds: Rectangle,
    is_upright: bool,
    is_backward: bool,
    /// From 0 to 1, how wide it is now.
    wide: f32,
}

impl Rail {
    /// A part of the line between two shares of the book, so thick, and so far
    /// from its outer side.
    fn part(&self, (from, to): (f32, f32), thickness: f32, away: f32) -> Rectangle {
        let bounds = self.bounds;
        if self.is_upright {
            return Rectangle {
                x: bounds.x + bounds.width - away - thickness,
                y: bounds.y + from * bounds.height,
                width: thickness,
                height: (to - from) * bounds.height,
            };
        }
        let from_left = if self.is_backward { 1.0 - to } else { from };
        Rectangle {
            x: bounds.x + from_left * bounds.width,
            y: bounds.y + bounds.height - away - thickness,
            width: (to - from) * bounds.width,
            height: thickness,
        }
    }

    fn length(&self) -> f32 {
        if self.is_upright {
            self.bounds.height
        } else {
            self.bounds.width
        }
    }

    /// A mark `long` pixels along the line.
    fn mark(&self, share: f64, long: f32, thickness: f32, away: f32) -> Rectangle {
        let half = long / self.length() / 2.0;
        let middle = (share as f32).clamp(half, 1.0 - half);
        self.part((middle - half, middle + half), thickness, away)
    }

    fn mix(&self, thin: f32, wide: f32) -> f32 {
        thin + (wide - thin) * self.wide
    }
}

impl PageView<'_> {
    pub(super) fn thread(&self, renderer: &mut Renderer, open: &Open, bounds: Rectangle) {
        let reader = self.reader;
        let which = open.chapters.in_the_middle();
        let is_entering = which == Which::After;
        let reading = open.chapters.get(which).unwrap_or(open.chapters.current());
        let dragged = match reader.drag {
            Some(Drag::Thread { share, .. }) => Some(share),
            _ => None,
        };
        let rail = Rail {
            bounds,
            is_upright: is_upright(reader),
            is_backward: is_backward(reader),
            wide: reader.wide.value(self.now),
        };
        let chapter = open.chapter(which);
        if rail.wide > 0.0
            && let Some(chapter) = chapter
        {
            // The pictures of a layer are always over its lines.
            renderer.with_layer(bounds, |renderer| {
                let ground = rail.part((0.0, 1.0), WIDE * rail.wide, 0.0);
                renderer.fill_quad(plain(ground), NIGHT.scale_alpha(0.94 * rail.wide));
                self.small_pictures(renderer, chapter, reading, &rail);
            });
        }
        let under = reader.pointer.and_then(|at| share(reader, at));
        let pointed = dragged.or(under).filter(|_| reader.wide.is_there());
        renderer.with_layer(bounds, |renderer| {
            self.progress(renderer, reading, &rail, dragged);
            let own = chapter.filter(|_| !is_entering);
            self.marks(renderer, own, reading, &rail);
            if let Some(chapter) = own
                && rail.wide >= 1.0
                && rail.is_upright
            {
                // The words about the place under the pointer take their room.
                let half = if dragged.is_some() {
                    PREVIEW.height / 2.0 + 40.0
                } else {
                    self.typo.sz(12) * 1.3 + 8.0
                };
                let taken = pointed.map(|share| {
                    let middle = bounds.y + share as f32 * bounds.height;
                    (middle - half, middle + half)
                });
                self.names_of_parts(renderer, &chapter.parts, reading, &rail, taken);
            }
            if reader.is_secret() {
                self.closed_eye(renderer, bounds);
            }
        });
        if let (Some(share), Some(chapter)) = (pointed, chapter) {
            self.destination(
                renderer,
                chapter,
                reading,
                &rail,
                (share, dragged.is_some()),
            );
        }
    }

    /// Nothing of this reading is kept.
    pub(super) fn closed_eye(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let corner = Point::new(bounds.x + bounds.width - 30.0, bounds.y + 18.0);
        let color = (13.0, glyph_font(), self.quiet_ink());
        self.write(
            renderer,
            CLOSED_EYE.to_string(),
            corner,
            color,
            (30.0, bounds),
        );
    }

    /// The line itself, and the part of the chapter that shows.
    fn progress(
        &self,
        renderer: &mut Renderer,
        reading: &Reading,
        rail: &Rail,
        dragged: Option<f64>,
    ) {
        let share = dragged.unwrap_or_else(|| read_share(reading)) as f32;
        // Wide, it runs along the inner side of the pictures.
        let away = rail.mix(THIN, WIDE - THIN);
        let ground = Color::from_rgba(1.0, 1.0, 1.0, 0.133);
        renderer.fill_quad(plain(rail.part((0.0, 1.0), THIN, away)), ground);
        renderer.fill_quad(
            plain(rail.part((0.0, share), THIN, away)),
            Palette::ACCENT(),
        );
        if rail.wide > 0.5 {
            let (from, to) = match reading.mode() {
                Mode::Strip => reading.shown_share(),
                Mode::Page => {
                    let (first, last) = reading.current_pages();
                    let count = reading.page_count() as f64;
                    (first as f64 / count, (last + 1) as f64 / count)
                }
            };
            let long = (to - from) as f32 * rail.length();
            let middle = (from + to) / 2.0;
            renderer.fill_quad(
                Quad {
                    bounds: rail.mark(middle, long.max(8.0), WIDE - 2.0, 1.0),
                    border: Border {
                        color: Palette::ACCENT().scale_alpha(rail.wide),
                        width: 2.0,
                        radius: 2.0.into(),
                    },
                    ..Quad::default()
                },
                Color::TRANSPARENT,
            );
        }
    }

    /// The parts of a volume, the bookmarks, and the last place left.
    fn marks(
        &self,
        renderer: &mut Renderer,
        chapter: Option<&Chapter>,
        reading: &Reading,
        rail: &Rail,
    ) {
        let away = rail.mix(THIN, WIDE - THIN);
        let parts = chapter.map_or(&[][..], |chapter| &chapter.parts);
        for part in ticks(parts) {
            let share = match reading.mode() {
                // Before the page, not in its middle.
                Mode::Page => part.position.page as f64 / reading.page_count() as f64,
                Mode::Strip => reading.share_of(part.position),
            };
            let thickness = rail.mix(THIN, WIDE);
            let bar = rail.mark(share, 2.0, thickness, rail.mix(THIN, 0.0));
            let color = if rail.wide > 0.5 { WORDS } else { NIGHT };
            renderer.fill_quad(plain(bar), color);
        }
        if chapter.is_none() {
            // They are those of the chapter that is still at the top.
            return;
        }
        if let Some(find) = self.reader.find() {
            let mut last = f64::NEG_INFINITY;
            for found in &find.found {
                let offset = found.areas.first().map_or(0.0, |area| f64::from(area[1]));
                let share = reading.share_of(Position {
                    page: found.page,
                    offset,
                });
                // Two marks on the same pixel are one.
                if share - last < 1.0 / f64::from(rail.length().max(1.0)) {
                    continue;
                }
                last = share;
                let bar = rail.mark(share, 2.0, rail.mix(THIN + 4.0, 12.0), away);
                renderer.fill_quad(plain(bar), Palette::WARNING());
            }
        }
        let ribbon = Palette::ERROR_LIGHT();
        for bookmark in &self.reader.bookmarks {
            let share = reading.share_of(bookmark.place.position);
            let bar = rail.mark(share, 5.0, rail.mix(THIN + 6.0, 18.0), away);
            renderer.fill_quad(plain(bar), ribbon);
        }
        if let Some(left) = self.reader.history.last()
            && left.book == self.reader.book.id
        {
            let size = rail.mix(THIN + 2.0, 10.0);
            let middle = away + THIN / 2.0 - size / 2.0;
            let dot = rail.mark(reading.share_of(left.place.position), size, size, middle);
            renderer.fill_quad(
                Quad {
                    bounds: dot,
                    border: Border::default().rounded(size / 2.0),
                    ..Quad::default()
                },
                WORDS,
            );
        }
    }

    /// The names of the parts of a volume, beside the line where there is room.
    fn names_of_parts(
        &self,
        renderer: &mut Renderer,
        parts: &[Part],
        reading: &Reading,
        rail: &Rail,
        taken: Option<(f32, f32)>,
    ) {
        let size = self.typo.sz(11);
        let line = size * 1.3 + 6.0;
        let room = (rail.bounds.width - WIDE - 24.0).min(220.0 * self.typo.scale);
        let mut free = rail.bounds.y;
        for part in ticks(parts) {
            let share = reading.share_of(part.position);
            let top = rail.bounds.y + share as f32 * rail.bounds.height;
            let top = top.min(rail.bounds.y + rail.bounds.height - line);
            let is_taken = taken.is_some_and(|(from, to)| top + line > from && top < to);
            if top < free || room < 40.0 || is_taken {
                continue;
            }
            free = top + line + 2.0;
            let name = wording::fitted(&part.name, size, self.typo.regular, room);
            let width = wording::width(&name, size, self.typo.regular) + 14.0;
            let label = Rectangle {
                x: rail.bounds.x + rail.bounds.width - WIDE - 6.0 - width,
                y: top,
                width,
                height: line,
            };
            self.label(renderer, name, label, size, rail.bounds);
        }
    }

    fn label(
        &self,
        renderer: &mut Renderer,
        words: String,
        bounds: Rectangle,
        size: f32,
        clip: Rectangle,
    ) {
        renderer.fill_quad(
            Quad {
                bounds,
                border: Border::default().rounded(6.0),
                ..Quad::default()
            },
            Palette::BG_CARD(),
        );
        self.write(
            renderer,
            words,
            bounds.center(),
            (size, self.typo.regular, Palette::TEXT_PRIMARY()),
            (bounds.width, clip),
        );
    }

    /// The chapter as small pictures along the line. Each shows what is there: a
    /// long strip has gaps between them, and a short one is enlarged instead.
    fn small_pictures(
        &self,
        renderer: &mut Renderer,
        chapter: &Chapter,
        reading: &Reading,
        rail: &Rail,
    ) {
        let along = if rail.is_upright {
            WIDE * TALL
        } else {
            WIDE / TALL
        };
        let count = (rail.length() / along).floor().max(1.0);
        let (count, enlarged) = match reading.mode() {
            Mode::Page => (count.min(reading.page_count() as f32), 1.0),
            Mode::Strip => {
                let (width, length) = reading.strip_size();
                let slice = length / f64::from(count) * f64::from(WIDE) / width.max(1.0);
                let room = f64::from(rail.length() / count);
                (count, (room / slice.max(1.0)).clamp(1.0, ENLARGED))
            }
        };
        for number in 0..count as usize {
            let from = number as f32 / count;
            let to = (number + 1) as f32 / count;
            let cell = rail.part((from, to), WIDE * rail.wide, 0.0);
            let share = match reading.mode() {
                Mode::Page => f64::from(from + to) / 2.0,
                Mode::Strip => f64::from(from),
            };
            let picture = SmallPicture {
                chapter,
                reading,
                at: reading.at_share(share),
                enlarged: enlarged as f32,
                opacity: rail.wide,
                scale: self.reader.scale,
            };
            picture.draw(renderer, cell.shrink(1.0));
        }
    }

    /// Where a click goes: the number of the page, the part it is in, and while
    /// the line is dragged a picture of it.
    fn destination(
        &self,
        renderer: &mut Renderer,
        chapter: &Chapter,
        reading: &Reading,
        rail: &Rail,
        (share, is_dragged): (f64, bool),
    ) {
        let position = reading.at_share(share);
        let page = position.page;
        // Page by page, the whole page is the place.
        let part = chapter.part_at(match reading.mode() {
            Mode::Page => Position { page, offset: 1.0 },
            Mode::Strip => position,
        });
        let number = format!("{} / {}", page + 1, reading.page_count());
        let words = match part {
            Some(name) => format!("{number}  {name}"),
            None => number,
        };
        let size = self.typo.sz(12);
        let bounds = rail.bounds;
        let room = (bounds.width - WIDE - 30.0).clamp(40.0, 320.0 * self.typo.scale);
        let words = wording::fitted(&words, size, self.typo.regular, room);
        let label = Size::new(
            wording::width(&words, size, self.typo.regular) + 16.0,
            size * 1.3 + 8.0,
        );
        let has_picture = is_dragged && !chapter.small_pages.is_empty();
        let card = if has_picture {
            Size::new(
                PREVIEW.width.max(label.width),
                PREVIEW.height + label.height,
            )
        } else {
            label
        };
        let middle = {
            let share = if rail.is_backward { 1.0 - share } else { share } as f32;
            let (length, half) = if rail.is_upright {
                (bounds.height, card.height / 2.0)
            } else {
                (bounds.width, card.width / 2.0)
            };
            (share * length).clamp(half + 6.0, (length - half - 6.0).max(half + 6.0))
        };
        let away = WIDE + AROUND;
        let corner = if rail.is_upright {
            Point::new(bounds.width - away - card.width, middle - card.height / 2.0)
        } else {
            Point::new(
                middle - card.width / 2.0,
                bounds.height - away - card.height,
            )
        };
        let card = Rectangle::new(corner + Vector::new(bounds.x, bounds.y), card);
        renderer.with_layer(bounds, |renderer| {
            if has_picture {
                renderer.fill_quad(
                    Quad {
                        bounds: card,
                        border: Border::default().rounded(6.0),
                        ..Quad::default()
                    },
                    Palette::BG_CARD(),
                );
                let picture = Rectangle {
                    x: card.center_x() - PREVIEW.width / 2.0,
                    height: PREVIEW.height,
                    width: PREVIEW.width,
                    ..card
                };
                SmallPicture {
                    chapter,
                    reading,
                    at: position,
                    enlarged: 1.0,
                    opacity: 1.0,
                    scale: self.reader.scale,
                }
                .draw(renderer, picture.shrink(5.0));
            }
            let words_at = Rectangle {
                y: card.y + card.height - label.height,
                height: label.height,
                ..card
            };
            self.label(renderer, words, words_at, size, bounds);
        });
    }
}

/// A place of a book, drawn from its small pages.
struct SmallPicture<'a> {
    chapter: &'a Chapter,
    reading: &'a Reading,
    at: Position,
    enlarged: f32,
    opacity: f32,
    /// Real pixels in a logical one.
    scale: f32,
}

impl SmallPicture<'_> {
    fn draw(&self, renderer: &mut Renderer, bounds: Rectangle) {
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return;
        }
        match self.reading.mode() {
            Mode::Page => self.page(renderer, bounds),
            Mode::Strip => self.strip(renderer, bounds),
        }
    }

    /// A whole page in the middle.
    fn page(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let ratio = self.reading.page_ratio(self.at.page) as f32;
        let width = bounds.width.min(bounds.height / ratio);
        let size = Size::new(width, width * ratio);
        let corner = bounds.center() - Vector::new(size.width / 2.0, size.height / 2.0);
        self.one(renderer, self.at.page, Rectangle::new(corner, size), bounds);
    }

    /// The strip from this place on.
    fn strip(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let width = bounds.width * self.enlarged;
        let x = bounds.center_x() - width / 2.0;
        let height = |page: usize| width * self.reading.page_ratio(page) as f32;
        // Joined pages share an edge on a whole pixel, or what is behind shows.
        let whole = |y: f32| (y * self.scale).round() / self.scale;
        let mut page = self.at.page;
        let mut top = bounds.y - self.at.offset.min(1.0) as f32 * height(page);
        while page < self.reading.page_count() && top < bounds.y + bounds.height {
            if !self.reading.is_skipped(page) {
                let end = top + height(page);
                // Without a graphics card, iced puts an enlarged picture up to one
                // of its own pixels too high: each covers the end of the last one.
                let small = self.chapter.small_pages.get(&page);
                let above = small.map_or(0.0, |small| width / small.width as f32);
                let start = whole(top) - above;
                let place = Rectangle {
                    x,
                    y: start,
                    width,
                    height: whole(end) - start,
                };
                self.one(renderer, page, place, bounds);
                top = end;
            }
            page += 1;
        }
    }

    fn one(&self, renderer: &mut Renderer, page: usize, place: Rectangle, clip: Rectangle) {
        let Some(clip) = place.intersection(&clip) else {
            return;
        };
        match self.chapter.small_pages.get(&page) {
            Some(picture) => draw_picture(renderer, picture, place, clip, self.opacity),
            // Not made yet, or left out of a very long book.
            None => {
                let ghost = Color::from_rgba(1.0, 1.0, 1.0, 0.06 * self.opacity);
                renderer.fill_quad(plain(clip), ghost);
            }
        }
    }
}
