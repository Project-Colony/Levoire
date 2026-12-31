//! A novel in the same bare view as a comic: one chapter at a time, a column of
//! text that scrolls and stops between two lines.
//!
//! The place of the reader is a letter of the text ([`Spot`]). Everything else is
//! made from it again when the size of the window or of the letters changes.

mod draw;
mod find;
mod fonts;
mod layout;
mod links;
mod looking;
mod marks;
mod moving;
mod panels;
mod thread;

pub use draw::page_color;
pub use links::Note;
pub use looking::{LookedAt, READ_HERE, UNREAD};
pub use panels::{bar, find_card, note_card};
pub use thread::{is_on_a_name, mark_near};

use super::{Desk, Message as Outer, Reader, Stage};
use crate::epub::{Kind, Match, Novel, Spot};
use crate::i18n::{t, t_with};
use crate::library::{Bookmark, Command, NewMark, Place};
use crate::picture::{self, PageError, PageSize};
use crate::reader::{self, Position};
use find::Find;
use iced::advanced::image::{Allocation, Handle};
use iced::time::Instant;
use iced::{Task, task};
use layout::{Layout, Letters, Setting};
use looking::Look;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The size of the letters, before what the user chose: in the window, and in the
/// small book beside the shelves.
const LETTERS: f32 = 18.0;
const SMALL_LETTERS: f32 = 13.5;
/// The space at the edges of the window.
const SIDE: f32 = 26.0;
/// The space above the text at rest and under it, where the lines that come and
/// go fade.
const ENDS: f32 = 60.0;
/// For the words after the end of a chapter, in lines.
const TAIL: f32 = 3.6;

/// In a window with less room than this, a few words are left out.
const NARROW: f32 = 480.0;
/// The pictures kept when they are not in the window any more.
const MOST_PICTURES: usize = 12;

const SIZES: (f32, f32) = (0.6, 2.6);
const LINES: [f32; 4] = [1.35, 1.55, 1.75, 2.0];
/// Letters in a line.
const COLUMNS: [f32; 3] = [52.0, 70.0, 92.0];

/// How all the novels are shown. It is kept in the preferences.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// Next to the usual size.
    pub size: f32,
    /// The height of a line next to that of its letters.
    pub line: f32,
    /// How many letters a line has, more or less.
    pub column: f32,
    /// Without an answer, both sides are straight, but not with the font for
    /// dyslexia: the holes between the words are what its readers want to avoid.
    pub is_justified: Option<bool>,
    /// With the font of a book, or the one of the window.
    pub is_serif: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            size: 1.0,
            line: LINES[1],
            column: COLUMNS[1],
            is_justified: None,
            is_serif: true,
        }
    }
}

impl Choice {
    pub fn is_justified(&self) -> bool {
        self.is_justified
            .unwrap_or_else(|| !colony_ui::fonts::is_dyslexia_font())
    }

    /// What a file by hand can hold is brought back to what makes sense.
    fn sound(self) -> Self {
        let near = |value: f32, known: &[f32], usual: f32| {
            let mut known = known.iter().copied();
            known
                .find(|known| (known - value).abs() < 0.01)
                .unwrap_or(usual)
        };
        let usual = Self::default();
        Self {
            size: if self.size.is_finite() {
                self.size.clamp(SIZES.0, SIZES.1)
            } else {
                usual.size
            },
            line: near(self.line, &LINES, usual.line),
            column: near(self.column, &COLUMNS, usual.column),
            ..self
        }
    }
}

/// A change of [`Choice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Larger,
    Smaller,
    UsualSize,
    /// The next height of a line, and the next width of the column.
    Line,
    Column,
    Justified,
    Serif,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// The lines of a chapter. `None` when nobody waited for them any more.
    Laid(usize, Option<Arc<Layout>>),
    /// A picture, or `None` when it cannot be read.
    Picture(String, Option<(Handle, Option<Allocation>)>),
    Found(String, Vec<Match>),
    /// The bookmarks at their places in this edition.
    Marks(Vec<Bookmark>),
}

/// A picture of the book, once it was asked for.
struct Picture {
    /// The width it was made for, in real pixels.
    width: u32,
    /// `None` until it is there. The error is for good.
    drawn: Option<Result<(Handle, Option<Allocation>), ()>>,
}

/// Where the window goes in a chapter once its lines are known.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    /// The line of the place at the top.
    Top,
    /// The last screen.
    End,
    /// The place in sight, with what is before it.
    Show(Spot),
}

pub struct OpenNovel {
    novel: Arc<Novel>,
    /// Tells what was asked for this book from what was for another one.
    id: u64,
    /// The file as it was opened.
    fingerprint: u32,
    /// The first line in the window.
    spot: Spot,
    /// How much of this line is above the window.
    within: f32,
    /// What is above the window, in the chapter.
    scroll: f32,
    goal: Goal,
    /// Those of the chapter and of the ones around it.
    layouts: HashMap<usize, Arc<Layout>>,
    asked: HashMap<usize, (Setting, task::Handle)>,
    /// The letters of the blocks in the window.
    letters: HashMap<usize, Letters>,
    /// The tops of the screens left with the space bar.
    steps: Vec<f32>,
    /// Where the movement under way stops.
    landing: Option<f32>,
    pictures: HashMap<String, Picture>,
    find: Option<Find>,
    /// Stops looking for the bookmarks that are not where they were.
    marks: Option<task::Handle>,
    /// The link that the keyboard is on, by its block and its rank.
    link: Option<(usize, usize)>,
    /// The contents beside the line, with the one that the arrows are on.
    cursor: Option<usize>,
    /// The place reached is only looked at, and another one is kept.
    look: Option<Look>,
    looked_at: Option<LookedAt>,
    /// The reader moved on from the place that was opened, or reached by a jump.
    has_moved: bool,
    is_read: bool,
}

impl OpenNovel {
    fn new(novel: Arc<Novel>, spot: Spot, fingerprint: u32) -> Self {
        static OPENED: AtomicU64 = AtomicU64::new(0);
        Self {
            id: OPENED.fetch_add(1, Ordering::Relaxed),
            fingerprint,
            spot: novel.seen(spot),
            within: 0.0,
            scroll: 0.0,
            goal: Goal::Top,
            layouts: HashMap::new(),
            asked: HashMap::new(),
            letters: HashMap::new(),
            steps: Vec::new(),
            landing: None,
            pictures: HashMap::new(),
            find: None,
            marks: None,
            link: None,
            cursor: None,
            look: None,
            looked_at: None,
            has_moved: false,
            is_read: false,
            novel,
        }
    }

    fn layout(&self) -> Option<&Arc<Layout>> {
        self.layouts.get(&self.spot.chapter)
    }

    fn is_last(&self) -> bool {
        self.novel.next_to(self.spot.chapter, true).is_none()
    }

    /// The share of the book that is read, for the line at the edge: the end once
    /// it shows.
    fn share(&self, page: f32) -> f64 {
        if self.is_last() && self.is_at_end(page) {
            1.0
        } else {
            self.novel.share(self.spot)
        }
    }
}

impl Reader {
    pub(super) fn novel(&self) -> Option<&OpenNovel> {
        match &self.stage {
            Stage::Text(open) => Some(open),
            _ => None,
        }
    }

    pub(super) fn novel_mut(&mut self) -> Option<&mut OpenNovel> {
        match &mut self.stage {
            Stage::Text(open) => Some(open),
            _ => None,
        }
    }

    /// Whether the open book is a novel.
    pub fn is_text(&self) -> bool {
        matches!(self.stage, Stage::Text(_))
    }

    pub fn novel_choice(&self) -> Choice {
        self.novel_choice
    }

    pub fn set_novel_choice(&mut self, choice: Choice) {
        self.novel_choice = choice.sound();
    }

    pub(super) fn opened_novel(&mut self, novel: Arc<Novel>, desk: &Desk<'_>) -> Task<Outer> {
        let Stage::Opening { at, left, .. } = &self.stage else {
            return Task::none();
        };
        let progress = &self.book.progress;
        let is_saved = progress.is_under_way() && *at == progress.start();
        let share = is_saved.then_some(progress.share);
        let is_start = *at == Place::default();
        let (spot, is_found) = if is_start {
            (novel.start(), true)
        } else {
            find(&novel, at, share)
        };
        let left = left.as_ref().filter(|left| *left != at);
        let left = left.map(|left| find(&novel, left, Some(progress.share)).0);
        // Someone who starts the book over leaves the old place. A bookmark can be
        // for a look, also one on the first line.
        let look = left.filter(|_| !is_start);
        let look = look.map(|left| Look::away_from(left, progress.share));
        if !is_found {
            self.say(t("novel_place_lost").to_string(), None, desk.now);
        } else if self.is_whole() && self.is_new {
            self.present_novel(desk);
        }
        let mut open = OpenNovel::new(novel, spot, self.book.fingerprint);
        open.look = look;
        if let Some(left) = left {
            self.history.leave(super::history::Spot {
                book: self.book.id,
                place: open.place(left),
            });
        }
        if open.novel.is_partial && self.is_whole() {
            self.say(t("novel_partial").to_string(), None, desk.now);
        }
        self.stage = Stage::Text(Box::new(open));
        (desk.send)(Command::ListBookmarks(self.book.id));
        self.arrange_novel()
    }

    /// How to leave, when it is the first book of all.
    fn present_novel(&mut self, desk: &Desk<'_>) {
        let mut books = desk.library.series.iter().flat_map(|series| &series.books);
        if !books.any(|book| book.id != self.book.id && book.progress.opened.is_some()) {
            self.say(t("reading_how_to_leave").to_string(), None, desk.now);
        }
    }

    // The lines.

    /// The room for the text at rest.
    pub(super) fn page_height(&self) -> f32 {
        (self.size.height - 2.0 * self.ends()).max(40.0)
    }

    pub(super) fn ends(&self) -> f32 {
        ENDS.min(self.size.height * 0.09).round()
    }

    /// The size and the width of the text, for the window as it is.
    fn setting(&self) -> Setting {
        let choice = self.novel_choice;
        let is_small = !self.is_whole();
        let scale = crate::wording::typography().scale;
        let size = if is_small {
            SMALL_LETTERS * scale
        } else {
            LETTERS * scale * choice.size
        };
        let side = if is_small { 0.0 } else { SIDE };
        let room = self.view_size().width - 2.0 * side;
        Setting::new(room, self.page_height(), choice, size)
    }

    /// Asks for the lines of the chapter and of the ones around it, when they are
    /// not known for this size.
    pub fn arrange_novel(&mut self) -> Task<Outer> {
        if !self.settled || self.size == iced::Size::ZERO || !self.is_text() {
            return Task::none();
        }
        let setting = self.setting();
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let here = open.spot.chapter;
        let next = |forward| open.novel.next_to(here, forward);
        let around = [Some(here), next(true), next(false)];
        let around: Vec<usize> = around.into_iter().flatten().collect();
        open.layouts.retain(|chapter, _| around.contains(chapter));
        open.asked.retain(|chapter, _| around.contains(chapter));
        let mut tasks = Vec::new();
        for chapter in around {
            let is_known = open.layouts.get(&chapter);
            let is_asked = open.asked.get(&chapter);
            if is_known.is_some_and(|known| known.setting == setting)
                || is_asked.is_some_and(|(asked, _)| *asked == setting)
            {
                continue;
            }
            let (novel, id) = (open.novel.clone(), open.id);
            let work = reader::aside(move |is_wanted| {
                let chapter = &novel.chapters[chapter];
                // One ornament can come back a thousand times.
                let known = RefCell::new(HashMap::new());
                let size_of = |file: &str| {
                    let mut known = known.borrow_mut();
                    let size = known.entry(file.to_string());
                    *size.or_insert_with(|| size_of(&novel, file))
                };
                layout::lay_out(chapter, setting, &size_of, is_wanted).map(Arc::new)
            });
            let (task, handle) = Task::perform(work, move |laid| {
                Outer::Novel(id, Message::Laid(chapter, laid.flatten()))
            })
            .abortable();
            open.asked
                .insert(chapter, (setting, handle.abort_on_drop()));
            tasks.push(task);
        }
        Task::batch(tasks)
    }

    pub(super) fn novel_message(
        &mut self,
        id: u64,
        message: Message,
        desk: &Desk<'_>,
    ) -> Task<Outer> {
        if self.novel().is_none_or(|open| open.id != id) {
            return Task::none();
        }
        match message {
            Message::Laid(chapter, laid) => self.laid(chapter, laid, desk),
            Message::Picture(file, picture) => {
                if let Some(known) = self
                    .novel_mut()
                    .and_then(|open| open.pictures.get_mut(&file))
                {
                    known.drawn = Some(picture.ok_or(()));
                }
                Task::none()
            }
            Message::Found(query, matches) => self.found(&query, matches, desk),
            Message::Marks(marks) => {
                self.marks_found(marks);
                Task::none()
            }
        }
    }

    fn laid(&mut self, chapter: usize, laid: Option<Arc<Layout>>, desk: &Desk<'_>) -> Task<Outer> {
        let page = self.page_height();
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let Some(laid) = laid else {
            return Task::none();
        };
        // The size changed again since.
        if open
            .asked
            .get(&chapter)
            .is_none_or(|(asked, _)| *asked != laid.setting)
        {
            return Task::none();
        }
        open.asked.remove(&chapter);
        open.layouts.insert(chapter, laid);
        if chapter != open.spot.chapter {
            return Task::none();
        }
        open.letters.clear();
        open.steps.clear();
        open.landing = None;
        open.settle(page);
        let _ = self.glide.finish();
        self.see_the_end(desk);
        self.load_novel()
    }

    /// What the window shows: the letters of its paragraphs, and its pictures.
    pub(super) fn load_novel(&mut self) -> Task<Outer> {
        let (height, scale) = (self.size.height, self.scale);
        let Some(open) = self.novel_mut() else {
            return Task::none();
        };
        let Some(layout) = open.layout().cloned() else {
            return Task::none();
        };
        let shown = layout.between(open.scroll - height, open.scroll + 2.0 * height);
        open.letters.retain(|block, _| shown.contains(block));
        let chapter = &open.novel.chapters[open.spot.chapter];
        let mut tasks = Vec::new();
        if open.pictures.len() > MOST_PICTURES {
            let is_shown = |file: &String| {
                let mut blocks = chapter.blocks[shown.clone()].iter();
                blocks.any(|block| matches!(&block.kind, Kind::Picture { file: known, .. } if known == file))
            };
            open.pictures.retain(|file, _| is_shown(file));
        }
        for block in shown {
            if let Kind::Picture { file, .. } = &chapter.blocks[block].kind {
                let width = (layout.blocks[block].width * scale).round().max(1.0) as u32;
                let known = open.pictures.get(file);
                if known.is_some_and(|known| known.width >= width) {
                    continue;
                }
                // The one there stays until the larger one comes.
                let drawn = open.pictures.remove(file).and_then(|known| known.drawn);
                open.pictures.insert(file.clone(), Picture { width, drawn });
                tasks.push(draw_picture(&open.novel, open.id, file.clone(), width));
            } else {
                let letters = &mut open.letters;
                letters
                    .entry(block)
                    .or_insert_with(|| layout.letters(chapter, block));
            }
        }
        Task::batch(tasks)
    }

    /// Whether what the window shows is still to come.
    #[cfg(test)]
    pub(super) fn is_novel_loading(&self) -> bool {
        self.novel().is_some_and(|open| {
            !open.asked.is_empty()
                || open.marks.is_some()
                || open
                    .pictures
                    .values()
                    .any(|picture| picture.drawn.is_none())
        })
    }

    #[cfg(test)]
    pub fn bookmarks(&self) -> &[Bookmark] {
        &self.bookmarks
    }

    /// What the button of the last words does.
    #[cfg(test)]
    pub fn offered_action(&self) -> Option<super::Action> {
        let (_, action) = self.word.as_ref()?.button.as_ref()?;
        Some(action.clone())
    }

    /// The words at the top of the window.
    #[cfg(test)]
    pub fn words_here(&self) -> String {
        self.novel()
            .map_or_else(String::new, |open| open.novel.around(open.spot))
    }

    // The place.

    pub(super) fn novel_position(&self) -> Option<Position> {
        let open = self.novel()?;
        Some(open.novel.position(open.spot))
    }

    /// Saves the place that is kept, with the letters that find it again.
    pub(super) fn save_novel(&self, desk: &Desk<'_>) {
        let Some(open) = self.novel() else {
            return;
        };
        let (spot, share) = open.kept(self.page_height());
        let is_over = share >= 1.0;
        // The end that is only seen after a jump is not read.
        let is_read = open.is_read && !open.novel.is_partial;
        let share = if is_over && !is_read {
            looking::UNREAD
        } else {
            share
        };
        (desk.send)(Command::SavePlace {
            book: self.book.id,
            place: open.place(spot),
            share,
            is_read,
        });
    }

    /// Adds a bookmark on a sentence, and asks for its note.
    fn add_novel_mark(&mut self, spot: Spot, desk: &Desk<'_>) {
        if self.is_secret {
            self.say(t("secret_no_bookmark").to_string(), None, desk.now);
            return;
        }
        let Some(open) = self.novel() else {
            return;
        };
        let mark = NewMark {
            place: open.place(spot),
            note: String::new(),
            sentence: open.novel.sentence_at(spot),
        };
        (desk.send)(Command::AddBookmark(self.book.id, mark));
        self.noting = true;
    }

    /// The bookmark on what shows at the top of the window, or a new one there.
    pub(super) fn toggle_novel_mark(&mut self, desk: &Desk<'_>) {
        if let Some(mark) = self.bookmark_here() {
            self.remove_bookmark(mark.id, desk);
            self.panel = None;
        } else if let Some(open) = self.novel() {
            self.add_novel_mark(open.spot, desk);
        }
    }

    /// Whether a bookmark is on the first line of the window.
    pub(super) fn is_on_first_line(&self, position: Position) -> bool {
        let Some(open) = self.novel() else {
            return false;
        };
        let spot = open.novel.spot_at(position);
        if (spot.chapter, spot.block) != (open.spot.chapter, open.spot.block) {
            return false;
        }
        let row = |at| {
            open.layout()
                .and_then(|layout| layout.row_of(spot.block, at))
        };
        row(spot.at) == row(open.spot.at)
    }

    pub(super) fn novel_place(&self, spot: Spot) -> Option<Place> {
        Some(self.novel()?.place(spot))
    }

    pub(super) fn novel_spot(&self) -> Option<Spot> {
        Some(self.novel()?.spot)
    }

    pub(super) fn novel_scroll(&self) -> Option<f32> {
        Some(self.novel()?.scroll)
    }

    pub(super) fn spot_of(&self, position: Position) -> Option<Spot> {
        Some(self.novel()?.novel.spot_at(position))
    }

    pub(super) fn spot_at_share(&self, share: f64) -> Option<Spot> {
        Some(self.novel()?.novel.at_share(share))
    }

    /// "42 %, 3 screens left in the chapter".
    pub(super) fn told_progress(&self) -> Option<String> {
        let open = self.novel()?;
        let page = self.page_height();
        let percent = crate::wording::percent(open.share(page));
        let percent = t_with("novel_percent", &[("percent", &percent)]);
        let is_narrow = self.size.width < NARROW * crate::wording::typography().scale;
        Some(match open.screens_left(page) {
            Some(left) if left > 0 && !is_narrow => {
                let left = crate::wording::counted("novel_screens_left", left);
                format!("{percent}, {left}")
            }
            _ => percent,
        })
    }

    pub(super) fn is_novel_outdated(&self, fingerprint: u32) -> bool {
        self.novel()
            .is_some_and(|open| open.fingerprint != fingerprint)
    }

    // What the reader chooses.

    pub(super) fn change_novel(&mut self, change: Change, now: Instant) -> Task<Outer> {
        let next = |value: f32, known: &[f32]| {
            let rank = known.iter().position(|known| *known == value);
            known[rank.map_or(0, |rank| (rank + 1) % known.len())]
        };
        let mut choice = self.novel_choice;
        match change {
            Change::Larger => choice.size = ((choice.size + 0.1) * 10.0).round() / 10.0,
            Change::Smaller => choice.size = ((choice.size - 0.1) * 10.0).round() / 10.0,
            Change::UsualSize => choice.size = 1.0,
            Change::Line => choice.line = next(choice.line, &LINES),
            Change::Column => choice.column = next(choice.column, &COLUMNS),
            Change::Justified => choice.is_justified = Some(!choice.is_justified()),
            Change::Serif => choice.is_serif = !choice.is_serif,
        }
        self.novel_choice = choice.sound();
        let words = panels::told(change, self.novel_choice);
        self.say_briefly(words, now);
        let _ = self.glide.finish();
        self.arrange_novel()
    }
}

impl OpenNovel {
    fn place(&self, spot: Spot) -> Place {
        place(&self.novel, spot)
    }
}

/// A place to save, with all that finds it again.
fn place(novel: &Novel, spot: Spot) -> Place {
    let key = novel.archive.file_key(&novel.chapters[spot.chapter].file);
    Place {
        position: novel.position(spot),
        checksum: key.checksum,
        size: Some(key.size),
        around: Some(novel.around(spot)),
    }
}

/// Where a saved place is in this edition, and whether it was found by its
/// letters. `share` is the one of the book before it, when it is known.
fn find(novel: &Novel, place: &Place, share: Option<f64>) -> (Spot, bool) {
    let there = novel.spot_at(place.position);
    match &place.around {
        Some(around) => {
            let share = share.unwrap_or_else(|| novel.share(there));
            novel.find_around(place.position, around, share)
        }
        None => (there, true),
    }
}

/// The dimensions of a picture, without decoding it.
fn size_of(novel: &Novel, file: &str) -> Option<PageSize> {
    let head = novel.archive.picture_head(file).ok()?;
    let size = match picture::size(&head) {
        // The start was not enough: the size comes after a long description.
        Err(PageError::Damaged) => picture::size(&novel.archive.picture(file).ok()?),
        size => size,
    };
    size.ok()
}

fn draw_picture(novel: &Arc<Novel>, id: u64, file: String, width: u32) -> Task<Outer> {
    let novel = novel.clone();
    let name = file.clone();
    let work = reader::aside(move |_| {
        let bytes = novel.archive.picture(&name)?;
        picture::decode(&bytes, width)
    });
    Task::perform(work, |picture| match picture {
        Some(Ok(picture)) => {
            let (width, height) = picture.dimensions();
            Some(Handle::from_rgba(width, height, picture.into_raw()))
        }
        Some(Err(error)) => {
            tracing::info!("a picture is not shown: {error:?}");
            None
        }
        None => None,
    })
    .then(move |handle| {
        let answer = {
            let file = file.clone();
            move |picture| Outer::Novel(id, Message::Picture(file.clone(), picture))
        };
        match handle {
            // Without this, a large picture is missing for a frame.
            Some(handle) => iced_runtime::image::allocate(handle.clone())
                .map(move |allocation| answer(Some((handle.clone(), allocation.ok())))),
            None => Task::done(answer(None)),
        }
    })
}

#[cfg(test)]
mod tests;
