//! What is drawn over the pages of a document: the links, what the search found,
//! and the place that a link goes to.

use super::links::{PEEK, on_screen};
use crate::i18n::t_with;
use crate::reading::draw::{PageView, plain};
use crate::reading::{Open, thread};
use crate::wording;
use colony_ui::theme::Palette;
use iced::advanced::Renderer as _;
use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::renderer::Quad;
use iced::{Border, Color, Point, Rectangle, Renderer, Size, Vector};

/// The paper of a page that is not drawn yet.
pub const PAPER: Color = Color::from_rgb8(0xf4, 0xf4, 0xf2);
/// Around the place that a link goes to.
const EDGE: f32 = 6.0;
/// From the link to that place.
const AWAY: f32 = 10.0;

fn ring(bounds: Rectangle, color: Color, width: f32) -> Quad {
    Quad {
        bounds,
        border: Border {
            color,
            width,
            radius: 3.0.into(),
        },
        ..Quad::default()
    }
}

impl PageView<'_> {
    /// Over the pages, in the place of the window that `bounds` is.
    pub(in crate::reading) fn over_pages(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let reader = self.reader;
        let corner = Vector::new(bounds.x, bounds.y);
        let under = reader.pointer.and_then(|at| reader.page_link_under(at));
        for (placed, page) in reader.pages_on_screen() {
            for (rank, link) in reader.links_of(placed.page).iter().enumerate() {
                let is_one = |focus: Option<super::links::Focus>| {
                    focus.is_some_and(|focus| (focus.page, focus.rank) == (placed.page, rank))
                };
                let area = on_screen(page, link.area) + corner;
                if is_one(reader.link) {
                    let around = ring(area.expand(2.0), Palette::ACCENT(), 2.0);
                    renderer.fill_quad(around, Color::TRANSPARENT);
                }
                if is_one(under) {
                    let line = Rectangle {
                        y: area.y + area.height,
                        height: 2.0,
                        ..area
                    };
                    renderer.fill_quad(plain(line), Palette::ACCENT());
                }
            }
            let Some(find) = reader.find() else {
                continue;
            };
            let first = find.found.partition_point(|found| found.page < placed.page);
            let here = find.found[first..].iter().zip(first..);
            for (found, rank) in here.take_while(|(found, _)| found.page == placed.page) {
                let width = if find.current == Some(rank) { 2.0 } else { 0.0 };
                for area in &found.areas {
                    let mark = on_screen(page, *area).expand(1.0) + corner;
                    // The paper is white whatever the theme.
                    let tint = Palette::WARNING().scale_alpha(0.34);
                    renderer.fill_quad(ring(mark, Palette::WARNING(), width), tint);
                }
            }
        }
    }

    /// The place that the link under the pointer goes to, before it is followed.
    pub(in crate::reading) fn peek(&self, renderer: &mut Renderer, open: &Open, bounds: Rectangle) {
        let reader = self.reader;
        let Some(peek) = &reader.peek else {
            return;
        };
        let link = reader.link(peek.focus());
        let pages = reader.pages_on_screen().into_iter();
        let mut page = pages.filter(|(placed, _)| placed.page == peek.focus().page);
        let (Some(link), Some((_, page))) = (link, page.next()) else {
            return;
        };
        let part = open.current.part_at(peek.to);
        let number = (peek.to.page + 1).to_string();
        let words = match part {
            Some(part) => t_with("document_goes_to", &[("page", &number), ("part", part)]),
            None => t_with("reading_page", &[("page", &number)]),
        };
        let size = self.typo.sz(12);
        let line = size * 1.3 + 10.0;
        let room = (bounds.width - 2.0 * thread::WIDE - 2.0 * EDGE).max(80.0);
        let width = PEEK.width.min(room);
        let picture = Size::new(width, PEEK.height * width / PEEK.width);
        let card = Size::new(picture.width + 2.0 * EDGE, picture.height + line + EDGE);
        let area = on_screen(page, link.area);
        // Under the link, or above it when there is no room.
        let is_low = area.y + area.height + AWAY + card.height > bounds.height;
        let top = if is_low && area.y > card.height + AWAY {
            area.y - AWAY - card.height
        } else {
            (area.y + area.height + AWAY).min(bounds.height - card.height)
        };
        let left = (area.center_x() - card.width / 2.0)
            .min(bounds.width - card.width - thread::WIDE)
            .max(EDGE);
        let card =
            Rectangle::new(Point::new(left, top.max(0.0)), card) + Vector::new(bounds.x, bounds.y);
        renderer.with_layer(bounds, |renderer| {
            let ground = Quad {
                bounds: card,
                border: Border {
                    color: Palette::BORDER_SUBTLE(),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Quad::default()
            };
            renderer.fill_quad(ground, Palette::BG_CARD());
            let font = self.typo.regular;
            let words = wording::fitted(&words, size, font, card.width - 2.0 * EDGE);
            self.write(
                renderer,
                words,
                Point::new(card.center_x(), card.y + card.height - line / 2.0),
                (size, font, Palette::TEXT_PRIMARY()),
                (card.width, bounds),
            );
            let place = Rectangle::new(card.position() + Vector::new(EDGE, EDGE), picture);
            renderer.fill_quad(plain(place), PAPER);
            if let Some(drawn) = &peek.picture {
                renderer.draw_image(Image::new(drawn.clone()).snap(true), place, bounds);
            }
        });
    }
}
