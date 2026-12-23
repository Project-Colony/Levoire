//! Taking back what was done to the books and the folders.

use super::{App, Message};
use crate::i18n::t;
use crate::library::{Book, BookId, Command, Place, Progress, SeriesChoice};
use crate::reading::Reader;
use iced::Task;
use std::path::PathBuf;

/// How many things can be undone.
const MOST: usize = 30;

pub enum Undo {
    Progress(Vec<Given>),
    Forgotten(Vec<BookId>),
    /// A folder taken out of the library, with its rank.
    Folder(usize, PathBuf),
}

/// A progress given to a book, and the one it had before.
#[derive(Debug, Clone, Copy)]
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
            || (is_near(now.place, self.after.place) && now.finished == self.after.finished)
    }
}

fn is_near(left: Place, right: Place) -> bool {
    let (left, right) = (left.position, right.position);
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
            let task = match undo {
                Undo::Progress(books) => self.undo_progress(&books),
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
                self.say(t("undone").to_string(), false);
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
            .filter(|given| {
                library.find(given.book).is_some_and(|(series, index)| {
                    given.is_untouched(&series.books[index].progress)
                })
            })
            .map(|given| (given.book, given.before))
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
                progress: *progress,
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
                before: book.progress,
                after: Progress {
                    place: at,
                    ..book.progress
                },
            }]));
            self.left_place = Some((book.id, at));
        }
        self.open(book, choice, Some(at))
    }

    /// After a book is closed: someone who opened it elsewhere by mistake, and
    /// read nothing, gets the old place back in one click.
    pub(super) fn offer_left_place(&mut self) {
        let Some((book, at)) = self.left_place.take() else {
            return;
        };
        let is_there = self.reader.as_ref().is_some_and(|reader| {
            let position = reader.position();
            reader.book().id == book
                && position.is_some_and(|position| is_near(Place { position, ..at }, at))
        });
        if is_there {
            self.say(t("place_left").to_string(), true);
        }
    }
}
