//! The file of the open document was written again, as LaTeX and Typst do. The new
//! pages take the place of the old ones, which stay on the screen until then.

use crate::archive::{Archive, BookError};
use crate::i18n::t;
use crate::pdf;
use crate::reader::{self, OpenBook, Opened, Position, Which};
use crate::reading::{Desk, Message, Reader, Stage};
use iced::{Task, task};
use std::path::PathBuf;

/// Tells when the file of a document changes, as long as the handle lives.
pub fn watch(archive: &Archive, path: PathBuf) -> (Task<Message>, Option<task::Handle>) {
    if archive.pdf().is_none() {
        return (Task::none(), None);
    }
    let id = archive.id();
    let changes = Task::run(pdf::changes(path), move |()| Message::Changed(id));
    let (changes, handle) = changes.abortable();
    (changes, Some(handle.abort_on_drop()))
}

impl Reader {
    /// The file is whole again: it is opened aside.
    pub(in crate::reading) fn file_changed(&mut self, archive: u64) -> Task<Message> {
        if self.document().is_none_or(|open| open.id() != archive) {
            return Task::none();
        }
        let path = self.book.path.clone();
        let opening = reader::open(path, self.mode(), self.password.clone());
        Task::perform(opening, move |opened| Message::Reloaded(archive, opened))
    }

    pub(in crate::reading) fn reloaded(
        &mut self,
        archive: u64,
        opened: Result<Opened, BookError>,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        if self.document().is_none_or(|open| open.id() != archive) {
            return Task::none();
        }
        match opened {
            Ok(Opened::Pictures(book)) if book.archive.pdf().is_some() => self.renew(&book, desk),
            // The file is deleted between two versions: the next one tells.
            Err(BookError::Missing) => Task::none(),
            opened => {
                tracing::warn!("the new version of the document does not open: {opened:?}");
                self.say(t("document_not_reloaded").to_string(), None, desk.now);
                Task::none()
            }
        }
    }

    /// Puts the new version in the place of the old one, at the same line.
    fn renew(&mut self, book: &OpenBook, desk: &Desk<'_>) -> Task<Message> {
        self.end_loupe();
        let _ = self.settle(desk);
        self.stop_running();
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let old = open.chapters.current();
        let here = old.position();
        let found = book.find(&open.current.place(here));
        let count = book.archive.page_count();
        let mut reading = old.renewed(count);
        reading.set_sizes((0..count).map(|page| (page, book.archive.page_size(page).ok())));
        reading.go_to(Position {
            offset: here.offset,
            ..found
        });

        let chapter = &mut open.current;
        chapter.look = chapter.look.take().map(|mut look| {
            look.place.position.page = book.find(&look.place).page;
            look
        });
        chapter.archive = book.archive.clone().in_place_of(&chapter.archive);
        chapter.parts.clone_from(&book.parts);
        chapter.words = None;
        // Those of the old pages are nearly right, until the next opening.
        chapter.making = None;
        open.chapters.set_neighbour(Which::Current, reading);
        self.link = None;
        self.peek = None;
        self.touch(desk.now);
        self.say_briefly(t("document_reloaded").to_string(), desk.now);

        let search = self.search_again();
        Task::batch([self.load(), search])
    }
}
