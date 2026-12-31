//! The bookmarks of a novel. Each is a sentence, and a corrected edition has it at
//! another place: they are looked for once, and all that shows a bookmark then has
//! the place in the open book.

use super::{Message, OpenNovel, find, place};
use crate::epub::{Novel, Spot};
use crate::library::Bookmark;
use crate::reader;
use crate::reading::draw::{PageView, plain};
use crate::reading::{Desk, FIELD, Message as Outer, Panel, Reader};
use colony_ui::theme::Palette;
use iced::widget::operation;
use iced::{Point, Rectangle, Renderer, Task, Vector};
use std::ops::Range;

/// The ribbon beside a sentence, and how far from the text it is.
const RIBBON: f32 = 5.0;
const AWAY: f32 = 15.0;

/// Whether a bookmark is where it was put.
fn is_there(novel: &Novel, mark: &Bookmark) -> bool {
    let place = &mark.place;
    let around = place.around.as_ref();
    around.is_none_or(|around| novel.around(novel.spot_at(place.position)) == *around)
}

/// The same bookmark at its place in this edition. One whose words are gone keeps
/// them: another edition can have them again.
fn moved(novel: &Novel, mut mark: Bookmark) -> Bookmark {
    let (spot, is_found) = find(novel, &mark.place, None);
    let around = mark.place.around.take();
    mark.place = place(novel, spot);
    if !is_found {
        mark.place.around = around;
    }
    mark
}

fn in_order(mut marks: Vec<Bookmark>) -> Vec<Bookmark> {
    marks.sort_by(|left, right| {
        let (left, right) = (left.place.position, right.place.position);
        let pages = left.page.cmp(&right.page);
        pages.then(left.offset.total_cmp(&right.offset))
    });
    marks
}

impl OpenNovel {
    /// The sentence of a bookmark in the chapter that is shown.
    fn marked(&self, mark: &Bookmark) -> Option<(usize, Range<usize>)> {
        let position = mark.place.position;
        let is_here = position.page == self.spot.chapter;
        is_here.then(|| self.novel.sentence_of(self.novel.spot_at(position)))?
    }
}

impl Reader {
    /// Gives the bookmarks their places in the open book. Those that are not where
    /// they were are looked for away from the window, and come after the others.
    pub(in crate::reading) fn place_marks(&mut self, marks: Vec<Bookmark>) -> Task<Outer> {
        let Some(open) = self.novel_mut() else {
            self.bookmarks = marks;
            return Task::none();
        };
        let (there, lost): (Vec<_>, Vec<_>) = marks
            .into_iter()
            .partition(|mark| is_there(&open.novel, mark));
        open.marks = None;
        let mut task = Task::none();
        if !lost.is_empty() {
            let (novel, id, known) = (open.novel.clone(), open.id, there.clone());
            let work = reader::aside(move |is_wanted| {
                let lost = lost.into_iter().take_while(|_| is_wanted());
                let lost = lost.map(|mark| moved(&novel, mark));
                in_order(known.into_iter().chain(lost).collect())
            });
            let (search, handle) = Task::perform(work, move |marks| {
                Outer::Novel(id, Message::Marks(marks.unwrap_or_default()))
            })
            .abortable();
            open.marks = Some(handle.abort_on_drop());
            task = search;
        }
        self.bookmarks = there;
        task
    }

    pub(super) fn marks_found(&mut self, marks: Vec<Bookmark>) {
        if let Some(open) = self.novel_mut() {
            open.marks = None;
        }
        self.bookmarks = marks;
    }

    /// A bookmark on the sentence under the pointer. When it has one already, its
    /// note opens, with a way to remove it.
    pub(in crate::reading) fn mark_at(&mut self, at: Point, desk: &Desk<'_>) -> Task<Outer> {
        // The last one is on its way to the library.
        if self.noting {
            return Task::none();
        }
        let Some(open) = self.novel() else {
            return Task::none();
        };
        let (x, y) = self.point_of_text(at);
        let Some((block, at)) = open.text_at(x, y) else {
            return Task::none();
        };
        let chapter = open.spot.chapter;
        let sentence = open.novel.sentence_of(Spot { chapter, block, at });
        let known = sentence.as_ref().and_then(|sentence| {
            let mut marks = self.bookmarks.iter();
            marks.find(|mark| open.marked(mark).as_ref() == Some(sentence))
        });
        if let Some(mark) = known {
            self.panel = Some(Panel::Note {
                book: self.book.id,
                bookmark: mark.id,
                note: mark.note.clone(),
                is_new: false,
            });
            return operation::focus(FIELD);
        }
        let start = sentence.filter(|(own, _)| *own == block);
        let at = start.map_or(at, |(_, range)| range.start);
        self.add_novel_mark(Spot { chapter, block, at }, desk);
        Task::none()
    }
}

impl PageView<'_> {
    /// The sentences that have a bookmark: a light ground, and a ribbon beside
    /// them.
    pub(super) fn marked_sentences(
        &self,
        renderer: &mut Renderer,
        open: &OpenNovel,
        shown: &Range<usize>,
        corner: Vector,
    ) {
        use iced::advanced::Renderer as _;

        let Some(layout) = open.layout() else {
            return;
        };
        for mark in &self.reader.bookmarks {
            let Some((block, range)) = open.marked(mark) else {
                continue;
            };
            let Some(letters) = open.letters.get(&block).filter(|_| shown.contains(&block)) else {
                continue;
            };
            let placed = &layout.blocks[block];
            for (rank, part) in letters.parts(range).into_iter().enumerate() {
                let top = corner.y + placed.top + part.top;
                let ground = Rectangle {
                    x: corner.x + placed.x + part.x - 1.0,
                    y: top + part.height * 0.08,
                    width: part.width + 2.0,
                    height: part.height * 0.84,
                };
                renderer.fill_quad(plain(ground), Palette::ERROR_LIGHT().scale_alpha(0.13));
                if rank == 0 && self.reader.is_whole() {
                    let ribbon = Rectangle {
                        x: corner.x - AWAY,
                        width: RIBBON,
                        ..ground
                    };
                    renderer.fill_quad(plain(ribbon), Palette::ERROR_LIGHT());
                }
            }
        }
    }
}
