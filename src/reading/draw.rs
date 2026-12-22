//! The drawing of the pages, the words between two chapters and the thin line
//! that shows the progress, with the pointer over them.
//!
//! The page is alone in the dark, whatever the theme: a white one around a
//! drawing is tiring. The line and the ribbons follow the theme.

use super::{Action, Drag, Message, Open, Reader, Stage, Zoom, words_about_next};
use crate::i18n::{t, t_with};
use crate::library::Library;
use crate::picture::PageError;
use crate::reader::{Direction, Mode, PageState, Reading, Which};
use crate::wording;
use colony_ui::Typography;
use colony_ui::fonts::glyph_font;
use colony_ui::theme::Palette;
use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{Quad, Style};
use iced::advanced::text::{self, Renderer as _, Text};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget, mouse};
use iced::alignment::Vertical;
use iced::keyboard::{self, Modifiers};
use iced::mouse::ScrollDelta;
use iced::time::{Duration, Instant};
use iced::{
    Border, Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Vector,
};

/// Around the page.
pub const NIGHT: Color = Color::from_rgb8(0x0b, 0x0d, 0x10);
/// The words on it.
pub const WORDS: Color = Color::from_rgb8(0xd9, 0xdd, 0xe3);
pub const QUIET_WORDS: Color = Color::from_rgb8(0x9a, 0xa3, 0xae);
const CLOSED_EYE: &str = "\u{f070}";
/// The progress line, and its distance from the edge.
const THREAD: f32 = 4.0;
const THREAD_IN_USE: f32 = 10.0;
/// How near the edge the pointer catches the line.
const THREAD_ZONE: f32 = 20.0;
/// A book that opens quickly does not say that it opens.
const SLOW: Duration = Duration::from_millis(350);

/// The open book, in all the place it is given.
pub fn page_view<'a>(
    reader: &'a Reader,
    library: &'a Library,
    typo: Typography,
    now: Instant,
) -> Element<'a, Message> {
    Element::new(PageView {
        reader,
        library,
        typo,
        now,
    })
}

struct PageView<'a> {
    reader: &'a Reader,
    library: &'a Library,
    typo: Typography,
    now: Instant,
}

/// Whether the line is on the right side, or under the page.
fn is_upright(reader: &Reader) -> bool {
    reader
        .reading()
        .is_none_or(|reading| reading.mode() == Mode::Strip)
}

/// The place in the book under the pointer, when it is on the line.
pub fn thread_share(reader: &Reader, at: Point) -> Option<f64> {
    reader.reading()?;
    let is_near = if is_upright(reader) {
        at.x > reader.size.width - THREAD_ZONE
    } else {
        at.y > reader.size.height - THREAD_ZONE
    };
    (reader.is_whole() && is_near).then(|| share_along(reader, at))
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

/// The line goes from the right to the left with the pages.
fn is_backward(reader: &Reader) -> bool {
    !is_upright(reader)
        && reader
            .reading()
            .is_some_and(|reading| reading.direction() == Direction::RightToLeft)
}

/// The part in the window of each page that could not be read, with its number
/// and the reason.
pub fn failed_pages(reader: &Reader) -> Vec<(Rectangle, usize, &PageError)> {
    let Stage::Open(open) = &reader.stage else {
        return Vec::new();
    };
    let window = Rectangle::with_size(reader.size);
    let pages = open.chapters.visible().into_iter();
    pages
        .filter_map(|(which, placed)| {
            let PageState::Failed(error) = open.page(which, placed.page) else {
                return None;
            };
            let bounds = Rectangle::new(
                Point::new(placed.x + reader.inset, placed.y),
                Size::new(placed.width, placed.height),
            );
            Some((bounds.intersection(&window)?, placed.page + 1, error))
        })
        .collect()
}

fn plain(bounds: Rectangle) -> Quad {
    Quad {
        bounds,
        ..Quad::default()
    }
}

impl PageView<'_> {
    fn write(
        &self,
        renderer: &mut Renderer,
        content: String,
        middle: Point,
        (size, font, color): (f32, Font, Color),
        (width, clip): (f32, Rectangle),
    ) {
        renderer.fill_text(
            Text {
                content,
                // Without an end, iced cuts the words after each letter.
                bounds: Size::new(width, 10_000.0),
                size: Pixels(size),
                line_height: text::LineHeight::default(),
                font,
                align_x: text::Alignment::Center,
                align_y: Vertical::Center,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::WordOrGlyph,
            },
            middle,
            color,
            clip,
        );
    }

    fn pages(&self, renderer: &mut Renderer, open: &Open, bounds: Rectangle) {
        let place = Vector::new(bounds.x + self.reader.inset, bounds.y);
        // Under a page to come, and in the place of one that cannot be read.
        let ghost = Color::from_rgba(1.0, 1.0, 1.0, 0.045);
        for (which, placed) in open.chapters.visible() {
            let page = Rectangle::new(
                Point::new(placed.x, placed.y) + place,
                Size::new(placed.width, placed.height),
            );
            match open.page(which, placed.page) {
                PageState::Loading | PageState::Failed(_) => {
                    renderer.fill_quad(plain(page), ghost);
                }
                PageState::Ready(picture) => {
                    let (width, height) = (picture.width as f32, picture.height as f32);
                    let across = page.width / width;
                    let down = page.height / height;
                    for tile in picture.tiles.iter() {
                        let tile_bounds = Rectangle {
                            x: page.x + tile.x as f32 * across,
                            y: page.y + tile.y as f32 * down,
                            width: tile.width as f32 * across,
                            height: tile.height as f32 * down,
                        };
                        if tile_bounds.intersects(&bounds) {
                            let image = Image::new(tile.handle.clone()).snap(true);
                            renderer.draw_image(image, tile_bounds, bounds);
                        }
                    }
                }
            }
        }
    }

    /// The words between two chapters of a strip.
    fn bands(&self, renderer: &mut Renderer, open: &Open, bounds: Rectangle) {
        for band in open.chapters.bands() {
            // The offer of what comes next says it already, in this same space.
            let is_said = band.under == Which::Current && self.reader.offer == Some(true);
            let Some(chapter) = open.chapter(band.under).filter(|_| !is_said) else {
                continue;
            };
            let reading = open.chapters.get(band.under);
            let known = self.library.find(chapter.book.id);
            let is_read = reading.is_some_and(Reading::is_finished)
                || known.is_some_and(|(series, index)| series.books[index].progress.finished);
            let read = t_with(
                if is_read {
                    "reading_chapter_read"
                } else {
                    "reading_chapter_end"
                },
                &[("chapter", &wording::name(&chapter.book))],
            );
            let (next, left_out) = self.reader.following(band.under, self.library);
            let is_alone = self.reader.is_alone(self.library);
            let next_words = words_about_next(next, left_out, is_alone);
            let middle = Point::new(bounds.center_x(), bounds.y + band.y + band.height / 2.0);
            let (small, large) = (self.typo.sz(13), self.typo.sz(18));
            let width = (bounds.width - 40.0).max(60.0);
            self.write(
                renderer,
                read,
                middle - Vector::new(0.0, large * 1.1),
                (small, self.typo.regular, QUIET_WORDS),
                (width, bounds),
            );
            self.write(
                renderer,
                next_words,
                middle + Vector::new(0.0, small * 0.7),
                (large, self.typo.bold, WORDS),
                (width, bounds),
            );
        }
    }

    fn thread(&self, renderer: &mut Renderer, open: &Open, bounds: Rectangle) {
        let reader = self.reader;
        let which = open.chapters.in_the_middle();
        let is_entering = which == Which::After;
        let reading = open.chapters.get(which).unwrap_or(open.chapters.current());
        let dragged = match reader.drag {
            Some(Drag::Thread(share)) => Some(share),
            _ => None,
        };
        let in_use = dragged.is_some()
            || reader
                .pointer
                .is_some_and(|at| thread_share(reader, at).is_some());
        let thickness = if in_use { THREAD_IN_USE } else { THREAD };
        let upright = is_upright(reader);
        let backward = is_backward(reader);
        // A part of the line, between two shares of the book.
        let part = |from: f32, to: f32, thickness: f32| {
            if upright {
                Rectangle {
                    x: bounds.x + bounds.width - THREAD - thickness,
                    y: bounds.y + from * bounds.height,
                    width: thickness,
                    height: (to - from) * bounds.height,
                }
            } else {
                let from_left = if backward { 1.0 - to } else { from };
                Rectangle {
                    x: bounds.x + from_left * bounds.width,
                    y: bounds.y + bounds.height - THREAD - thickness,
                    width: (to - from) * bounds.width,
                    height: thickness,
                }
            }
        };

        let share = dragged.unwrap_or_else(|| read_share(reading)) as f32;
        renderer.fill_quad(
            plain(part(0.0, 1.0, thickness)),
            Color::from_rgba(1.0, 1.0, 1.0, 0.133),
        );
        renderer.fill_quad(plain(part(0.0, share, thickness)), Palette::ACCENT());

        let length = if upright { bounds.height } else { bounds.width };
        let tick = |share: f64, long: f32, thickness: f32| {
            let half = long / length / 2.0;
            let middle = (share as f32).clamp(half, 1.0 - half);
            part(middle - half, middle + half, thickness)
        };
        let parts = open
            .chapter(which)
            .map_or(&[][..], |chapter| &chapter.parts);
        for (page, _) in parts {
            let at = reading.share_of(crate::reader::Position {
                page: *page,
                offset: 0.0,
            });
            renderer.fill_quad(plain(tick(at, 2.0, thickness)), NIGHT);
        }
        // They are those of the chapter that is still at the top.
        let bookmarks: &[_] = if is_entering { &[] } else { &reader.bookmarks };
        for bookmark in bookmarks {
            let at = reading.share_of(bookmark.place.position);
            renderer.fill_quad(
                plain(tick(at, 5.0, thickness + 6.0)),
                Palette::ERROR_LIGHT(),
            );
        }
        if let Some(left) = reading.left_place() {
            let at = reading.share_of(left);
            renderer.fill_quad(plain(tick(at, 4.0, thickness)), WORDS);
        }
        if reader.is_secret() {
            // Nothing of this reading is kept.
            self.write(
                renderer,
                CLOSED_EYE.to_string(),
                Point::new(bounds.x + bounds.width - 30.0, bounds.y + 18.0),
                (13.0, glyph_font(), QUIET_WORDS),
                (30.0, bounds),
            );
        }
        if in_use {
            let page = match dragged {
                Some(share) => reading.at_share(share).page,
                None if is_entering => 0,
                None => reading.current_page(),
            };
            let words = format!("{} / {}", page + 1, reading.page_count());
            self.thread_words(renderer, words, share, bounds);
        }
    }

    /// "14 / 52", next to the line.
    fn thread_words(&self, renderer: &mut Renderer, words: String, share: f32, bounds: Rectangle) {
        let size = self.typo.sz(12);
        let label = Size::new(
            wording::width(&words, size, self.typo.bold) + 16.0,
            size * 1.3 + 8.0,
        );
        let fit = |middle: f32, half: f32, length: f32| {
            middle.clamp(half + 6.0, (length - half - 6.0).max(half + 6.0))
        };
        let middle = if is_upright(self.reader) {
            Point::new(
                bounds.x + bounds.width - THREAD_ZONE - 4.0 - label.width / 2.0,
                bounds.y + fit(share * bounds.height, label.height / 2.0, bounds.height),
            )
        } else {
            let share = if is_backward(self.reader) {
                1.0 - share
            } else {
                share
            };
            Point::new(
                bounds.x + fit(share * bounds.width, label.width / 2.0, bounds.width),
                bounds.y + bounds.height - THREAD_ZONE - 4.0 - label.height / 2.0,
            )
        };
        let label = Rectangle::new(
            middle - Vector::new(label.width / 2.0, label.height / 2.0),
            label,
        );
        renderer.fill_quad(
            Quad {
                bounds: label,
                border: Border::default().rounded(6.0),
                ..Quad::default()
            },
            Palette::BG_CARD(),
        );
        self.write(
            renderer,
            words,
            middle,
            (size, self.typo.bold, Palette::TEXT_PRIMARY()),
            (label.width, bounds),
        );
    }
}

/// The line is full at the end of the book, and starts with something.
fn read_share(reading: &Reading) -> f64 {
    match reading.mode() {
        Mode::Page => (reading.position().page + 1) as f64 / reading.page_count() as f64,
        Mode::Strip => reading.share_of(reading.position()),
    }
}

/// The keys held while the wheel turns.
#[derive(Default)]
struct Held(Modifiers);

impl Widget<Message, iced::Theme, Renderer> for PageView<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Held>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Held::default())
    }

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
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let at = cursor.position_in(bounds);
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                // A drag goes on outside.
                let at = if self.reader.drag.is_some() {
                    cursor.land().position_from(bounds.position())
                } else {
                    // Over the controls, it still keeps them there.
                    cursor.land().position_in(bounds)
                };
                if at != self.reader.pointer {
                    shell.publish(Message::Pointer(at));
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                tree.state.downcast_mut::<Held>().0 = *modifiers;
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if at.is_some() => {
                let (ScrollDelta::Lines { y, .. } | ScrollDelta::Pixels { y, .. }) = *delta;
                let zooms = tree.state.downcast_ref::<Held>().0.command();
                shell.publish(if zooms && self.reader.is_whole() {
                    let zoom = if y > 0.0 { Zoom::In } else { Zoom::Out };
                    Message::Do(Action::Zoom(zoom))
                } else {
                    Message::Wheel(*delta)
                });
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(at) = at {
                    shell.publish(Message::Press(at));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if self.reader.drag.is_some() =>
            {
                shell.publish(Message::Release);
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Back))
                if self.reader.is_whole() =>
            {
                shell.publish(Message::Do(Action::Return));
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
        let Some(at) = cursor.position_in(layout.bounds()) else {
            return mouse::Interaction::None;
        };
        if !self.reader.is_whole() {
            return mouse::Interaction::Pointer;
        }
        if thread_share(self.reader, at).is_some() {
            return mouse::Interaction::Grab;
        }
        if self.reader.is_pointer_hidden(self.now) {
            return mouse::Interaction::Hidden;
        }
        mouse::Interaction::Idle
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
        renderer.with_layer(bounds, |renderer| {
            renderer.fill_quad(plain(bounds), NIGHT);
            match &self.reader.stage {
                Stage::Open(open) => {
                    self.pages(renderer, open, bounds);
                    renderer.with_layer(bounds, |renderer| {
                        self.bands(renderer, open, bounds);
                        self.thread(renderer, open, bounds);
                    });
                }
                Stage::Opening { since, .. } => {
                    if self.now.saturating_duration_since(*since) > SLOW {
                        self.say(renderer, t("reading_opening").to_string(), bounds);
                    }
                }
                // Over the whole window, the controls say it, with buttons.
                Stage::Failed(error) => {
                    if !self.reader.is_whole() {
                        self.say(renderer, error.message(), bounds);
                    }
                }
            }
        });
    }
}

impl PageView<'_> {
    /// Words alone in the middle.
    fn say(&self, renderer: &mut Renderer, words: String, bounds: Rectangle) {
        let width = (bounds.width - 48.0).clamp(60.0, 520.0 * self.typo.scale);
        self.write(
            renderer,
            words,
            bounds.center(),
            (self.typo.sz(14), self.typo.regular, WORDS),
            (width, bounds),
        );
    }
}
