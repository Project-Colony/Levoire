//! A look elsewhere in a document: a word that is searched, a link, a line of the
//! contents. As in a novel, the place of the reading is kept until the reader goes
//! on from the other one.

use crate::library::Place;
use crate::reading::novel::{LookedAt, READ_HERE, UNREAD};
use crate::reading::{Reader, Stage};

/// The place that is kept meanwhile.
#[derive(Debug, Clone)]
pub struct Look {
    pub place: Place,
    pub share: f64,
    pub is_read: bool,
    /// How many screens the reader went on from the other place.
    on: f64,
    /// How many screens were above the window at the last move.
    last: f64,
}

impl Reader {
    /// To call before the reader leaves for another place. Going from there to a
    /// third one keeps the first.
    pub(in crate::reading) fn look_elsewhere(&mut self) {
        let Stage::Open(open) = &mut self.stage else {
            return;
        };
        if open.current.archive.pdf().is_none() || open.current.look.is_some() {
            return;
        }
        let reading = open.chapters.current();
        let place = open.current.place(reading.position());
        let (share, is_read) = (reading.progress(), reading.is_read());
        self.look_elsewhere_from(place, share, is_read);
    }

    pub(in crate::reading) fn look_elsewhere_from(
        &mut self,
        place: Place,
        share: f64,
        is_read: bool,
    ) {
        if let Stage::Open(open) = &mut self.stage {
            open.current.look = Some(Look {
                place,
                share,
                is_read,
                on: 0.0,
                last: 0.0,
            });
        }
    }

    /// To call once the reader is at the other place.
    pub(in crate::reading) fn look_from_here(&mut self) {
        let Stage::Open(open) = &mut self.stage else {
            return;
        };
        let reading = open.chapters.current();
        let here = reading.position();
        if let Some(look) = &mut open.current.look {
            look.on = 0.0;
            look.last = reading.screens_read();
            let kept = look.place.position;
            // Back where the reading was.
            if kept.page == here.page && (kept.offset - here.offset).abs() < 0.01 {
                open.current.look = None;
            }
        }
    }

    /// The reader scrolled or turned pages, down or up.
    pub(in crate::reading) fn read_on(&mut self) {
        if let Stage::Open(open) = &mut self.stage
            && let Some(look) = &mut open.current.look
        {
            let now = open.chapters.current().screens_read();
            look.on = (look.on + now - look.last).max(0.0);
            look.last = now;
            if look.on >= f64::from(READ_HERE) {
                open.current.look = None;
            }
        }
    }

    /// The reader goes on past the end: the reading is here.
    pub(in crate::reading) fn settle_here(&mut self) {
        if let Stage::Open(open) = &mut self.stage {
            open.current.look = None;
        }
    }

    /// Goes back to the place that is kept, before the book is shown beside the
    /// shelves.
    pub(in crate::reading) fn end_document_look(&mut self) {
        let Stage::Open(open) = &mut self.stage else {
            return;
        };
        let Some(look) = open.current.look.take() else {
            return;
        };
        let reading = open.chapters.current();
        self.looked_at = Some(LookedAt {
            place: open.current.place(reading.position()),
            share: reading.progress().min(UNREAD),
            kept: look.place.clone(),
            kept_share: look.share,
        });
        open.chapters.go_to(look.place.position);
    }
}
