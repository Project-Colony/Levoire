//! The drawing of a page of text, in the colours of the theme.

use super::OpenNovel;
use super::layout::{Layout, Letters};
use crate::epub::Kind;
use crate::i18n::{t, t_with};
use crate::reading::draw::{PageView, plain};
use crate::wording;
use colony_ui::theme::{Palette, contrast_ratio, is_high_contrast};
use iced::advanced::graphics::text::{Raw, Renderer as _};
use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::renderer::{Quad, Renderer as _};
use iced::gradient::Linear;
use iced::{Background, Border, Color, Font, Point, Radians, Rectangle, Renderer, Vector};
use std::ops::Range;
use std::sync::Arc;

/// Under the text: the colour of the cards, which is the paper of the theme.
pub fn page_color() -> Color {
    Palette::BG_CARD()
}

/// The accent, closer to the ink until it can be read on the page.
pub fn link_color() -> Color {
    let wanted = if is_high_contrast() { 7.0 } else { 4.5 };
    let (from, to) = (Palette::ACCENT(), Palette::TEXT_PRIMARY());
    let mixed = |step: u8| {
        let share = f32::from(step) / 10.0;
        let part = |from: f32, to: f32| from + (to - from) * share;
        Color::from_rgb(part(from.r, to.r), part(from.g, to.g), part(from.b, to.b))
    };
    let mut steps = (0..=10).map(mixed);
    steps
        .find(|color| contrast_ratio(*color, page_color()) >= wanted)
        .unwrap_or(to)
}

impl PageView<'_> {
    pub(in crate::reading) fn novel(
        &self,
        renderer: &mut Renderer,
        open: &OpenNovel,
        bounds: Rectangle,
    ) {
        if let Some(problem) = &open.novel.chapters[open.spot.chapter].problem {
            let words = format!("{}\n{}", t("novel_chapter_lost"), problem.message());
            self.say(renderer, words, bounds);
        } else if let Some(layout) = open.layout() {
            self.text(renderer, open, layout, bounds);
            renderer.with_layer(bounds, |renderer| {
                self.ends_of_page(renderer, layout, bounds)
            });
        }
        self.novel_thread(renderer, open, bounds);
    }

    fn text(&self, renderer: &mut Renderer, open: &OpenNovel, layout: &Layout, bounds: Rectangle) {
        let scale = self.reader.scale;
        // On whole pixels, the lines keep the same letters while they move.
        let whole = |y: f32| (y * scale).round() / scale;
        let left = bounds.x + self.reader.column_left();
        let top = whole(bounds.y + self.reader.ends() - open.scroll);
        let shown = layout.between(open.scroll - bounds.height, open.scroll + bounds.height);
        let chapter = &open.novel.chapters[open.spot.chapter];
        self.found(renderer, open, layout, &shown, Vector::new(left, top));
        for index in shown {
            let (block, placed) = (&chapter.blocks[index], &layout.blocks[index]);
            let at = Point::new(left + placed.x, top + placed.top);
            let place = Rectangle {
                x: at.x,
                y: at.y,
                width: placed.width,
                height: placed.height,
            };
            if !place.intersects(&bounds) {
                continue;
            }
            match &block.kind {
                Kind::Picture { file, words } => {
                    self.picture(renderer, open, file, words, place, bounds);
                }
                Kind::Break if block.text.is_empty() => {
                    let line = Rectangle {
                        x: left + layout.setting.width * 0.4,
                        y: (place.center_y()).round(),
                        width: layout.setting.width * 0.2,
                        height: 1.0,
                    };
                    renderer.fill_quad(plain(line), Palette::TEXT_DIM());
                }
                kind => {
                    let Some(letters) = open.letters.get(&index) else {
                        continue;
                    };
                    if block.is_quoted {
                        let line = Rectangle {
                            x: at.x - layout.setting.size * 0.9,
                            width: 2.0,
                            ..place
                        };
                        renderer.fill_quad(plain(line), Palette::BORDER_SUBTLE());
                    }
                    if let Kind::Item(marker) = kind {
                        let font = layout.setting.face.font();
                        self.marker(renderer, marker, (letters, font), at, bounds);
                    }
                    self.links(renderer, open, index, letters, at);
                    renderer.fill_raw(Raw {
                        buffer: Arc::downgrade(&letters.buffer),
                        position: at,
                        color: Palette::TEXT_PRIMARY(),
                        clip_bounds: bounds,
                    });
                }
            }
        }
        self.after_chapter(renderer, open, layout, top + layout.height, bounds);
    }

    /// The number or the dot of an item, on the left of its first line.
    fn marker(
        &self,
        renderer: &mut Renderer,
        marker: &str,
        (letters, font): (&Letters, Font),
        at: Point,
        bounds: Rectangle,
    ) {
        let Some(first) = letters.buffer.layout_runs().next() else {
            return;
        };
        let size = letters.size;
        let width = wording::width(marker, size, font);
        let middle = Point::new(
            at.x - letters.size * 0.45 - width / 2.0,
            at.y + first.line_top + first.line_height / 2.0,
        );
        self.write(
            renderer,
            marker.to_string(),
            middle,
            (size, font, Palette::TEXT_MUTED()),
            (width + 2.0, bounds),
        );
    }

    /// The lines under the links, and around the one that the keyboard is on.
    fn links(
        &self,
        renderer: &mut Renderer,
        open: &OpenNovel,
        index: usize,
        letters: &Letters,
        at: Point,
    ) {
        let block = &open.novel.chapters[open.spot.chapter].blocks[index];
        let under = self
            .reader
            .pointer
            .and_then(|at| self.reader.link_under(at));
        for run in block.runs.iter().filter(|run| run.link.is_some()) {
            let link = run.link.map(|link| (index, link));
            let is_under = under == link;
            for part in letters.parts(run.range.clone()) {
                let line = Rectangle {
                    x: at.x + part.x,
                    y: (at.y + part.base + 2.0).round(),
                    width: part.width,
                    height: if is_under { 2.0 } else { 1.0 },
                };
                let shown = if is_under { 1.0 } else { 0.45 };
                renderer.fill_quad(plain(line), link_color().scale_alpha(shown));
                if open.link == link {
                    let around = Rectangle {
                        x: at.x + part.x - 3.0,
                        y: at.y + part.top + 1.0,
                        width: part.width + 6.0,
                        height: part.height - 2.0,
                    };
                    let ring = Quad {
                        bounds: around,
                        border: Border {
                            color: Palette::ACCENT(),
                            width: 2.0,
                            radius: 4.0.into(),
                        },
                        ..Quad::default()
                    };
                    renderer.fill_quad(ring, Color::TRANSPARENT);
                }
            }
        }
    }

    /// What the search found, under the letters.
    fn found(
        &self,
        renderer: &mut Renderer,
        open: &OpenNovel,
        layout: &Layout,
        shown: &Range<usize>,
        corner: Vector,
    ) {
        let Some(find) = open.find() else {
            return;
        };
        for rank in find.in_blocks(open.spot.chapter, shown) {
            let found = &find.matches[rank];
            let Some(letters) = open.letters.get(&found.spot.block) else {
                continue;
            };
            let placed = &layout.blocks[found.spot.block];
            let is_current = find.current == Some(rank);
            for part in letters.parts(found.spot.at..found.end) {
                let mark = Rectangle {
                    x: corner.x + placed.x + part.x - 1.0,
                    y: corner.y + placed.top + part.top + part.height * 0.08,
                    width: part.width + 2.0,
                    height: part.height * 0.84,
                };
                let quad = Quad {
                    bounds: mark,
                    border: Border {
                        color: Palette::WARNING(),
                        width: if is_current { 2.0 } else { 0.0 },
                        radius: 3.0.into(),
                    },
                    ..Quad::default()
                };
                renderer.fill_quad(quad, Palette::WARNING().scale_alpha(0.28));
            }
        }
    }

    fn picture(
        &self,
        renderer: &mut Renderer,
        open: &OpenNovel,
        file: &str,
        words: &str,
        place: Rectangle,
        clip: Rectangle,
    ) {
        let drawn = open
            .pictures
            .get(file)
            .and_then(|known| known.drawn.as_ref());
        match drawn {
            Some(Ok((handle, _))) => {
                renderer.draw_image(Image::new(handle.clone()).snap(true), place, clip);
            }
            Some(Err(())) => {
                let mut quad = plain(place);
                quad.border.color = Palette::BORDER_SUBTLE();
                quad.border.width = 1.0;
                renderer.fill_quad(quad, Color::TRANSPARENT);
                let words = if words.is_empty() {
                    t("novel_no_picture").to_string()
                } else {
                    t_with("novel_picture", &[("words", words)])
                };
                let size = self.typo.sz(13);
                let color = (size, self.typo.regular, Palette::TEXT_MUTED());
                self.write(
                    renderer,
                    words,
                    place.center(),
                    color,
                    (place.width - 12.0, clip),
                );
            }
            None => {
                renderer.fill_quad(plain(place), Palette::TEXT_PRIMARY().scale_alpha(0.05));
            }
        }
    }

    /// Under the last line: the name of the next chapter, or the end.
    fn after_chapter(
        &self,
        renderer: &mut Renderer,
        open: &OpenNovel,
        layout: &Layout,
        end: f32,
        bounds: Rectangle,
    ) {
        // The offer of another book is written there.
        let is_taken = self.reader.offered().is_some();
        if !self.reader.is_whole() || is_taken || end > bounds.y + bounds.height {
            return;
        }
        let words = if open.is_last() {
            t("novel_the_end").to_string()
        } else {
            let next = crate::epub::Spot {
                chapter: open.spot.chapter + 1,
                ..Default::default()
            };
            // A part of the book can be cut in several files, without a name.
            let entries = open.novel.contents.iter();
            let mut entries = entries.filter(|entry| entry.spot.chapter == next.chapter);
            let Some(entry) = entries.next() else {
                return;
            };
            t_with("novel_next", &[("part", &entry.title)])
        };
        let line = layout.setting.size * layout.setting.line;
        let middle = Point::new(bounds.center_x(), end + line * 1.9);
        self.write(
            renderer,
            words,
            middle,
            (self.typo.sz(13), self.typo.regular, Palette::TEXT_MUTED()),
            ((layout.setting.width).max(120.0), bounds),
        );
    }

    /// Hides the lines that come and go at both ends of the window, little by
    /// little: a line is never cut in two.
    fn ends_of_page(&self, renderer: &mut Renderer, layout: &Layout, bounds: Rectangle) {
        let ends = self.reader.ends();
        let paper = page_color();
        let line = layout.setting.size * layout.setting.line;
        let fade = (line * 0.75).min(ends).round();
        let solid = ends - fade;
        let part = |y: f32, height: f32| Rectangle {
            y,
            height,
            ..bounds
        };
        let bottom = bounds.y + bounds.height;
        renderer.fill_quad(plain(part(bounds.y, solid)), paper);
        renderer.fill_quad(plain(part(bottom - solid, solid)), paper);
        let clear = paper.scale_alpha(0.0);
        let toward = |from: Color, to: Color| {
            let down = Linear::new(Radians(std::f32::consts::PI));
            Background::from(down.add_stop(0.0, from).add_stop(1.0, to))
        };
        renderer.fill_quad(plain(part(bounds.y + solid, fade)), toward(paper, clear));
        renderer.fill_quad(plain(part(bottom - ends, fade)), toward(clear, paper));
    }
}
