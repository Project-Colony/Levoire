//! A look elsewhere in a novel: a word that is searched, a link, a chapter chosen
//! in the contents. The place of the reading is kept until the reader goes on from
//! the other one, so a name looked up near the start loses nothing.

use super::OpenNovel;
use crate::epub::Spot;
use crate::library::Place;
use crate::reading::Reader;

/// How many screens have to be read on from a place before it becomes the one
/// kept. One is not enough: it can be the end of what was looked for.
pub const READ_HERE: f32 = 1.5;

/// The share of a book whose end was seen, but not reached by reading.
pub const UNREAD: f64 = 0.99;

/// The place that is kept meanwhile.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    spot: Spot,
    /// The share of the book before it, 1 once it was read to its end.
    share: f64,
    /// How many screens the reader went on from the other place.
    on: f32,
}

/// The place where a look ended, and the one that is kept, each with the share of
/// the book before it.
pub struct LookedAt {
    pub place: Place,
    pub share: f64,
    pub kept: Place,
    pub kept_share: f64,
}

impl Look {
    /// From the place where the reading was left.
    pub fn away_from(spot: Spot, share: f64) -> Self {
        Self {
            spot,
            share,
            on: 0.0,
        }
    }
}

impl OpenNovel {
    /// The reader leaves for another place. Going from there to a third one keeps
    /// the first.
    pub(super) fn look_away(&mut self, page: f32) {
        let share = match self.share(page) {
            share if self.is_read => share,
            share => share.min(UNREAD),
        };
        let look = self.look.get_or_insert(Look::away_from(self.spot, share));
        look.on = 0.0;
    }

    /// The reader went on by so many screens, or back.
    pub(super) fn read_on(&mut self, screens: f32) {
        if let Some(look) = &mut self.look {
            look.on = (look.on + screens).max(0.0);
            if look.on >= READ_HERE {
                self.look = None;
            }
        }
    }

    /// The reader is back where the reading was.
    pub(super) fn end_look_at_home(&mut self) {
        self.look = self.look.filter(|look| look.spot != self.spot);
    }

    /// The place to save, and the share of the book before it.
    pub(super) fn kept(&self, page: f32) -> (Spot, f64) {
        match &self.look {
            Some(look) => (look.spot, look.share),
            None => (self.spot, self.share(page)),
        }
    }
}

impl Reader {
    /// Goes back to the place that is kept, before the book is shown beside the
    /// shelves.
    pub(in crate::reading) fn end_look(&mut self) {
        self.end_document_look();
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return;
        };
        if let Some(look) = open.look.take() {
            open.looked_at = Some(LookedAt {
                place: open.place(open.spot),
                // The last screen was seen, and not reached by reading.
                share: open.share(page).min(UNREAD),
                kept: open.place(look.spot),
                kept_share: look.share,
            });
            open.go_to(look.spot, super::Goal::Top, page);
        }
    }

    /// The place that was only looked at when the book was closed. It is told once.
    pub fn looked_at(&mut self) -> Option<LookedAt> {
        let in_document = self.looked_at.take();
        in_document.or_else(|| self.novel_mut()?.looked_at.take())
    }
}
