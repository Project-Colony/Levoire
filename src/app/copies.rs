//! The copies of the library in Preferences: saving one, and putting one in the
//! place of the library after showing what it holds.

use super::{App, Message};
use crate::i18n::{t, t_with};
use crate::library::{Command, CopyFacts, CopyProblem};
use crate::platform;
use crate::wording;
use iced::Task;
use std::path::PathBuf;

/// What the user is doing with the copies.
#[derive(Debug, Default)]
pub enum Copies {
    #[default]
    Closed,
    /// Choosing one of those that Levoire made, once they are known.
    Choosing(Option<Vec<CopyFacts>>),
    /// One was chosen: what it holds, before it is restored.
    Chosen(CopyFacts),
    /// It takes the place of the library.
    Restoring,
}

#[derive(Debug, Clone)]
pub enum CopiesMessage {
    Save,
    SavePicked(Option<PathBuf>),
    /// Shows the copies to restore.
    Choose,
    /// Looks for another file.
    Pick,
    Picked(Option<PathBuf>),
    Look(PathBuf),
    Restore,
    Cancel,
}

impl App {
    pub(super) fn copies_message(&mut self, message: CopiesMessage) -> Task<Message> {
        let to_message =
            |make: fn(Option<PathBuf>) -> CopiesMessage| move |path| Message::Copies(make(path));
        match message {
            CopiesMessage::Save => {
                return Task::perform(
                    platform::pick_copy_to_save(),
                    to_message(CopiesMessage::SavePicked),
                );
            }
            CopiesMessage::SavePicked(Some(path)) => self.send(Command::SaveCopy(path)),
            CopiesMessage::Choose => {
                self.copies = Copies::Choosing(None);
                self.send(Command::ListCopies);
            }
            CopiesMessage::Pick => {
                return Task::perform(platform::pick_copy(), to_message(CopiesMessage::Picked));
            }
            CopiesMessage::Picked(Some(path)) | CopiesMessage::Look(path) => {
                self.send(Command::LookAtCopy(path));
            }
            CopiesMessage::SavePicked(None) | CopiesMessage::Picked(None) => {}
            CopiesMessage::Restore => {
                if let Copies::Chosen(copy) = &self.copies {
                    let path = copy.path.clone();
                    // The last place goes in the library, which is copied first.
                    let _ = self.with_reader(|reader, desk| {
                        reader.save(desk);
                        Task::none()
                    });
                    self.send(Command::RestoreCopy(path));
                    self.copies = Copies::Restoring;
                }
            }
            CopiesMessage::Cancel => self.copies = Copies::Closed,
        }
        Task::none()
    }

    pub(super) fn copies_listed(&mut self, copies: Vec<CopyFacts>) {
        if let Copies::Choosing(list) = &mut self.copies {
            *list = Some(copies);
        }
    }

    pub(super) fn copy_found(&mut self, found: Result<CopyFacts, CopyProblem>) {
        match found {
            Ok(copy) => self.copies = Copies::Chosen(copy),
            Err(problem) => self.warn(problem.message()),
        }
    }

    pub(super) fn copy_saved(&mut self, saved: Result<PathBuf, CopyProblem>) {
        match saved {
            Ok(path) => {
                let path = path.display().to_string();
                self.say(t_with("copy_saved", &[("path", &path)]), false);
            }
            Err(problem) => self.warn(problem.message()),
        }
    }

    pub(super) fn copy_restored(&mut self, restored: Result<(), CopyProblem>) -> Task<Message> {
        self.copies = Copies::Closed;
        if let Err(problem) = restored {
            self.warn(problem.message());
            return Task::none();
        }
        // Everything that names a book of before means another one now.
        self.reader = None;
        self.sheet = None;
        self.left_place = None;
        self.undo.clear();
        self.say(t("copy_restored").to_string(), false);
        self.arrange()
    }
}

/// "80 books in 3 series, 11 of them read or begun."
pub fn contents(copy: &CopyFacts) -> String {
    t_with(
        "copy_contents",
        &[
            ("books", &wording::counted("copy_books", copy.books)),
            ("series", &wording::counted("copy_series", copy.series)),
            ("read", &wording::counted("copy_read", copy.read)),
        ],
    )
}

/// "yesterday at 21:04", or that the date is not known.
pub fn date(copy: &CopyFacts) -> String {
    copy.made
        .as_ref()
        .map_or_else(|| t("moment_unknown").to_string(), wording::moment)
}
