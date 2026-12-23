//! The links of a document. A place in the file is one step back away, and shows
//! in a small window before it is followed. An address outside is only shown.

use crate::archive::Archive;
use crate::i18n::{t, t_with};
use crate::pdf::{Area, Link, To};
use crate::reader::{PageState, Placed, Position, Which};
use crate::reading::draw::whole_page;
use crate::reading::{Action, Desk, Message, Reader, Stage};
use iced::advanced::image::{Allocation, Handle};
use iced::{Point, Rectangle, Size, Task};

/// The place that a link goes to, as it shows over the page. In logical pixels.
pub const PEEK: Size = Size::new(420.0, 190.0);
/// What shows above the place.
const ABOVE: f32 = 14.0;

/// A link on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focus {
    pub page: usize,
    /// Its rank in the page.
    pub rank: usize,
}

/// What is at the other end of the link under the pointer.
pub struct Peek {
    focus: Focus,
    pub to: Position,
    /// Drawn in a moment.
    pub picture: Option<Handle>,
    _allocation: Option<Allocation>,
}

impl Peek {
    pub(super) fn focus(&self) -> Focus {
        self.focus
    }
}

/// The part of a page that an area takes in the window.
pub fn on_screen(page: Rectangle, [left, top, right, bottom]: Area) -> Rectangle {
    Rectangle {
        x: page.x + left * page.width,
        y: page.y + top * page.height,
        width: (right - left) * page.width,
        height: (bottom - top) * page.height,
    }
}

impl Reader {
    /// The pages of the document in the window, each with its whole place there.
    pub(super) fn pages_on_screen(&self) -> Vec<(Placed, Rectangle)> {
        let Stage::Open(open) = &self.stage else {
            return Vec::new();
        };
        let pages = open.chapters.visible().into_iter();
        let pages = pages.filter(|(which, _)| *which == Which::Current);
        pages
            .map(|(which, placed)| (placed, whole_page(self, which, &placed)))
            .collect()
    }

    pub(super) fn links_of(&self, page: usize) -> &[Link] {
        match &self.stage {
            Stage::Open(open) => match open.page(Which::Current, page) {
                PageState::Ready(picture) => &picture.links,
                _ => &[],
            },
            _ => &[],
        }
    }

    /// The link of a document under a point of the window.
    pub(in crate::reading) fn page_link_under(&self, at: Point) -> Option<Focus> {
        if !self.is_whole() || !self.is_document() || self.loupe.is_some() {
            return None;
        }
        self.pages_on_screen()
            .into_iter()
            .find_map(|(placed, page)| {
                let shown = Rectangle::new(
                    Point::new(placed.x + self.inset, placed.y),
                    Size::new(placed.width, placed.height),
                );
                if !shown.contains(at) {
                    return None;
                }
                let mut links = self.links_of(placed.page).iter();
                let rank =
                    links.position(|link| on_screen(page, link.area).expand(1.0).contains(at))?;
                Some(Focus {
                    page: placed.page,
                    rank,
                })
            })
    }

    pub(super) fn link(&self, focus: Focus) -> Option<&Link> {
        self.links_of(focus.page).get(focus.rank)
    }

    pub(in crate::reading) fn follow_link(
        &mut self,
        focus: Focus,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        let Some(link) = self.link(focus) else {
            return Task::none();
        };
        match link.to.clone() {
            To::Page(page, down) => {
                self.peek = None;
                self.jump(place(page, down), desk)
            }
            To::Address(address) => {
                let words = t_with("novel_address", &[("address", &address)]);
                let copy = Action::Copy(address);
                self.say(words, Some(("novel_copy_address", copy)), desk.now);
                Task::none()
            }
        }
    }

    /// Puts the keyboard on the next link of the window.
    pub(in crate::reading) fn next_page_link(
        &mut self,
        forward: bool,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        let window = Rectangle::with_size(self.size);
        let mut links: Vec<Focus> = Vec::new();
        for (placed, page) in self.pages_on_screen() {
            let known = self.links_of(placed.page).iter().enumerate();
            let shown = known.filter(|(_, link)| on_screen(page, link.area).intersects(&window));
            links.extend(shown.map(|(rank, _)| Focus {
                page: placed.page,
                rank,
            }));
        }
        let known = self
            .link
            .and_then(|link| links.iter().position(|known| *known == link));
        let next = match known {
            Some(rank) if forward => (rank + 1) % links.len(),
            Some(rank) => (rank + links.len() - 1) % links.len(),
            None if forward => 0,
            None => links.len().saturating_sub(1),
        };
        self.link = links.get(next).copied();
        if self.link.is_none() {
            self.say(t("novel_no_link").to_string(), None, desk.now);
        }
        self.peek_at(self.link)
    }

    /// Shows where a link goes, or nothing any more.
    pub(in crate::reading) fn peek_at(&mut self, focus: Option<Focus>) -> Task<Message> {
        if self.peek.as_ref().map(|peek| peek.focus) == focus {
            return Task::none();
        }
        self.peek = None;
        let Some(focus) = focus else {
            return Task::none();
        };
        let Some(To::Page(page, down)) = self.link(focus).map(|link| link.to.clone()) else {
            return Task::none();
        };
        let Some(archive) = self.document().cloned() else {
            return Task::none();
        };
        let to = place(page, down);
        self.peek = Some(Peek {
            focus,
            to,
            picture: None,
            _allocation: None,
        });
        let scale = self.scale;
        Task::perform(
            async move {
                let drawn = tokio::task::spawn_blocking(move || drawn(&archive, to, scale));
                drawn.await.ok().flatten()
            },
            |picture| picture,
        )
        .and_then(|picture| {
            iced_runtime::image::allocate(picture.clone())
                .map(move |allocation| Some((picture.clone(), allocation.ok())))
        })
        .map(move |drawn| Message::Peek(focus, drawn))
    }

    pub(in crate::reading) fn peek_drawn(
        &mut self,
        focus: Focus,
        drawn: Option<(Handle, Option<Allocation>)>,
    ) {
        if let Some(peek) = self.peek.as_mut().filter(|peek| peek.focus == focus)
            && let Some((picture, allocation)) = drawn
        {
            peek.picture = Some(picture);
            peek._allocation = allocation;
        }
    }

    /// The link that the keyboard is on, if it still shows.
    pub fn page_link_in_focus(&self) -> Option<Focus> {
        self.link.filter(|link| self.link(*link).is_some())
    }
}

fn place(page: usize, down: u16) -> Position {
    Position {
        page,
        offset: f64::from(down) / 1000.0,
    }
}

/// The lines around a place, at the size they show.
fn drawn(archive: &Archive, to: Position, scale: f32) -> Option<Handle> {
    let pdf = archive.pdf()?;
    if to.page >= pdf.page_count() {
        return None;
    }
    let (page_width, page_height) = pdf.size(to.page);
    let pixels = |length: f32| (length * scale).round().max(1.0) as u32;
    let width = pixels(PEEK.width);
    let height = (width as f32 * page_height / page_width).round().max(1.0) as u32;
    let rows = pixels(PEEK.height).min(height);
    let top = (to.offset * f64::from(height)) as u32;
    let top = top.saturating_sub(pixels(ABOVE)).min(height - rows);
    let drawn = pdf.draw(to.page, (width, height), top..top + rows).ok()?;
    Some(Handle::from_rgba(width, rows, drawn))
}
