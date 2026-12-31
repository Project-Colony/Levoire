//! The drawing of the pages and of the words between two chapters, with the
//! pointer over them.
//!
//! The page is alone in the dark, whatever the theme: a white one around a
//! drawing is tiring. The line and the ribbons follow the theme.

use super::{
    Action, CUT_STAYS, Message, Open, Reader, Stage, Zoom, document, thread, words_about_next,
    words_at_end,
};
use crate::i18n::t;
use crate::library::Library;
use crate::picture::{Margins, PageError};
use crate::reader::{PageState, Picture, Placed, Reading, Which};
use colony_ui::Typography;
use colony_ui::effects_enabled;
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
use iced::{Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Vector};

/// Around the page.
pub const NIGHT: Color = Color::from_rgb8(0x0b, 0x0d, 0x10);
/// The words on it.
pub const WORDS: Color = Color::from_rgb8(0xd9, 0xdd, 0xe3);
pub const QUIET_WORDS: Color = Color::from_rgb8(0x9a, 0xa3, 0xae);
/// The line that a skipped page leaves beside the others, page by page.
const SKIPPED: Size = Size::new(3.0, 72.0);
/// The ticks at the edges, where the last screen ended.
const TICK: Size = Size::new(18.0, 2.0);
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

pub(super) struct PageView<'a> {
    pub(super) reader: &'a Reader,
    library: &'a Library,
    pub(super) typo: Typography,
    pub(super) now: Instant,
}

/// The lines left by the skipped pages in the window, with their page.
pub(super) fn skipped_lines(reader: &Reader) -> Vec<(Rectangle, Which, usize)> {
    let Stage::Open(open) = &reader.stage else {
        return Vec::new();
    };
    let is_skipped = |which, page| {
        let reading = open.chapters.get(which);
        reading.is_some_and(|reading| reading.is_skipped(page))
    };
    let shown = open.chapters.visible();
    let in_strip = shown
        .iter()
        .filter(|(which, page)| is_skipped(*which, page.page));
    let mut lines: Vec<(Rectangle, Which, usize)> = in_strip
        .map(|(which, page)| {
            let middle = page.y + page.height / 2.0;
            let line = Rectangle {
                x: reader.inset + page.x,
                y: (middle - SKIPPED.width / 2.0).round(),
                width: page.width,
                height: SKIPPED.width,
            };
            (line, *which, page.page)
        })
        .collect();
    let reading = open.chapters.current();
    let (Some((_, first)), Some((_, last))) = (shown.first(), shown.last()) else {
        return lines;
    };
    let is_backward = reading.direction() == crate::reader::Direction::RightToLeft;
    let left = first.x.min(last.x);
    let right = (first.x + first.width).max(last.x + last.width);
    let (before, after) = reading.skipped_around();
    for (page, is_left) in [(before, !is_backward), (after, is_backward)] {
        let Some(page) = page else {
            continue;
        };
        let x = if is_left {
            (left - 12.0).max(4.0)
        } else {
            (right + 9.0).min(reader.size.width - 7.0)
        };
        let line = Rectangle {
            x: reader.inset + x,
            y: (reader.size.height - SKIPPED.height) / 2.0,
            width: SKIPPED.width,
            height: SKIPPED.height,
        };
        lines.push((line, Which::Current, page));
    }
    lines
}

/// Where a whole page is in the window, the margins that are cut included.
pub(super) fn whole_page(reader: &Reader, which: Which, placed: &Placed) -> Rectangle {
    let shown = Rectangle::new(
        Point::new(placed.x + reader.inset, placed.y),
        Size::new(placed.width, placed.height),
    );
    let margins = match &reader.stage {
        Stage::Open(open) => open
            .chapters
            .get(which)
            .map(|reading| reading.margins(placed.page)),
        _ => None,
    };
    with_margins(shown, margins.unwrap_or_default())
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

pub(super) fn plain(bounds: Rectangle) -> Quad {
    Quad {
        bounds,
        ..Quad::default()
    }
}

/// Draws the tiles of a page next to each other, so that it fills `page`. Nothing
/// of it shows out of `clip`.
pub(super) fn draw_picture(
    renderer: &mut Renderer,
    picture: &Picture,
    page: Rectangle,
    clip: Rectangle,
    opacity: f32,
) {
    if !page.is_within(&clip) {
        // Without a graphics card, iced only cuts pictures at the edge of a layer.
        renderer.with_layer(clip, |renderer| {
            draw_tiles(renderer, picture, page, clip, opacity);
        });
    } else {
        draw_tiles(renderer, picture, page, clip, opacity);
    }
}

/// Without a graphics card, iced cuts the decimals of a place: 283.99997 would
/// become 283 and leave a line under the page above.
fn away_from_zero(place: f32) -> f32 {
    place + 0.01_f32.copysign(place)
}

fn draw_tiles(
    renderer: &mut Renderer,
    picture: &Picture,
    page: Rectangle,
    clip: Rectangle,
    opacity: f32,
) {
    let across = page.width / picture.width as f32;
    let down = page.height / picture.height as f32;
    for tile in picture.tiles.iter() {
        let bounds = Rectangle {
            x: away_from_zero(page.x + tile.x as f32 * across),
            y: away_from_zero(page.y + tile.y as f32 * down),
            width: tile.width as f32 * across,
            height: tile.height as f32 * down,
        };
        if bounds.intersects(&clip) {
            let image = Image::new(tile.handle.clone()).snap(true).opacity(opacity);
            renderer.draw_image(image, bounds, clip);
        }
    }
}

/// Where the whole page is when its margins are cut and the rest is at `shown`.
fn with_margins(shown: Rectangle, margins: Margins) -> Rectangle {
    let width = shown.width / margins.width();
    let height = shown.height / margins.height();
    Rectangle {
        x: shown.x - margins.left * width,
        y: shown.y - margins.top * height,
        width,
        height,
    }
}

/// Whether the tiles have everything that shows of a page.
fn is_covered(picture: &Picture, page: &Placed, window: Size) -> bool {
    let scale = picture.height as f32 / page.height;
    let top = (-page.y).max(0.0) * scale;
    let bottom = (window.height - page.y).min(page.height) * scale;
    picture.rows.start as f32 <= top + 1.0 && picture.rows.end as f32 >= bottom - 1.0
}

impl PageView<'_> {
    /// A novel has the paper and the ink of the theme.
    fn is_on_paper(&self) -> bool {
        match &self.reader.stage {
            Stage::Text(_) => true,
            Stage::Opening { .. } => self.reader.book.is_novel,
            _ => false,
        }
    }

    fn ink(&self) -> Color {
        if self.is_on_paper() {
            Palette::TEXT_PRIMARY()
        } else {
            WORDS
        }
    }

    pub(super) fn quiet_ink(&self) -> Color {
        if self.is_on_paper() {
            Palette::TEXT_MUTED()
        } else {
            QUIET_WORDS
        }
    }

    pub(super) fn write(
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
        let ghost = if self.reader.is_document() {
            // The pages of a document are white: the dark one would flash.
            document::PAPER
        } else {
            Color::from_rgba(1.0, 1.0, 1.0, 0.045)
        };
        for (which, placed) in open.chapters.visible() {
            let reading = open.chapters.get(which).unwrap_or(open.chapters.current());
            if reading.is_skipped(placed.page) {
                continue;
            }
            let page = Rectangle::new(
                Point::new(placed.x, placed.y) + place,
                Size::new(placed.width, placed.height),
            );
            match open.page(which, placed.page) {
                PageState::Loading => renderer.fill_quad(plain(page), ghost),
                PageState::Failed(_) => {
                    renderer.fill_quad(plain(page), Color::from_rgba(1.0, 1.0, 1.0, 0.045));
                }
                PageState::Ready(picture) => {
                    if !is_covered(picture, &placed, self.reader.size) {
                        renderer.fill_quad(plain(page), ghost);
                    }
                    let margins = reading.margins(placed.page);
                    if margins == Margins::default() {
                        draw_tiles(renderer, picture, page, bounds, 1.0);
                    } else if let Some(clip) = page.intersection(&bounds) {
                        let whole = with_margins(page, margins);
                        draw_picture(renderer, picture, whole, clip, 1.0);
                    }
                }
            }
        }
    }

    /// The thin lines of the skipped pages, brighter under the pointer.
    fn skipped(&self, renderer: &mut Renderer, bounds: Rectangle) {
        for (line, ..) in skipped_lines(self.reader) {
            let is_under = self
                .reader
                .pointer
                .is_some_and(|at| line.expand(6.0).contains(at));
            let color = if is_under {
                Palette::ACCENT()
            } else {
                QUIET_WORDS.scale_alpha(0.55)
            };
            let line = line + Vector::new(bounds.x, bounds.y);
            renderer.fill_quad(plain(line), color);
            if is_under {
                let words = t("repeat_line").to_string();
                let size = self.typo.sz(12);
                let away = size * 1.4;
                // Under the line, unless there is no room left.
                let y = line.y + line.height + away;
                let y = if y + away > bounds.y + bounds.height {
                    line.y - away
                } else {
                    y
                };
                let half = 170.0 * self.typo.scale;
                let last = bounds.x + bounds.width - half;
                let x = line
                    .center_x()
                    .clamp(bounds.x + half, last.max(bounds.x + half));
                let color = (size, self.typo.regular, WORDS);
                self.write(
                    renderer,
                    words,
                    Point::new(x, y),
                    color,
                    (2.0 * half, bounds),
                );
            }
        }
    }

    /// Two small ticks at the edges of the strip, where the last screen ended.
    fn cut(&self, renderer: &mut Renderer, open: &Open, bounds: Rectangle) {
        let Some((line, since)) = self.reader.cut else {
            return;
        };
        let Some(y) = open.chapters.y_of(line).filter(|y| *y < bounds.height) else {
            return;
        };
        let age = self.now.saturating_duration_since(since).as_secs_f32();
        let left = 1.0 - (age / CUT_STAYS.as_secs_f32()).min(1.0);
        let shown = if effects_enabled() { left.sqrt() } else { 1.0 };
        let shown_pages = open.chapters.visible();
        let Some((_, page)) = shown_pages.first() else {
            return;
        };
        let (from, to) = (
            bounds.x + self.reader.inset + page.x,
            bounds.x + self.reader.inset + page.x + page.width,
        );
        // Beside the drawing when there is room, or else on it.
        let has_room = page.x >= TICK.width + 6.0;
        let away = if has_room { TICK.width + 6.0 } else { 0.0 };
        for x in [from - away, to + away - TICK.width] {
            let tick = Rectangle::new(Point::new(x, bounds.y + y.round()), TICK);
            renderer.fill_quad(plain(tick), Palette::ACCENT().scale_alpha(shown));
        }
    }

    /// The words between two chapters.
    fn bands(&self, renderer: &mut Renderer, open: &Open, bounds: Rectangle) {
        for band in open.chapters.bands() {
            // The offer of what comes next says it already, in this same space.
            let has_button = self.reader.is_whole() && self.reader.is_past_end();
            let is_said =
                band.under == Which::Current && (self.reader.offer == Some(true) || has_button);
            let Some(chapter) = open.chapter(band.under).filter(|_| !is_said) else {
                continue;
            };
            let reading = open.chapters.get(band.under);
            let known = self.library.find(chapter.book.id);
            let is_read = reading.is_some_and(Reading::is_read)
                || known.is_some_and(|(series, index)| series.books[index].progress.finished);
            let read = words_at_end(chapter, is_read);
            let following = self.reader.following(band.under, self.library);
            let is_alone = self.reader.is_alone(self.library);
            let next_words = words_about_next(chapter, &following, is_alone);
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
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
                if self.reader.is_whole() && self.reader.is_text() =>
            {
                if let Some(at) = at {
                    shell.publish(Message::Mark(at));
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
                shell.publish(Message::Do(Action::Return(true)));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Forward))
                if self.reader.is_whole() =>
            {
                shell.publish(Message::Do(Action::Return(false)));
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
        if matches!(self.reader.drag, Some(super::Drag::Thread { .. })) {
            return mouse::Interaction::Grabbing;
        }
        let is_over = |(line, ..): &(Rectangle, Which, usize)| line.expand(6.0).contains(at);
        if thread::is_over(self.reader, at)
            || self.reader.link_under(at).is_some()
            || self.reader.page_link_under(at).is_some()
            || skipped_lines(self.reader).iter().any(is_over)
        {
            return mouse::Interaction::Pointer;
        }
        if self.reader.loupe.is_some() {
            return mouse::Interaction::ZoomIn;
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
            let ground = if self.is_on_paper() {
                super::novel::page_color()
            } else {
                NIGHT
            };
            renderer.fill_quad(plain(bounds), ground);
            match &self.reader.stage {
                Stage::Text(open) => self.novel(renderer, open, bounds),
                Stage::Open(open) => {
                    self.pages(renderer, open, bounds);
                    renderer.with_layer(bounds, |renderer| {
                        self.over_pages(renderer, bounds);
                        self.bands(renderer, open, bounds);
                        self.skipped(renderer, bounds);
                        self.cut(renderer, open, bounds);
                    });
                    self.thread(renderer, open, bounds);
                    self.peek(renderer, open, bounds);
                }
                Stage::Opening { since, .. } => {
                    if self.now.saturating_duration_since(*since) > SLOW {
                        self.say(renderer, t("reading_opening").to_string(), bounds);
                    }
                }
                Stage::Locked(_) => {
                    if !self.reader.is_whole() {
                        self.say(renderer, t("password_beside").to_string(), bounds);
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
    pub(super) fn say(&self, renderer: &mut Renderer, words: String, bounds: Rectangle) {
        let width = (bounds.width - 48.0).clamp(60.0, 520.0 * self.typo.scale);
        self.write(
            renderer,
            words,
            bounds.center(),
            (self.typo.sz(14), self.typo.regular, self.ink()),
            (width, bounds),
        );
    }
}
