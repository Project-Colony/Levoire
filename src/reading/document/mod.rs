//! What a document in pages, a PDF, has more than a comic: words to search, links,
//! a password, and a file that is written again while it is open. Its pages, the
//! line and the bookmarks are those of a comic.

mod draw;
mod find;
mod links;
mod locked;
mod looking;
mod reload;

pub use draw::PAPER;
pub use find::Find;
pub use links::{Focus, Peek};
pub use locked::{Locked, password_card};
pub use looking::Look;
pub use reload::watch;

use super::{Reader, Stage};
use crate::archive::Archive;

#[cfg(all(test, target_os = "linux"))]
impl Reader {
    pub fn find_state(&self) -> String {
        self.find.as_ref().map(Find::state).unwrap_or_default()
    }

    pub fn peek_page(&self) -> Option<usize> {
        self.peek.as_ref().map(|peek| peek.to.page)
    }

    pub fn pages_counted(&self) -> usize {
        self.document().map_or(0, Archive::page_count)
    }

    /// What was just said over the page.
    pub fn word_said(&self) -> String {
        self.word
            .as_ref()
            .map(|word| word.text.clone())
            .unwrap_or_default()
    }
}

impl Reader {
    /// Whether the open book is a document in pages.
    pub fn is_document(&self) -> bool {
        self.document().is_some()
    }

    fn document(&self) -> Option<&Archive> {
        match &self.stage {
            Stage::Open(open) => {
                let archive = &open.current.archive;
                archive.pdf().map(|_| archive)
            }
            _ => None,
        }
    }
}
