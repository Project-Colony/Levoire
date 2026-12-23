//! Taking back what was done to the books and the folders.

use super::{App, Message};
use crate::i18n::{t, t_with};
use crate::library::{Book, BookId, Command, Place, Progress, SeriesChoice};
use crate::reader::Position;
use crate::reading::Reader;
use crate::wording;
use iced::Task;
use std::path::PathBuf;

/// How many things can be undone.
const MOST: usize = 30;

pub enum Undo {
    Progress(Vec<Given>),
    /// The place kept in a novel after a look at another one, which can be the one
    /// to keep instead.
    Kept(Box<Given>),
    Forgotten(Vec<BookId>),
    /// A folder taken out of the library, with its rank.
    Folder(usize, PathBuf),
}

/// A progress given to a book, and the one it had before.
#[derive(Debug, Clone)]
pub struct Given {
    pub book: BookId,
    pub before: Progress,
    pub after: Progress,
}

impl Given {
    /// Whether the book was not read since: what was read later must not be
    /// lost with the change.
    fn is_untouched(&self, now: &Progress) -> bool {
        // The library can be a moment late.
        *now == self.before
            || (is_near(now.place.position, self.after.place.position)
                && now.finished == self.after.finished)
    }
}

fn is_near(left: Position, right: Position) -> bool {
    left.page == right.page && (left.offset - right.offset).abs() < 0.01
}

impl App {
    /// Says what was just done, and keeps the way to undo it.
    pub(super) fn done(&mut self, undo: Undo, words: String) {
        self.remember(undo);
        self.say(words, true);
    }

    fn remember(&mut self, undo: Undo) {
        if self.undo.len() == MOST {
            self.undo.remove(0);
        }
        self.undo.push(undo);
    }

    /// Takes back the last change that still can be.
    pub(super) fn undo(&mut self) -> Task<Message> {
        while let Some(undo) = self.undo.pop() {
            let mut said = t("undone").to_string();
            let task = match undo {
                Undo::Progress(books) => self.undo_progress(&books),
                Undo::Kept(given) => {
                    let percent = wording::percent(given.before.share);
                    said = t_with("place_moved", &[("percent", &percent)]);
                    self.undo_progress(&[*given])
                }
                Undo::Forgotten(books) => {
                    self.send(Command::SetForgotten {
                        books,
                        forgotten: false,
                    });
                    Some(Task::none())
                }
                Undo::Folder(rank, folder) => {
                    let folders = &mut self.prefs.folders;
                    folders.insert(rank.min(folders.len()), folder);
                    self.folders_changed();
                    Some(Task::none())
                }
            };
            if let Some(task) = task {
                self.say(said, false);
                return task;
            }
        }
        Task::none()
    }

    /// `None` when all the books were read since.
    fn undo_progress(&mut self, books: &[Given]) -> Option<Task<Message>> {
        let library = self.library();
        let back: Vec<(BookId, Progress)> = books
            .iter()
            .filter_map(|given| {
                let (series, index) = library.find(given.book)?;
                let now = &series.books[index].progress;
                let back = Progress {
                    // It can have been opened for the first time meanwhile.
                    opened: given.before.opened.or(now.opened),
                    ..given.before.clone()
                };
                given.is_untouched(now).then_some((given.book, back))
            })
            .collect();
        if back.is_empty() {
            return None;
        }
        // The open book beside the shelves goes back too.
        let shown = self
            .reader
            .as_ref()
            .filter(|reader| !reader.is_whole())
            .map(|reader| reader.book().clone());
        let mut task = Task::none();
        if let Some(book) = shown
            && let Some((_, progress)) = back.iter().find(|(id, _)| *id == book.id)
        {
            let choice = self.choice_of(book.id);
            let book = Book {
                progress: progress.clone(),
                ..book
            };
            let (mut reader, opening) = Reader::open(book, choice, None, self.now);
            reader.set_pace(self.prefs.seconds_per_screen);
            reader.set_novel_choice(self.prefs.novels);
            self.reader = Some(reader);
            task = Task::batch([opening.map(Message::Reading), self.arrange()]);
        }
        self.send(Command::SetProgress(back));
        Some(task)
    }

    /// Opens a book somewhere else than where the reader left it. That place can
    /// be found again.
    pub(super) fn open_at(&mut self, book: Book, choice: SeriesChoice, at: Place) -> Task<Message> {
        if book.progress.is_under_way() {
            self.remember(Undo::Progress(vec![Given {
                book: book.id,
                before: book.progress.clone(),
                after: Progress {
                    place: at.clone(),
                    ..book.progress
                },
            }]));
            self.left_place = Some((book.id, at.clone()));
        }
        self.open(book, choice, Some(at))
    }

    /// After a novel is closed on a place that was only looked at: the other one
    /// is kept, and this one can be, in one click.
    fn offer_looked_at(&mut self) -> bool {
        let Some(reader) = self.reader.as_mut().filter(|reader| !reader.is_secret()) else {
            return false;
        };
        // A book that is read has no place to keep.
        let looked = reader.looked_at().filter(|looked| looked.kept_share < 1.0);
        let Some(looked) = looked else {
            return false;
        };
        let book = reader.book();
        let progress = |place, share| Progress {
            place,
            share,
            ..book.progress.clone()
        };
        let given = Given {
            book: book.id,
            before: progress(looked.place, looked.share),
            after: progress(looked.kept, looked.kept_share),
        };
        let percent = wording::percent(looked.kept_share);
        self.remember(Undo::Kept(Box::new(given)));
        self.say(t_with("place_kept", &[("percent", &percent)]), true);
        if let Some(notice) = &mut self.notice {
            notice.undo = Some("place_keep_other");
        }
        true
    }

    /// After a book is closed: someone who opened it elsewhere by mistake, and
    /// read nothing, gets the old place back in one click.
    pub(super) fn offer_left_place(&mut self) {
        if self.offer_looked_at() {
            self.left_place = None;
            return;
        }
        let Some((book, at)) = self.left_place.take() else {
            return;
        };
        let is_there = self.reader.as_ref().is_some_and(|reader| {
            let position = reader.position();
            reader.book().id == book
                && position.is_some_and(|position| is_near(position, at.position))
        });
        if is_there {
            self.say(t("place_left").to_string(), true);
        }
    }
}
