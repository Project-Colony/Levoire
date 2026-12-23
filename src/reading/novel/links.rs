//! The links of a novel: a note opens over the page, a place in the book is one
//! step back away, and an address outside is only shown.

use super::OpenNovel;
use crate::epub::{Block, Kind, Spot, To};
use crate::i18n::{t, t_with};
use crate::reading::{Action, Desk, Message as Outer, Panel, Reader};
use iced::{Point, Task};

/// A link this short is the mark of a note: "1", "[12]", "*".
const SHORT: usize = 6;
/// The most that is shown of a note.
const NOTE: usize = 6_000;

/// A note over the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub paragraphs: Vec<String>,
    /// Where it is in the book.
    pub spot: Spot,
    /// Its mark is in the lower half of the window: the note is written above it.
    pub is_above: bool,
}

impl OpenNovel {
    /// The block with a point of the window, and the place in its text.
    fn text_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let layout = self.layout()?;
        let y = y + self.scroll;
        let block = layout.between(y, y + 1.0).next()?;
        let placed = &layout.blocks[block];
        let letters = self.letters.get(&block)?;
        Some((block, letters.at(x - placed.x, y - placed.top)?))
    }

    /// The link under a point.
    pub(super) fn link_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let (block, at) = self.text_at(x, y)?;
        let runs = &self.novel.chapters[self.spot.chapter].blocks[block].runs;
        let run = runs.iter().find(|run| run.range.contains(&at))?;
        Some((block, run.link?))
    }

    /// The links whose words are in the window, in the order of the text.
    fn links_in_sight(&self, page: f32) -> Vec<(usize, usize)> {
        let Some(layout) = self.layout() else {
            return Vec::new();
        };
        let (from, to) = (self.scroll, self.scroll + page);
        let blocks = &self.novel.chapters[self.spot.chapter].blocks;
        let mut links = Vec::new();
        for block in layout.between(from, to) {
            let Some(letters) = self.letters.get(&block) else {
                continue;
            };
            for run in &blocks[block].runs {
                let Some(link) = run
                    .link
                    .filter(|link| links.last() != Some(&(block, *link)))
                else {
                    continue;
                };
                let mut parts = letters.parts(run.range.clone()).into_iter();
                let top = layout.blocks[block].top;
                if parts.any(|part| top + part.top >= from && top + part.top + part.height <= to) {
                    links.push((block, link));
                }
            }
        }
        links
    }

    /// Whether a link is in the lower half of the window.
    fn is_low(&self, (block, link): (usize, usize), page: f32) -> bool {
        let block_runs = &self.novel.chapters[self.spot.chapter].blocks[block].runs;
        let run = block_runs.iter().find(|run| run.link == Some(link));
        let place = run.zip(self.letters.get(&block)).zip(self.layout());
        let parts = place.map(|((run, letters), layout)| {
            let parts = letters.parts(run.range.clone()).into_iter();
            let bottoms = parts.map(|part| layout.blocks[block].top + part.top + part.height);
            bottoms.fold(0.0, f32::max)
        });
        parts.is_some_and(|bottom| bottom - self.scroll > page / 2.0)
    }

    /// The words of a link.
    fn words_of(&self, (block, link): (usize, usize)) -> String {
        let block = &self.novel.chapters[self.spot.chapter].blocks[block];
        let runs = block.runs.iter().filter(|run| run.link == Some(link));
        runs.map(|run| &block.text[run.range.clone()]).collect()
    }

    /// The note that a link goes to, when it is one.
    fn note(&self, link: (usize, usize), file: &str, anchor: &str, is_said: bool) -> Option<Note> {
        let spot = self.novel.find(file, anchor)?;
        let chapter = &self.novel.chapters[spot.chapter];
        let anchor = chapter.anchors.get(anchor)?;
        let words = self.words_of(link);
        let words = words.trim();
        let is_mark = words.chars().count() <= SHORT
            && words
                .chars()
                .filter(|letter| letter.is_alphabetic())
                .count()
                <= 1;
        // "Chapitre 2" of a table of contents is short too, but not a mark. And a
        // note does not point to its own mark, further up.
        let is_further = (spot.chapter, spot.block) > (self.spot.chapter, link.0);
        if !is_said && !(is_mark && is_further) {
            return None;
        }
        let blocks = chapter.blocks.get(anchor.block..anchor.end)?;
        let mut left = NOTE;
        let paragraphs = blocks.iter().filter_map(|block| {
            let words: String = words_of_a_note(block).chars().take(left).collect();
            left -= words.chars().count();
            (!words.is_empty()).then_some(words)
        });
        let paragraphs: Vec<String> = paragraphs.collect();
        (!paragraphs.is_empty()).then_some(Note {
            paragraphs,
            spot,
            is_above: false,
        })
    }
}

/// Without the arrow that goes back to the text.
fn words_of_a_note(block: &Block) -> String {
    let is_arrow = |words: &str| {
        let words = words.trim();
        words.chars().count() <= 2 && !words.chars().any(char::is_alphanumeric)
    };
    let runs = block.runs.iter();
    let words = runs.filter_map(|run| {
        let words = &block.text[run.range.clone()];
        (run.link.is_none() || !is_arrow(words)).then_some(words)
    });
    let words: String = words.collect();
    match &block.kind {
        Kind::Item(marker) if marker != "•" => format!("{marker} {}", words.trim()),
        _ => words.trim().to_string(),
    }
}

impl Reader {
    /// The point of a novel that is at a point of the window.
    pub(super) fn point_of_text(&self, at: Point) -> (f32, f32) {
        (at.x - self.column_left(), at.y - self.ends())
    }

    /// The left side of the column.
    pub(super) fn column_left(&self) -> f32 {
        let width = self.novel().and_then(OpenNovel::layout);
        let width = width.map_or(0.0, |layout| layout.setting.width);
        ((self.size.width - width) / 2.0).round()
    }

    pub(in crate::reading) fn link_under(&self, at: Point) -> Option<(usize, usize)> {
        let (x, y) = self.point_of_text(at);
        self.novel()?.link_at(x, y)
    }

    pub(in crate::reading) fn follow(
        &mut self,
        (block, link): (usize, usize),
        desk: &Desk<'_>,
    ) -> Task<Outer> {
        let Some(open) = self.novel() else {
            return Task::none();
        };
        let Some(known) = open.novel.chapters[open.spot.chapter].links.get(link) else {
            return Task::none();
        };
        match &known.to {
            To::Outside(address) => {
                let words = t_with("novel_address", &[("address", address)]);
                let copy = Action::Copy(address.clone());
                self.say(words, Some(("novel_copy_address", copy)), desk.now);
                Task::none()
            }
            To::Inside { file, anchor } => {
                if let Some(note) = open.note((block, link), file, anchor, known.is_note) {
                    let is_above = open.is_low((block, link), self.page_height());
                    self.panel = Some(Panel::FootNote(Note { is_above, ..note }));
                    return Task::none();
                }
                match open.novel.find(file, anchor) {
                    Some(spot) => self.jump_novel(spot, desk),
                    None => {
                        self.say(t("novel_no_such_place").to_string(), None, desk.now);
                        Task::none()
                    }
                }
            }
        }
    }

    /// Puts the keyboard on the next link of the window.
    pub(in crate::reading) fn next_link(&mut self, forward: bool, desk: &Desk<'_>) {
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return;
        };
        let links = open.links_in_sight(page);
        let known = open
            .link
            .and_then(|link| links.iter().position(|known| *known == link));
        let next = match known {
            Some(rank) if forward => (rank + 1) % links.len(),
            Some(rank) => (rank + links.len() - 1) % links.len(),
            None if forward => 0,
            None => links.len().saturating_sub(1),
        };
        open.link = links.get(next).copied();
        if links.is_empty() {
            self.say(t("novel_no_link").to_string(), None, desk.now);
        }
    }

    /// Whether a note is written at the top of the window.
    pub fn has_note_above(&self) -> bool {
        matches!(&self.panel, Some(Panel::FootNote(note)) if note.is_above)
    }

    /// The link that the keyboard is on.
    pub fn link_in_focus(&self) -> Option<(usize, usize)> {
        self.novel()?.link
    }

    /// A bookmark on the sentence under the pointer.
    pub(in crate::reading) fn mark_at(&mut self, at: Point, desk: &Desk<'_>) {
        let (x, y) = self.point_of_text(at);
        let spot = self.novel().and_then(|open| {
            let (block, at) = open.text_at(x, y)?;
            Some(Spot {
                chapter: open.spot.chapter,
                block,
                at,
            })
        });
        if let Some(spot) = spot {
            self.add_novel_mark(spot, desk);
        }
    }
}
