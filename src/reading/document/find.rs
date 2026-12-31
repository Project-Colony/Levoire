//! Searching in the open document. The places come as they are found, the nearest
//! pages first.

use crate::i18n::{t, t_with};
use crate::pdf::{self, Found, MOST_FOUND, Words};
use crate::reader::Position;
use crate::reading::{Desk, Message, Reader, Stage};
use crate::wording;
use iced::{Task, task};
use std::sync::Arc;

pub struct Find {
    pub query: String,
    /// In the order of the pages.
    pub found: Vec<Found>,
    /// The one that shows.
    pub current: Option<usize>,
    /// Where the reader was, and whether it was left.
    from: Position,
    has_left: bool,
    /// The file changed: what is found again does not move the page.
    is_again: bool,
    /// The pages that are pictures.
    without_words: usize,
    pages: usize,
    /// Stops the search under way.
    search: Option<task::Handle>,
}

impl Find {
    /// "3 / 27", or why there is nothing.
    pub fn state(&self) -> String {
        if self.query.trim().is_empty() {
            return String::new();
        }
        let count = self.found.len();
        if count > 0 {
            let rank = (self.current.unwrap_or(0) + 1).to_string();
            let more = if count >= MOST_FOUND || self.search.is_some() {
                "+"
            } else {
                ""
            };
            return format!("{rank} / {count}{more}");
        }
        if self.search.is_some() {
            return t("novel_searching").to_string();
        }
        match self.without_words {
            0 => t("novel_not_found").to_string(),
            // A scanned document: there is nothing to search in.
            all if all == self.pages => t("document_no_words").to_string(),
            some => wording::counted("document_some_words", some),
        }
    }
}

/// Where a place starts, to put them in order.
fn start(found: &Found) -> (usize, f32) {
    (found.page, found.areas.first().map_or(0.0, |area| area[1]))
}

impl Reader {
    pub(in crate::reading) fn find(&self) -> Option<&Find> {
        self.find.as_ref()
    }

    /// Searches for what is typed, from the place where the search was opened.
    pub(in crate::reading) fn find_in_document(&mut self, query: String) -> Task<Message> {
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let Some(pdf) = open.current.archive.pdf() else {
            return Task::none();
        };
        let words = &mut open.current.words;
        let words = words.get_or_insert_with(|| Arc::new(Words::new(pdf.clone())));
        let words = words.clone();
        let from = open.chapters.current().position();
        let find = self.find.get_or_insert_with(|| Find {
            query: String::new(),
            found: Vec::new(),
            current: None,
            from,
            has_left: false,
            is_again: false,
            without_words: 0,
            pages: pdf.page_count(),
            search: None,
        });
        if find.query == query {
            return Task::none();
        }
        find.query.clone_from(&query);
        find.found.clear();
        find.current = None;
        find.without_words = 0;
        find.search = None;
        find.is_again = false;
        if query.trim().is_empty() {
            return Task::none();
        }
        let id = open.current.archive.id();
        let search = words.search(&query, find.from.page);
        let (task, handle) = Task::run(search, move |search| {
            Message::Searched(id, query.clone(), search)
        })
        .abortable();
        find.search = Some(handle.abort_on_drop());
        task
    }

    /// The same search in the new version of the file.
    pub(super) fn search_again(&mut self) -> Task<Message> {
        let Some(find) = &mut self.find else {
            return Task::none();
        };
        let query = std::mem::take(&mut find.query);
        let task = self.find_in_document(query);
        if let Some(find) = &mut self.find {
            find.is_again = true;
        }
        task
    }

    pub(in crate::reading) fn searched(
        &mut self,
        archive: u64,
        query: &str,
        search: pdf::Search,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        let is_open = self.document().is_some_and(|open| open.id() == archive);
        let find = self.find.as_mut().filter(|_| is_open);
        let Some(find) = find.filter(|find| find.query == query) else {
            return Task::none();
        };
        find.without_words += search.without_words;
        if search.is_over {
            find.search = None;
        }
        let shown = find.current.map(|rank| find.found[rank].clone());
        find.found.extend(search.found);
        find.found.sort_by_key(|found| found.page);
        if let Some(shown) = shown {
            // More places came before it.
            find.current = find.found.iter().position(|found| *found == shown);
            return Task::none();
        }
        let from = (find.from.page, find.from.offset as f32);
        let next = find.found.partition_point(|found| start(found) < from);
        // After the last one, the search goes on from the start: once it is known
        // to be the last.
        find.current = if next < find.found.len() {
            Some(next)
        } else {
            (search.is_over && !find.found.is_empty()).then_some(0)
        };
        if find.is_again {
            return Task::none();
        }
        self.show_found(desk)
    }

    pub(in crate::reading) fn next_found(
        &mut self,
        forward: bool,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        let find = self.find.as_mut().filter(|find| !find.found.is_empty());
        let Some(find) = find else {
            return Task::none();
        };
        let count = find.found.len();
        find.current = Some(match find.current {
            Some(rank) if forward => (rank + 1) % count,
            Some(rank) => (rank + count - 1) % count,
            None => 0,
        });
        let state = find.state();
        let task = self.show_found(desk);
        if self.panel.is_none() {
            self.say_briefly(t_with("novel_match", &[("rank", &state)]), desk.now);
        }
        task
    }

    /// Goes to the current place. The way back is to the place before the search,
    /// and not to each one.
    fn show_found(&mut self, desk: &Desk<'_>) -> Task<Message> {
        let find = self.find.as_mut();
        let Some(find) = find else {
            return Task::none();
        };
        let Some(found) = find.current.map(|rank| find.found[rank].clone()) else {
            return Task::none();
        };
        let is_first = !std::mem::replace(&mut find.has_left, true);
        let _ = self.glide.finish();
        self.landing = None;
        self.stop_running();
        let here = self.here();
        self.look_elsewhere();
        if let Stage::Open(open) = &mut self.stage {
            let part = found.areas.first().copied().unwrap_or_default();
            open.chapters.show(found.page, part);
        }
        self.look_from_here();
        let has_moved = self.here() != here;
        if let Some(here) = here.filter(|_| is_first && has_moved) {
            self.history.leave(here);
        }
        self.after_move(true, None, desk)
    }

    /// Ends the search. False when there was none.
    pub(in crate::reading) fn end_document_find(&mut self) -> bool {
        self.find.take().is_some()
    }
}
