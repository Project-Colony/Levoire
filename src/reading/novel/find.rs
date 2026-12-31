//! Searching in the open book.

use super::{Message, OpenNovel};
use crate::epub::{MOST_MATCHES, Match, Spot};
use crate::i18n::{t, t_with};
use crate::reader;
use crate::reading::{Desk, Message as Outer, Reader};
use iced::Task;
use iced::task;
use std::ops::Range;

pub struct Find {
    pub query: String,
    pub matches: Vec<Match>,
    /// The one that shows.
    pub current: Option<usize>,
    /// Where the reader was, and whether it was left.
    from: Spot,
    has_left: bool,
    /// Stops the search under way.
    pub search: Option<task::Handle>,
}

impl Find {
    /// "3 / 27", or why there is nothing.
    pub fn state(&self) -> String {
        if self.query.trim().is_empty() {
            return String::new();
        }
        let count = self.matches.len();
        match (self.current, count) {
            _ if self.search.is_some() => t("novel_searching").to_string(),
            (_, 0) => t("novel_not_found").to_string(),
            (current, count) => {
                let rank = (current.unwrap_or(0) + 1).to_string();
                let more = if count == MOST_MATCHES { "+" } else { "" };
                format!("{rank} / {count}{more}")
            }
        }
    }

    /// The matches in a chapter from one block to another.
    pub fn in_blocks(&self, chapter: usize, blocks: &Range<usize>) -> Range<usize> {
        let first = |block: usize| {
            let place = (chapter, block);
            self.matches
                .partition_point(|found| (found.spot.chapter, found.spot.block) < place)
        };
        first(blocks.start)..first(blocks.end)
    }
}

impl OpenNovel {
    pub fn find(&self) -> Option<&Find> {
        self.find.as_ref()
    }
}

impl Reader {
    /// Searches for what is typed, from the place where the search was opened.
    pub(in crate::reading) fn find_in_novel(&mut self, query: String) -> Task<Outer> {
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let spot = open.spot;
        let find = open.find.get_or_insert_with(|| Find {
            query: String::new(),
            matches: Vec::new(),
            current: None,
            from: spot,
            has_left: false,
            search: None,
        });
        if find.query == query {
            return Task::none();
        }
        find.query.clone_from(&query);
        if query.trim().is_empty() {
            find.matches.clear();
            find.current = None;
            find.search = None;
            return Task::none();
        }
        let (novel, id) = (open.novel.clone(), open.id);
        let asked = query.clone();
        let work = reader::aside(move |is_wanted| novel.search(&asked, is_wanted));
        let (task, handle) = Task::perform(work, move |found| {
            Outer::Novel(id, Message::Found(query.clone(), found.unwrap_or_default()))
        })
        .abortable();
        find.search = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn found(
        &mut self,
        query: &str,
        matches: Vec<Match>,
        desk: &Desk<'_>,
    ) -> Task<Outer> {
        let find = self.novel_mut().and_then(|open| open.find.as_mut());
        let Some(find) = find.filter(|find| find.query == query) else {
            return Task::none();
        };
        find.search = None;
        let first = matches.partition_point(|found| found.spot < find.from);
        // After the last one, the search goes on from the start.
        find.current = (!matches.is_empty()).then_some(first % matches.len().max(1));
        find.matches = matches;
        self.show_match(desk)
    }

    pub(in crate::reading) fn next_match(&mut self, forward: bool, desk: &Desk<'_>) -> Task<Outer> {
        let find = self.novel_mut().and_then(|open| open.find.as_mut());
        let Some(find) = find.filter(|find| !find.matches.is_empty()) else {
            return Task::none();
        };
        let count = find.matches.len();
        let next = match find.current {
            Some(rank) if forward => (rank + 1) % count,
            Some(rank) => (rank + count - 1) % count,
            None => 0,
        };
        find.current = Some(next);
        let task = self.show_match(desk);
        if self.panel.is_none()
            && let Some(find) = self.novel().and_then(OpenNovel::find)
        {
            let words = t_with("novel_match", &[("rank", &find.state())]);
            self.say_briefly(words, desk.now);
        }
        task
    }

    /// Goes to the current match. The way back is to the place before the search,
    /// and not to each match.
    fn show_match(&mut self, desk: &Desk<'_>) -> Task<Outer> {
        let here = self.here();
        let find = self.novel_mut().and_then(|open| open.find.as_mut());
        let Some(find) = find else {
            return Task::none();
        };
        let Some(found) = find.current.map(|rank| find.matches[rank]) else {
            return Task::none();
        };
        if !std::mem::replace(&mut find.has_left, true)
            && let Some(here) = here
        {
            self.history.leave(here);
        }
        self.show_novel(found.spot, desk)
    }

    /// Ends the search. False when there was none.
    pub(in crate::reading) fn end_find(&mut self) -> bool {
        self.novel_mut()
            .is_some_and(|open| open.find.take().is_some())
    }
}
