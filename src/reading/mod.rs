//! The open book: moving in it, saving the place, and its controls.
//!
//! On a wide window it stays beside the shelves, small. Opened, it takes the
//! whole window and nothing else shows but the page and a thin line.

mod contents;
mod controls;
mod document;
mod draw;
mod history;
mod loading;
mod moving;
mod novel;
mod repeats;
mod running;
mod thread;

pub use controls::view;
pub use novel::{Change as NovelChange, Choice as NovelChoice, Note};
pub use running::PACE;

use crate::archive::{Archive, BookError};
use crate::awake::Awake;
use crate::epub::Spot;
use crate::i18n::{t, t_with};
use crate::library::{
    Book, BookId, Bookmark, BookmarkId, Command, Gap, Library, NewMark, Place, Presence, Progress,
    Repeats, Series, SeriesChoice, Skipped,
};
use crate::motion::{Fade, Glide};
use crate::pdf::{self, Words};
use crate::picture::{PageError, PageSize};
use crate::reader::{
    self, Chapters, Direction, Fit, LoadedPage, Mode, Opened, PageSizes, PageState, Pages, Part,
    Picture, Position, Reading, SmallPages, Stop, Which,
};
use crate::wording;
use document::{Find, Focus, Locked, Look, Peek};
use history::History;
use iced::advanced::image::{Allocation, Handle};
use iced::mouse::ScrollDelta;
use iced::task;
use iced::time::{Duration, Instant};
use iced::widget::operation;
use iced::{Point, Size, Task};
use novel::OpenNovel;
use repeats::{Proposal, Search};
use running::Running;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// How long the book takes to fill the window.
const OPENING: Duration = Duration::from_millis(260);
const CONTROLS: Duration = Duration::from_millis(140);
const WIDENING: Duration = Duration::from_millis(140);
/// How long the ticks at the edges show where the last screen ended.
const CUT_STAYS: Duration = Duration::from_millis(600);
/// The small pages are made after this long without a move.
const QUIET: Duration = Duration::from_secs(1);
/// How long the controls stay after the pointer has left the edge.
const CONTROLS_STAY: Duration = Duration::from_millis(1_500);
/// The place is saved once the reader stops, and now and then during a long
/// movement.
const SAVE_AT_REST: Duration = Duration::from_secs(2);
const SAVE_WHILE_MOVING: Duration = Duration::from_secs(5);
/// How long a word about what was done stays, and one with a button.
const WORD_STAYS: Duration = Duration::from_secs(4);
const BUTTON_STAYS: Duration = Duration::from_secs(9);
/// One that only repeats what the hand is doing.
const BRIEF: Duration = Duration::from_millis(1_200);
/// How much of a damaged file is read at the last page that is left: it is not
/// finished, whatever the reader does.
const END_OF_WHAT_IS_LEFT: f64 = 0.99;
/// A press of an arrow, as a share of the window.
const ARROW: f32 = 0.12;
/// The field of the panels, to give it the focus.
pub const FIELD: &str = "reading-field";

#[derive(Debug, Clone)]
pub enum Message {
    Opened(BookId, Result<Opened, BookError>),
    NeighbourOpened(Which, BookId, Result<Opened, BookError>),
    /// For the novel with this number.
    Novel(u64, novel::Message),
    /// A right click on the page.
    Mark(Point),
    Sizes(u64, PageSizes),
    Decoded(LoadedPage),
    /// The tiles of a page are on the graphics card.
    Ready(LoadedPage, Vec<Allocation>),
    Pointer(Option<Point>),
    Wheel(ScrollDelta),
    Press(Point),
    Release,
    /// A key goes down. The same action as [`Message::Do`], which can last until
    /// the key goes up.
    Key(Action),
    /// The answer of the desktop: whether the screen stays on.
    Awake(Option<Arc<Awake>>),
    /// Small pages of an archive.
    Small(u64, SmallPages),
    /// A page to offer to skip, if there is one, for a chapter.
    Proposed(BookId, Search),
    /// Places found in a document, for an archive and what was typed.
    Searched(u64, String, pdf::Search),
    /// The file of a document was written again.
    Changed(u64),
    Reloaded(u64, Result<Opened, BookError>),
    /// The place that a link of a document goes to, drawn.
    Peek(Focus, Option<(Handle, Option<Allocation>)>),
    Do(Action),
    /// Typed in the field of a panel.
    Typed(String),
    Submit,
}

/// What a key or a button does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// A screen forward or back.
    Step(bool),
    /// A little down or up.
    Line(bool),
    TurnLeft,
    TurnRight,
    Start,
    End,
    /// Opens the next chapter, or the one before.
    Chapter(bool),
    SetMode(Mode),
    ToggleMode,
    SetFit(Fit),
    ToggleFit,
    SetDirection(Direction),
    ToggleDirection,
    Zoom(Zoom),
    GoTo(Position),
    /// Back to the place left by a jump, or forward again.
    Return(bool),
    /// Two pages side by side, or one.
    TogglePairs,
    /// Puts the first page of this book beside the second one, or alone.
    ShiftPairs,
    ToggleMargins,
    /// Scrolls by itself, or stops.
    Steady,
    /// Enlarges what is under the pointer, or no longer.
    Loupe(bool),
    /// Skips the page that is offered, or leaves it for good.
    DecideRepeat(bool),
    /// Takes back the choice to skip a page, in the series of this folder.
    ShowRepeat(PathBuf, Skipped),
    /// Makes this page the cover of the series.
    UseAsCover,
    /// Adds a bookmark here, or removes the one that is here.
    ToggleBookmark,
    RemoveBookmark(BookmarkId),
    /// Takes back the removal of a bookmark.
    PutBack(BookId, Bookmark),
    Show(Panel),
    ShowControls,
    Retry,
    /// Changes how the novels are shown.
    Novel(NovelChange),
    /// The names of the chapters of a novel beside the line, the contents of a
    /// document or the parts of a volume, or no longer.
    Contents,
    /// Enter, on a link or in the contents.
    Follow,
    NextLink(bool),
    NextMatch(bool),
    /// A place of the novel.
    GoToSpot(Spot),
    /// Handled by the window: puts words on the clipboard.
    Copy(String),
    /// Handled by the window.
    Fullscreen,
    Close,
}

impl Action {
    /// Whether it only moves in the book, and can go on while its key is held.
    pub fn is_move(&self) -> bool {
        matches!(
            self,
            Self::Step(_) | Self::Line(_) | Self::TurnLeft | Self::TurnRight | Self::Zoom(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Usual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Panel {
    /// Going to a page, with what is typed.
    GoTo(String),
    /// The note of the bookmark just added. The reader can be in another
    /// chapter by the time it is typed.
    Note {
        book: BookId,
        bookmark: BookmarkId,
        note: String,
        is_new: bool,
    },
    Bookmarks,
    Contents,
    /// The search in a novel or in a document, which keeps what is typed.
    Find,
    /// A note of the novel.
    FootNote(Note),
}

/// What the reader needs from the rest of the program.
pub struct Desk<'a> {
    pub library: &'a Library,
    pub send: &'a dyn Fn(Command),
    pub now: Instant,
}

pub struct Reader {
    book: Book,
    choice: SeriesChoice,
    /// What the pages suggest, when the user chose no mode for the series.
    guess: Option<Mode>,
    /// The book was never opened before.
    is_new: bool,
    /// Nothing of this reading is written: neither the place nor the date.
    is_secret: bool,
    /// The number that the page had before the file changed, and the one it has
    /// now, until it is said.
    moved: Option<(usize, usize)>,
    stage: Stage,
    /// Whether it fills the window.
    whole: Fade,
    size: Size,
    scale: f32,
    /// The width of the space on each side of the book, when it is small.
    inset: f32,
    settled: bool,

    glide: Glide,
    drag: Option<Drag>,
    pointer: Option<Point>,
    pointer_moved: Instant,
    last_wheel: Option<Instant>,

    controls: Fade,
    controls_used: Instant,
    /// Shown by a key: they wait for another one.
    controls_held: bool,
    panel: Option<Panel>,
    word: Option<Word>,
    /// At one end of a strip, or before the first page: a second step opens the
    /// chapter on this side.
    offer: Option<bool>,
    /// The line that shows the progress is wide.
    wide: Fade,

    /// A key held down, or the scroll that goes on by itself.
    running: Option<Running>,
    /// The seconds for a screen when it scrolls by itself.
    pace: f32,
    /// Keeps the screen on meanwhile.
    awake: Option<Arc<Awake>>,
    /// It was said that the screen can turn off.
    knows_screen: bool,
    /// Where the glide under way has to stop.
    landing: Option<Stop>,
    /// The line where the last screen ended, when it cut a drawing.
    cut: Option<(reader::Line, Instant)>,
    /// A look at a detail, while a key is held.
    loupe: Option<Loupe>,

    history: History,
    proposal: Option<Proposal>,
    /// The pages offered since the program started, by checksum and size.
    proposed: Vec<(u32, u64)>,
    /// What is skipped in the series, to see when it changes.
    skipped: Vec<Skipped>,
    /// The chapters whose file could not be read. The library may not know yet.
    unreadable: HashSet<BookId>,

    /// The first and last moves since the place was saved.
    unsaved: Option<(Instant, Instant)>,
    /// The saved place and its share, when the file ends before it. The rest can
    /// be on its way, so both are kept as they are until the reader moves.
    beyond: Option<(Place, f64)>,
    rested: bool,
    bookmarks: Vec<Bookmark>,
    /// The next list of bookmarks has a new one, to write a note for.
    noting: bool,
    novel_choice: NovelChoice,

    // For a document.
    /// The one that was typed. It is never written.
    password: String,
    find: Option<Find>,
    /// The link that the keyboard is on.
    link: Option<Focus>,
    peek: Option<Peek>,
    looked_at: Option<novel::LookedAt>,
}

struct Loupe {
    /// The place to go back to.
    stop: Stop,
    times: f64,
}

/// What there is after a book, or before it.
#[derive(Debug, Clone, Default)]
struct Next<'l> {
    /// The first one that can be read.
    book: Option<&'l Book>,
    /// One that cannot, on the way to it.
    left_out: Option<&'l Book>,
    /// The numbers that no file has, on the way too.
    absent: Option<&'l Gap>,
}

/// Something said for a moment, with a button when there is something to do
/// about it.
struct Word {
    text: String,
    button: Option<(&'static str, Action)>,
    /// It takes longer to read.
    is_long: bool,
    is_brief: bool,
    since: Instant,
}

enum Stage {
    Opening {
        since: Instant,
        /// Where to open it. The library can say something else meanwhile.
        at: Place,
        /// It is reached from the chapter after it.
        is_by_the_end: bool,
        /// The place left for that one, to return to.
        left: Option<Place>,
        /// Stops unpacking the file when another book is opened.
        _file: task::Handle,
    },
    Open(Box<Open>),
    Text(Box<OpenNovel>),
    /// A document that waits for its password.
    Locked(Locked),
    Failed(BookError),
}

struct Open {
    chapters: Chapters,
    current: Chapter,
    before: Neighbour,
    after: Neighbour,
    pages: Pages,
}

struct Chapter {
    book: Book,
    /// The reader was in it. One around the current one can be only open.
    is_entered: bool,
    visit: Option<Visit>,
    archive: Archive,
    parts: Vec<Part>,
    /// The place kept while the reader looks elsewhere in a document.
    look: Option<Look>,
    /// The words of a document, once it was searched.
    words: Option<Arc<Words>>,
    /// The pages that the other books of the series have.
    repeats: Repeats,
    /// The skipped pages that the reader wanted to see.
    revealed: Vec<usize>,
    /// It has already offered a page to skip.
    has_proposed: bool,
    small_pages: HashMap<usize, Picture>,
    /// Stops making them when the chapter is closed. `None` before that.
    making: Option<task::Handle>,
    /// Stops reading the sizes when the chapter is closed.
    _sizes: task::Handle,
    /// Stops watching the file of a document.
    _changes: Option<task::Handle>,
}

/// A chapter entered from the one around it, by its start or its end: maybe for
/// a look, and the place where the reading of it stopped is elsewhere.
struct Visit {
    /// What the library knew of it then.
    was: Progress,
    /// The reader went on for a screen or came to the end. Before that, nothing is
    /// saved over what was.
    is_reading: bool,
}

/// The chapter on one side.
enum Neighbour {
    Unknown,
    Opening {
        book: BookId,
        /// Stops unpacking the file when it is dropped.
        _file: task::Handle,
    },
    Open(Box<Chapter>),
    /// There is none, or it cannot be read.
    None,
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    /// Along the line that shows the progress, with the share under the
    /// pointer. It is a click if it did not move.
    Thread {
        share: f64,
        from: Point,
        moved: bool,
    },
    /// Of the page. It is a click if it did not move.
    Page {
        from: Point,
        last: Point,
        moved: bool,
    },
}

impl Reader {
    /// Opens a book, small beside the shelves: where the reader left it, or `at`
    /// another place.
    pub fn open(
        book: Book,
        choice: SeriesChoice,
        at: Option<Place>,
        now: Instant,
    ) -> (Self, Task<Message>) {
        let left = at.is_some() && book.progress.is_under_way();
        let (task, file) = open_file(&book, choice.mode, "", Message::Opened);
        let reader = Self {
            choice,
            guess: None,
            is_new: book.progress.opened.is_none(),
            is_secret: false,
            moved: None,
            stage: Stage::Opening {
                since: now,
                at: at.unwrap_or_else(|| book.progress.start()),
                is_by_the_end: false,
                left: left.then(|| book.progress.place.clone()),
                _file: file,
            },
            whole: Fade::new(false, OPENING),
            size: Size::ZERO,
            scale: 1.0,
            inset: 0.0,
            settled: true,
            glide: Glide::default(),
            drag: None,
            pointer: None,
            pointer_moved: now,
            last_wheel: None,
            controls: Fade::new(false, CONTROLS),
            controls_used: now,
            controls_held: false,
            panel: None,
            word: None,
            offer: None,
            wide: Fade::new(false, WIDENING),
            running: None,
            pace: PACE,
            awake: None,
            knows_screen: false,
            landing: None,
            cut: None,
            loupe: None,
            history: History::default(),
            proposal: None,
            proposed: Vec::new(),
            skipped: Vec::new(),
            unreadable: HashSet::new(),
            unsaved: None,
            beyond: None,
            rested: false,
            bookmarks: Vec::new(),
            noting: false,
            novel_choice: NovelChoice::default(),
            password: String::new(),
            find: None,
            link: None,
            peek: None,
            looked_at: None,
            book,
        };
        (reader, task)
    }

    /// Reads without a trace, in this book and the next ones.
    pub fn leave_no_trace(&mut self) {
        self.is_secret = true;
    }

    pub fn is_secret(&self) -> bool {
        self.is_secret
    }

    pub fn book(&self) -> &Book {
        &self.book
    }

    pub fn is_whole(&self) -> bool {
        self.whole.is_there()
    }

    /// How much of the window the book takes, from 0 beside the shelves to 1.
    pub fn whole_share(&self, now: Instant) -> f32 {
        self.whole.value(now)
    }

    /// The chapter offered at one end of the book, forward or not. Page by page,
    /// the page after the last one offers the next.
    pub fn offered(&self) -> Option<bool> {
        self.offer.or(self.is_past_end().then_some(true))
    }

    /// Whether a key held down has to stop here, between two chapters: only a new
    /// press goes from one to the other.
    pub fn is_between_chapters(&self, action: &Action) -> bool {
        let Some(reading) = self
            .reading()
            .filter(|reading| reading.mode() == Mode::Page)
        else {
            return self.offered().is_some();
        };
        let back = if reading.direction() == Direction::LeftToRight {
            Action::TurnLeft
        } else {
            Action::TurnRight
        };
        let goes_back = *action == Action::Step(false) || *action == back;
        self.offered().is_some() || (goes_back && reading.is_at_start())
    }

    fn is_past_end(&self) -> bool {
        matches!(&self.stage, Stage::Open(open) if open.chapters.is_past_end())
    }

    /// Whether the end is reached and nothing comes after it: one step more goes
    /// back to the shelves.
    pub fn is_over(&self, library: &Library) -> bool {
        self.offered() == Some(true) && self.next_to(self.book.id, library, true).book.is_none()
    }

    pub fn has_failed(&self) -> bool {
        matches!(self.stage, Stage::Failed(_))
    }

    /// Whether the file has other contents than when it was opened.
    pub fn is_outdated(&self, library: &Library) -> bool {
        if self.is_text() {
            let known = library.find(self.book.id);
            return known.is_some_and(|(series, index)| {
                self.is_novel_outdated(series.books[index].fingerprint)
            });
        }
        let Stage::Open(open) = &self.stage else {
            return false;
        };
        if open.current.archive.pdf().is_some() {
            // It is watched, and is up to date.
            return false;
        }
        let opened = &open.current.book;
        library
            .find(opened.id)
            .is_some_and(|(series, index)| series.books[index].fingerprint != opened.fingerprint)
    }

    /// Whether a page in the window is still to come.
    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        self.settled
            && match &self.stage {
                Stage::Opening { .. } => true,
                Stage::Open(open) => open.is_waiting() || open.shows_old_pages(),
                Stage::Text(_) => self.is_novel_loading(),
                Stage::Locked(_) | Stage::Failed(_) => false,
            }
    }

    /// Whether a chapter around is being opened.
    #[cfg(test)]
    pub fn is_opening(&self) -> bool {
        let is_opening = |neighbour: &Neighbour| matches!(neighbour, Neighbour::Opening { .. });
        matches!(&self.stage, Stage::Open(open)
            if is_opening(&open.before) || is_opening(&open.after))
    }

    #[cfg(test)]
    pub fn has_proposal(&self) -> bool {
        self.proposal.is_some()
    }

    #[cfg(test)]
    pub fn is_strip(&self) -> bool {
        self.mode() == Some(Mode::Strip)
    }

    #[cfg(test)]
    pub fn is_thread_wide(&self) -> bool {
        self.wide.is_there()
    }

    /// Where the pages of a strip start and end across the window.
    #[cfg(test)]
    pub fn strip_columns(&self) -> (f32, f32) {
        let Stage::Open(open) = &self.stage else {
            return (0.0, 0.0);
        };
        let (_, page) = open.chapters.visible()[0];
        (page.x, page.x + page.width)
    }

    #[cfg(test)]
    pub fn first_skipped_line(&self) -> Option<Point> {
        let lines = draw::skipped_lines(self);
        lines.first().map(|(line, ..)| line.center())
    }

    /// Where the reader is, once the book is open.
    pub fn position(&self) -> Option<Position> {
        self.novel_position()
            .or_else(|| self.reading().map(Reading::position))
    }

    /// The mode chosen for the series, or the one guessed for this book.
    fn mode(&self) -> Option<Mode> {
        self.choice.mode.or(self.guess)
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        let shows_cut = self.cut.is_some() && colony_ui::effects_enabled();
        self.glide.is_moving()
            || self.is_running()
            || shows_cut
            || self.whole.is_moving(now)
            || self.controls.is_moving(now)
            || self.wide.is_moving(now)
    }

    /// Fills the window, or goes back beside the shelves.
    pub fn set_whole(&mut self, whole: bool, desk: &Desk<'_>) -> Task<Message> {
        let was_whole = self.is_whole();
        if !whole && was_whole {
            self.end_loupe();
            self.stop_running();
            let _ = self.settle(desk);
            self.end_visit();
            self.save(desk);
            self.end_look();
            self.wide.turn(false, desk.now);
            self.panel = None;
            self.proposal = None;
            self.offer = None;
            self.word = None;
            self.find = None;
            self.link = None;
            self.peek = None;
            self.type_password(String::new());
            self.controls_held = false;
            self.controls.turn(false, desk.now);
        }
        self.whole.turn(whole, desk.now);
        if whole {
            // Opening a book is enough to make it the last one read.
            self.touch(desk.now);
            self.pointer_moved = desk.now;
            self.say_what_moved(desk.now);
            if !was_whole {
                self.say_what_is_missing(desk.now);
                return self.ask_password();
            }
        }
        Task::none()
    }

    /// Gives the book its place in the window. `settled` is false while this
    /// place changes: pages are only decoded for one that stays.
    pub fn place(&mut self, size: Size, inset: f32, scale: f32, settled: bool) -> Task<Message> {
        let changed = (self.size, self.inset, self.scale) != (size, inset, scale);
        let settles = settled && !self.settled;
        (self.size, self.inset, self.scale) = (size, inset, scale);
        self.settled = settled;
        if !changed && !settles {
            return Task::none();
        }
        self.end_loupe();
        let view = self.view_size();
        let zoom = self.choice.strip_zoom.filter(|_| settled && inset == 0.0);
        if let Stage::Open(open) = &mut self.stage {
            open.chapters
                .update_all(|reading| set_view(reading, view, scale, zoom));
        }
        // The field for the password only shows once the book is in its place.
        let field = if settles {
            self.ask_password()
        } else {
            Task::none()
        };
        Task::batch([self.arrange_novel(), self.load(), field])
    }

    fn view_size(&self) -> Size {
        Size::new(
            (self.size.width - 2.0 * self.inset).max(1.0),
            self.size.height.max(1.0),
        )
    }

    /// For the settings of the series, changed while the book is open.
    pub fn set_library(&mut self, desk: &Desk<'_>) {
        if let Some((series, index)) = desk.library.find(self.book.id) {
            let is_new_version = self.book.fingerprint != series.books[index].fingerprint;
            self.book = series.books[index].clone();
            if is_new_version && self.is_document() {
                // The bookmarks followed their pages.
                (desk.send)(Command::ListBookmarks(self.book.id));
            }
            self.choice = series.choice;
            if let Stage::Open(open) = &mut self.stage
                && let Some(visit) = &mut open.current.visit
                && !visit.is_reading
            {
                // A place saved just before the chapter was entered comes late.
                visit.was = self.book.progress.clone();
            }
            if self.skipped != series.skipped {
                self.skipped.clone_from(&series.skipped);
                self.look_again(desk);
            }
        }
    }

    /// `added` is the bookmark that was just made, if one was.
    pub fn set_bookmarks(
        &mut self,
        book: BookId,
        bookmarks: Vec<Bookmark>,
        added: Option<BookmarkId>,
    ) -> Task<Message> {
        if book != self.book.id {
            return Task::none();
        }
        let placed = self.place_marks(bookmarks);
        if let Some(bookmark) = added
            && std::mem::take(&mut self.noting)
        {
            self.panel = Some(Panel::Note {
                book,
                bookmark,
                note: String::new(),
                is_new: true,
            });
            return Task::batch([placed, operation::focus(FIELD)]);
        }
        placed
    }

    /// Whether something comes with time: a place to save, words or controls that
    /// leave, a book that takes long to open.
    pub fn is_waiting(&self, now: Instant) -> bool {
        !self.settled
            || self.unsaved.is_some()
            || self.needs_small_pages()
            || self.cut.is_some()
            || self.word.is_some()
            || matches!(self.stage, Stage::Opening { .. })
            || self.are_controls_leaving()
            || (self.pointer.is_some() && self.can_hide_pointer() && !self.is_pointer_hidden(now))
    }

    fn are_controls_leaving(&self) -> bool {
        self.controls.is_there()
            && !self.controls_held
            && self.panel.is_none()
            && !self.is_near_edge()
    }

    /// Every quarter of a second while `is_waiting`.
    pub fn tick(&mut self, desk: &Desk<'_>) -> Task<Message> {
        let now = desk.now;
        let since = |then: Instant| now.saturating_duration_since(then);
        if self.are_controls_leaving() && since(self.controls_used) > CONTROLS_STAY {
            self.controls.turn(false, now);
        }
        if self
            .word
            .as_ref()
            .is_some_and(|word| since(word.since) > word.stays())
        {
            self.word = None;
        }
        self.forget_cut(now);
        let is_quiet = self.unsaved.is_none_or(|(_, last)| since(last) > QUIET);
        let small_pages = if is_quiet && self.needs_small_pages() {
            self.make_small_pages()
        } else {
            Task::none()
        };
        // What is on the screen during a look at a detail is not the place read.
        if let Some((first, last)) = self.unsaved.filter(|_| self.loupe.is_none()) {
            if since(last) > SAVE_AT_REST {
                if self.is_whole()
                    && !self.rested
                    && self.beyond.is_none()
                    && let Stage::Open(open) = &mut self.stage
                {
                    // A chapter that fits in the window was read by now.
                    open.chapters.rest();
                    self.rested = true;
                }
                self.save(desk);
            } else if since(first) > SAVE_WHILE_MOVING {
                self.save(desk);
                self.unsaved = Some((now, last));
            }
        }
        small_pages
    }

    pub fn frame(&mut self, desk: &Desk<'_>) -> Task<Message> {
        self.forget_cut(desk.now);
        if self.is_running() {
            return self.run(desk);
        }
        if !self.glide.is_moving() {
            return Task::none();
        }
        let part = self.glide.frame(desk.now);
        let landing = self.landing;
        let task = self.scroll(part, desk);
        self.landing = landing;
        if !self.glide.is_moving() {
            self.land(desk);
        }
        task
    }

    fn forget_cut(&mut self, now: Instant) {
        let is_old = |since: Instant| now.saturating_duration_since(since) > CUT_STAYS;
        self.cut = self.cut.filter(|(_, since)| !is_old(*since));
    }

    // Saving.

    fn touch(&mut self, now: Instant) {
        let first = self.unsaved.map_or(now, |(first, _)| first);
        self.unsaved = Some((first, now));
        self.rested = false;
    }

    /// Saves the place now, if it changed.
    pub fn save(&mut self, desk: &Desk<'_>) {
        self.end_loupe();
        if self.unsaved.take().is_none() {
            return;
        }
        if self.is_text() {
            self.save_novel(desk);
            return;
        }
        if let Some((place, share)) = self.beyond.clone() {
            (desk.send)(Command::SavePlace {
                book: self.book.id,
                place,
                share,
                is_read: false,
            });
        } else if let Stage::Open(open) = &self.stage {
            save_place(&open.current, open.chapters.current(), desk);
        }
    }

    /// A screen further from where a chapter was entered, the reader is not only
    /// looking at it.
    fn see_whether_it_is_read_here(&mut self) {
        if let Stage::Open(open) = &mut self.stage
            && let Some(visit) = &mut open.current.visit
        {
            let reading = open.chapters.current();
            let is_far = reading.screens_read() >= 1.0 && reading.screens_left() >= 1.0;
            visit.is_reading |= is_far || reading.is_read();
        }
    }

    /// After a look at the start or the end of a chapter, the place kept is the one
    /// to show beside the shelves, and there is nothing to save.
    fn end_visit(&mut self) {
        let Stage::Open(open) = &mut self.stage else {
            return;
        };
        let is_look = |visit: &&Visit| visit.is_look(open.chapters.current());
        let Some(visit) = open.current.visit.as_ref().filter(is_look) else {
            return;
        };
        let place = visit.was.start().position;
        if place != Position::default() {
            open.chapters.go_to(place);
            self.read_from_here();
        }
        self.unsaved = None;
    }

    /// The reader chose the place where the book is now.
    fn read_from_here(&mut self) {
        if let Stage::Open(open) = &mut self.stage {
            open.current.visit = None;
            open.chapters.read_from_here();
        }
    }

    /// A document that ended the process that reads it several times: it is not
    /// opened by itself any more.
    fn refuse(&mut self, desk: &Desk<'_>) {
        (desk.send)(Command::Refuse(self.book.id));
        self.unsaved = None;
        self.find = None;
        self.stage = Stage::Failed(BookError::Dangerous);
    }

    // The choices of the series.

    fn keep_choice(&self, desk: &Desk<'_>) {
        // A book from outside of the library has choices of its own.
        let series = self.series(desk.library);
        (desk.send)(Command::SetChoice {
            folder: series.map_or_else(|| self.book.path.clone(), |series| series.folder.clone()),
            choice: self.choice,
        });
    }

    fn change(&mut self, desk: &Desk<'_>, change: impl Fn(&mut Reading)) -> Task<Message> {
        let _ = self.glide.finish();
        self.landing = None;
        self.cut = None;
        self.end_loupe();
        self.stop_running();
        self.offer = None;
        if let Stage::Open(open) = &mut self.stage {
            open.chapters.update_all(change);
        }
        self.keep_choice(desk);
        Task::batch([self.open_neighbours(desk.library), self.load()])
    }

    fn set_mode(&mut self, mode: Mode, desk: &Desk<'_>) -> Task<Message> {
        self.choice.mode = Some(mode);
        let zoom = self.choice.strip_zoom;
        let (view, scale) = (self.view_size(), self.scale);
        self.change(desk, move |reading| {
            reading.set_mode(mode);
            set_view(reading, view, scale, zoom);
        })
    }

    fn set_fit(&mut self, fit: Fit, desk: &Desk<'_>) -> Task<Message> {
        self.choice.fit = Some(fit);
        self.choice.strip_zoom = None;
        self.change(desk, move |reading| reading.set_fit(fit))
    }

    fn zoom(&mut self, zoom: Zoom, at: Option<Point>, desk: &Desk<'_>) -> Task<Message> {
        let view = self.view_size();
        let at = at.map_or((view.width / 2.0, view.height / 2.0), |at| {
            (at.x - self.inset, at.y)
        });
        let Some(reading) = self.reading() else {
            return Task::none();
        };
        let mode = reading.mode();
        // A strip changes by a small part of its width, which is already right.
        let step = if mode == Mode::Strip { 0.05 } else { 0.1 };
        let wanted = match zoom {
            Zoom::In => reading.zoom() + step,
            Zoom::Out => reading.zoom() - step,
            Zoom::Usual => 1.0,
        };
        let task = self.change(desk, |reading| reading.set_zoom(wanted, at));
        if mode == Mode::Strip {
            let kept = self.reading().map(Reading::zoom);
            self.choice.strip_zoom = kept.filter(|zoom| (zoom - 1.0).abs() > 0.001);
            self.keep_choice(desk);
        }
        task
    }

    fn set_pairs(&mut self, two: bool, desk: &Desk<'_>) -> Task<Message> {
        self.choice.pairs = two;
        self.put_pairs();
        self.change(desk, |_| {})
    }

    /// Each chapter has a shift of its own.
    fn put_pairs(&mut self) {
        let two = self.choice.pairs;
        if let Stage::Open(open) = &mut self.stage {
            for which in [Which::Current, Which::Before, Which::After] {
                if let Some(chapter) = open.chapter(which) {
                    let pairs = loading::pairs(two, chapter.book.is_shifted);
                    open.chapters
                        .update(which, |reading| reading.set_pairs(pairs));
                }
            }
        }
    }

    fn shift_pairs(&mut self, desk: &Desk<'_>) -> Task<Message> {
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let is_strip = open.chapters.current().mode() == Mode::Strip;
        if is_strip || !self.choice.pairs {
            let words = if is_strip {
                "pairs_pages_only"
            } else {
                "pairs_first"
            };
            self.say(t(words).to_string(), None, desk.now);
            return Task::none();
        }
        let book = &mut open.current.book;
        book.is_shifted = !book.is_shifted;
        self.book.is_shifted = book.is_shifted;
        (desk.send)(Command::SetShifted {
            book: book.id,
            shifted: book.is_shifted,
        });
        self.put_pairs();
        self.load()
    }

    fn reading(&self) -> Option<&Reading> {
        match &self.stage {
            Stage::Open(open) => Some(open.chapters.current()),
            _ => None,
        }
    }

    fn say(&mut self, text: String, button: Option<(&'static str, Action)>, now: Instant) {
        self.word = Some(Word {
            text,
            button,
            is_long: false,
            is_brief: false,
            since: now,
        });
    }

    /// Says something that the next movement of the hand changes.
    fn say_briefly(&mut self, text: String, now: Instant) {
        self.say(text, None, now);
        if let Some(word) = &mut self.word {
            word.is_brief = true;
        }
    }

    // Bookmarks.

    /// The bookmark on what shows at the top of the window.
    fn bookmark_here(&self) -> Option<&Bookmark> {
        if self.is_text() {
            let mut bookmarks = self.bookmarks.iter();
            return bookmarks.find(|mark| self.is_on_first_line(mark.place.position));
        }
        let reading = self.reading()?;
        let here = reading.position();
        let near = match reading.mode() {
            Mode::Page => 2.0,
            Mode::Strip => 0.01,
        };
        // Page by page, one on the second of two pages shows too.
        let pages = match reading.mode() {
            Mode::Page => reading.current_pages(),
            Mode::Strip => (here.page, here.page),
        };
        self.bookmarks.iter().find(|bookmark| {
            let place = bookmark.place.position;
            let is_shown = place.page == pages.0 || place.page == pages.1;
            is_shown && (place.offset - here.offset).abs() < near
        })
    }

    fn remove_bookmark(&mut self, id: BookmarkId, desk: &Desk<'_>) {
        if self.is_secret {
            self.say(t("secret_no_bookmark").to_string(), None, desk.now);
            return;
        }
        let Some(bookmark) = self.bookmarks.iter().find(|bookmark| bookmark.id == id) else {
            return;
        };
        let back = Action::PutBack(self.book.id, bookmark.clone());
        (desk.send)(Command::RemoveBookmark {
            book: self.book.id,
            bookmark: id,
        });
        let text = t("bookmark_removed").to_string();
        self.say(text, Some(("undo", back)), desk.now);
    }

    fn toggle_bookmark(&mut self, desk: &Desk<'_>) {
        if self.is_text() {
            self.toggle_novel_mark(desk);
            return;
        }
        if self.is_secret {
            self.say(t("secret_no_bookmark").to_string(), None, desk.now);
            return;
        }
        if let Some(bookmark) = self.bookmark_here() {
            self.remove_bookmark(bookmark.id, desk);
            self.panel = None;
            return;
        }
        let Stage::Open(open) = &self.stage else {
            return;
        };
        let position = open.chapters.current().position();
        let mark = NewMark {
            place: open.current.place(position),
            ..NewMark::default()
        };
        (desk.send)(Command::AddBookmark(self.book.id, mark));
        self.noting = true;
    }

    // Everything together.

    pub fn update(&mut self, message: Message, desk: &Desk<'_>) -> Task<Message> {
        match message {
            Message::Opened(id, opened) => {
                if id != self.book.id || !matches!(self.stage, Stage::Opening { .. }) {
                    return Task::none();
                }
                match opened {
                    Ok(Opened::Pictures(book)) => self.opened(book, desk),
                    Ok(Opened::Text(novel)) => self.opened_novel(novel, desk),
                    Err(error) => {
                        if error == BookError::Dangerous {
                            (desk.send)(Command::Refuse(id));
                        }
                        self.failed(error)
                    }
                }
            }
            Message::NeighbourOpened(which, id, opened) => {
                let opened = opened.and_then(|opened| match opened {
                    Opened::Pictures(book) => Ok(book),
                    // It has no page to follow the ones of a comic.
                    Opened::Text(_) => Err(BookError::NoPages),
                });
                self.neighbour_opened(which, id, opened, desk)
            }
            Message::Novel(id, message) => self.novel_message(id, message, desk),
            Message::Mark(at) => self.mark_at(at, desk),
            Message::Sizes(archive, PageSizes { sizes, are_new }) => {
                let Stage::Open(open) = &mut self.stage else {
                    return Task::none();
                };
                if let Some(which) = open.which(archive) {
                    if are_new && let Some(chapter) = open.chapter(which) {
                        chapter.keep_sizes(&sizes, desk);
                    }
                    let sizes = sizes.into_iter().map(|(page, size)| (page, size.ok()));
                    open.chapters
                        .update(which, |reading| reading.set_sizes(sizes));
                }
                Task::batch([self.open_neighbours(desk.library), self.load()])
            }
            Message::Decoded(page) => {
                if page.error() == Some(&PageError::Refused)
                    && let Stage::Open(open) = &self.stage
                    && page.is_of(&open.current.archive)
                {
                    self.refuse(desk);
                    return Task::none();
                }
                let handles: Vec<_> = page
                    .picture()
                    .map(|picture| {
                        let tiles = picture.tiles.iter();
                        tiles.map(|tile| tile.handle.clone()).collect()
                    })
                    .unwrap_or_default();
                if handles.is_empty() {
                    return Task::done(Message::Ready(page, Vec::new()));
                }
                // Without this, a large picture is missing for a frame.
                Task::batch(handles.into_iter().map(iced_runtime::image::allocate))
                    .collect()
                    .map(move |allocations| {
                        Message::Ready(page.clone(), allocations.into_iter().flatten().collect())
                    })
            }
            Message::Ready(page, allocations) => {
                let Stage::Open(open) = &mut self.stage else {
                    return Task::none();
                };
                if let Some(which) = open.which_has(&page)
                    && let Some(picture) = page.picture()
                {
                    let (bands, margins) = (picture.bands.clone(), picture.margins);
                    let number = page.page();
                    open.chapters.update(which, |reading| {
                        reading.set_drawing(number, &bands, margins);
                    });
                }
                open.pages.finish(page, allocations);
                self.load()
            }
            Message::Pointer(at) => {
                if at != self.pointer {
                    self.pointer_moved = desk.now;
                }
                self.pointer = at;
                self.thread_moved(desk.now);
                let link = at.filter(|_| self.drag.is_none() && !self.wide.is_there());
                let link = link.and_then(|at| self.page_link_under(at));
                let peek = self.peek_at(link);
                if self.loupe.is_some() {
                    return self.follow_loupe(0.0);
                }
                if self.is_whole() && self.is_near_edge() && self.drag.is_none() {
                    self.controls_used = desk.now;
                    self.controls.turn(true, desk.now);
                }
                let dragged = match at {
                    Some(at) => self.drag_to(at, desk),
                    None => Task::none(),
                };
                Task::batch([peek, dragged])
            }
            Message::Wheel(delta) => self.wheel(delta, desk),
            Message::Press(at) => self.press(at, desk),
            Message::Release => self.release(desk),
            Message::Awake(awake) => {
                self.set_awake(awake, desk.now);
                Task::none()
            }
            Message::Small(archive, pages) => {
                if let Stage::Open(open) = &mut self.stage
                    && let Some(which) = open.which(archive)
                    && let Some(chapter) = open.chapter_mut(which)
                {
                    chapter.small_pages.extend(pages);
                }
                Task::none()
            }
            Message::Proposed(book, search) => {
                self.proposed(book, search);
                Task::none()
            }
            Message::Searched(archive, query, search) => {
                self.searched(archive, &query, search, desk)
            }
            Message::Changed(archive) => self.file_changed(archive),
            Message::Reloaded(archive, opened) => self.reloaded(archive, opened, desk),
            Message::Peek(focus, drawn) => {
                self.peek_drawn(focus, drawn);
                Task::none()
            }
            Message::Typed(typed) if matches!(self.stage, Stage::Locked(_)) => {
                self.type_password(typed);
                Task::none()
            }
            Message::Typed(typed) => {
                // Up to 100 %, or the number of a page.
                let digits = if self.is_text() { 3 } else { 6 };
                match &mut self.panel {
                    Some(Panel::Find) => {
                        let typed = typed.chars().take(100).collect();
                        return if self.is_text() {
                            self.find_in_novel(typed)
                        } else {
                            self.find_in_document(typed)
                        };
                    }
                    Some(Panel::GoTo(value)) => {
                        let typed = typed.chars().filter(char::is_ascii_digit);
                        *value = typed.take(digits).collect();
                    }
                    Some(Panel::Note { note, .. }) => *note = typed.chars().take(300).collect(),
                    _ => {}
                }
                Task::none()
            }
            Message::Submit if matches!(self.stage, Stage::Locked(_)) => {
                self.try_password(desk.now)
            }
            // It goes from one place to the next, and stays open.
            Message::Submit if self.panel == Some(Panel::Find) => {
                self.act(Action::NextMatch(true), desk)
            }
            Message::Submit => match self.panel.take() {
                Some(Panel::GoTo(value)) if self.is_text() => {
                    let percent = value.parse::<f64>().ok();
                    match percent.and_then(|percent| self.spot_at_share(percent / 100.0)) {
                        Some(spot) => self.jump_novel(spot, desk),
                        None => Task::none(),
                    }
                }
                Some(Panel::GoTo(value)) => {
                    let page: usize = value.parse().unwrap_or(0);
                    if page == 0 {
                        return Task::none();
                    }
                    self.jump(
                        Position {
                            page: page - 1,
                            offset: 0.0,
                        },
                        desk,
                    )
                }
                Some(Panel::Note {
                    book,
                    bookmark,
                    note,
                    ..
                }) => {
                    let note = note.trim().to_string();
                    let mut known = self.bookmarks.iter();
                    let known = known.find(|known| known.id == bookmark);
                    if known.map_or("", |known| &known.note) != note {
                        (desk.send)(Command::SetNote {
                            book,
                            bookmark,
                            note,
                        });
                    }
                    Task::none()
                }
                _ => Task::none(),
            },
            Message::Do(action) => self.act(action, desk),
            Message::Key(action) => self.press_key(action, desk),
        }
    }

    pub fn act(&mut self, action: Action, desk: &Desk<'_>) -> Task<Message> {
        // The place of the look is not the one read: anything else starts from
        // that one.
        if !matches!(action, Action::Loupe(_)) {
            self.end_loupe();
        }
        if self.is_text()
            && let Some(task) = self.act_in_novel(&action, desk)
        {
            return task;
        }
        match action {
            Action::Step(forward) => self.step(forward, desk),
            Action::Line(down) => {
                let distance = self.size.height * ARROW;
                self.glide(if down { distance } else { -distance }, desk)
            }
            Action::TurnLeft | Action::TurnRight => {
                let Some(reading) = self.reading() else {
                    return Task::none();
                };
                let left_to_right = reading.direction() == Direction::LeftToRight;
                let forward = (action == Action::TurnRight) == left_to_right;
                match reading.mode() {
                    Mode::Strip => self.step(forward, desk),
                    Mode::Page => self.turn(forward, desk),
                }
            }
            Action::Start => self.jump(Position::default(), desk),
            Action::End => {
                let Some(reading) = self.reading() else {
                    return Task::none();
                };
                let end = Position {
                    page: reading.page_count() - 1,
                    offset: if reading.mode() == Mode::Strip {
                        1.0
                    } else {
                        0.0
                    },
                };
                let task = self.jump(end, desk);
                // The name of the next chapter is written where it was.
                self.word = None;
                task
            }
            Action::Chapter(forward) => self.open_chapter(forward, desk),
            Action::SetMode(mode) => self.set_mode(mode, desk),
            Action::ToggleMode => {
                // It can come from the button of a word, which is of no use now.
                self.word = None;
                match self.reading().map(Reading::mode) {
                    Some(Mode::Page) => self.set_mode(Mode::Strip, desk),
                    Some(Mode::Strip) => self.set_mode(Mode::Page, desk),
                    None => Task::none(),
                }
            }
            Action::SetFit(fit) => self.set_fit(fit, desk),
            Action::ToggleFit => match self.reading().map(Reading::fit) {
                Some(Fit::Page) => self.set_fit(Fit::Width, desk),
                Some(Fit::Width) => self.set_fit(Fit::Page, desk),
                None => Task::none(),
            },
            Action::SetDirection(direction) => {
                self.choice.direction = Some(direction);
                self.change(desk, move |reading| reading.set_direction(direction))
            }
            Action::ToggleDirection => {
                let (direction, word) = match self.reading().map(Reading::direction) {
                    Some(Direction::LeftToRight) => {
                        (Direction::RightToLeft, "reading_right_to_left")
                    }
                    _ => (Direction::LeftToRight, "reading_left_to_right"),
                };
                self.say(t(word).to_string(), None, desk.now);
                self.act(Action::SetDirection(direction), desk)
            }
            Action::Zoom(zoom) => {
                let at = self.pointer.filter(|_| !self.controls.is_there());
                self.zoom(zoom, at, desk)
            }
            Action::GoTo(position) => {
                self.panel = None;
                self.jump(position, desk)
            }
            Action::Return(back) => self.return_to(back, desk),
            Action::TogglePairs => {
                let two = !self.choice.pairs;
                if self
                    .reading()
                    .is_none_or(|reading| reading.mode() == Mode::Strip)
                {
                    self.say(t("pairs_pages_only").to_string(), None, desk.now);
                    return Task::none();
                }
                let task = self.set_pairs(two, desk);
                let is_narrow = self.size.width < self.size.height;
                let word = match (two, is_narrow) {
                    (true, true) => "pairs_narrow",
                    (true, false) => "pairs_on",
                    (false, _) => "pairs_off",
                };
                self.say(t(word).to_string(), None, desk.now);
                task
            }
            Action::ShiftPairs => self.shift_pairs(desk),
            Action::ToggleMargins => {
                if self
                    .reading()
                    .is_none_or(|reading| reading.mode() == Mode::Strip)
                {
                    self.say(t("margins_pages_only").to_string(), None, desk.now);
                    return Task::none();
                }
                let cuts = !self.choice.margins;
                self.choice.margins = cuts;
                let word = if cuts { "margins_cut" } else { "margins_kept" };
                self.say(t(word).to_string(), None, desk.now);
                self.change(desk, move |reading| reading.cut_margins(cuts))
            }
            Action::Steady => self.toggle_steady(desk),
            Action::Loupe(on) => self.set_loupe(on, desk),
            Action::DecideRepeat(skips) => {
                self.decide(skips, desk);
                Task::none()
            }
            Action::ShowRepeat(folder, page) => {
                self.show_repeat(folder, page, desk);
                Task::none()
            }
            Action::UseAsCover => {
                self.choose_cover(desk);
                Task::none()
            }
            Action::ToggleBookmark => {
                self.toggle_bookmark(desk);
                Task::none()
            }
            Action::RemoveBookmark(bookmark) => {
                self.remove_bookmark(bookmark, desk);
                // The card of its note goes with it. The list stays.
                self.panel
                    .take_if(|panel| matches!(panel, Panel::Note { .. }));
                Task::none()
            }
            Action::PutBack(book, mark) => {
                self.word = None;
                (desk.send)(Command::AddBookmark(book, mark.into()));
                Task::none()
            }
            Action::Show(panel) => {
                let same = self.panel.as_ref().is_some_and(|open| {
                    std::mem::discriminant(open) == std::mem::discriminant(&panel)
                });
                self.panel = (!same).then_some(panel);
                self.thread_moved(desk.now);
                match self.panel {
                    Some(Panel::GoTo(_) | Panel::Find) => operation::focus(FIELD),
                    _ => Task::none(),
                }
            }
            Action::ShowControls => {
                self.controls_held = true;
                self.controls.turn(true, desk.now);
                Task::none()
            }
            Action::Retry => {
                if let Stage::Open(open) = &mut self.stage {
                    if let Some(pdf) = open.current.archive.pdf() {
                        pdf.forgive();
                    }
                    open.pages.retry();
                    return self.load();
                }
                self.open_other(self.book.clone(), None, desk.now)
            }
            Action::Contents => self.show_contents(desk.now),
            Action::Follow => match self.page_link_in_focus() {
                Some(link) => self.follow_link(link, desk),
                None => Task::none(),
            },
            Action::NextLink(forward) => self.next_page_link(forward, desk),
            Action::NextMatch(forward) => self.next_found(forward, desk),
            // The window does the first ones before they come here, and the others
            // are for a novel.
            Action::Fullscreen
            | Action::Close
            | Action::Copy(_)
            | Action::Novel(_)
            | Action::GoToSpot(_) => Task::none(),
        }
    }

    /// Hides what is over the page. False when there was nothing.
    pub fn step_out(&mut self, now: Instant) -> bool {
        if self.loupe.is_some() {
            self.end_loupe();
            return true;
        }
        if self.is_steady() {
            self.stop_running();
            return true;
        }
        let was_dragged = self.drag.take().is_some();
        self.thread_moved(now);
        if self.panel == Some(Panel::Find) {
            self.end_find();
            self.end_document_find();
        }
        self.peek = None;
        if was_dragged
            || self.panel.take().is_some()
            || self.link.take().is_some()
            || self.end_document_find()
            || self.leave_novel()
            || self.proposal.take().is_some()
            || self.offer.take().is_some()
        {
            return true;
        }
        if self.controls_held {
            self.controls_held = false;
            self.controls.turn(false, now);
            return true;
        }
        false
    }

    /// The chapter in the middle of the window, which is the one to name. The one
    /// before can still be at the top.
    fn chapter_in_the_middle(&self) -> (&Book, Which) {
        if let Stage::Open(open) = &self.stage {
            let which = open.chapters.in_the_middle();
            if let Some(chapter) = open.chapter(which) {
                return (&chapter.book, which);
            }
        }
        (&self.book, Which::Current)
    }

    /// The page in the middle of the window, counted from 1, and how many there
    /// are: "14 / 52", or "14-15 / 52" for two of them.
    fn page_numbers(&self) -> Option<String> {
        if self.is_text() {
            return self.told_progress();
        }
        let Stage::Open(open) = &self.stage else {
            return None;
        };
        let which = open.chapters.in_the_middle();
        let reading = open.chapters.get(which)?;
        let (first, last) = match which {
            // It has just come in.
            Which::After => (0, 0),
            _ => reading.current_pages(),
        };
        let count = reading.page_count();
        Some(if first == last {
            format!("{} / {count}", first + 1)
        } else {
            format!("{}-{} / {count}", first + 1, last + 1)
        })
    }

    /// What there is after the book at `which`, for the words between chapters.
    fn following<'l>(&self, which: Which, library: &'l Library) -> Next<'l> {
        let id = match &self.stage {
            Stage::Open(open) => open.chapter(which).map(|chapter| chapter.book.id),
            _ => Some(self.book.id),
        };
        id.map_or_else(Next::default, |id| self.next_to(id, library, true))
    }

    /// The next chapter that can be read, or the one before, and what is missing
    /// on the way.
    fn next_to<'l>(&self, id: BookId, library: &'l Library, forward: bool) -> Next<'l> {
        let (book, left_out) =
            library.around(id, forward, |book| self.unreadable.contains(&book.id));
        let ranks = library.find(id).zip(book);
        let absent = ranks.and_then(|((series, from), book)| {
            let to = series.books.iter().position(|other| other.id == book.id)?;
            let (first, last) = (from.min(to), from.max(to));
            let mut gaps = series.gaps.iter();
            gaps.find(|gap| first < gap.before && gap.before <= last)
        });
        Next {
            book,
            left_out,
            absent,
        }
    }

    fn series<'l>(&self, library: &'l Library) -> Option<&'l Series> {
        library.find(self.book.id).map(|(series, _)| series)
    }

    fn is_alone(&self, library: &Library) -> bool {
        self.series(library).is_none_or(Series::is_alone)
    }
}

impl Word {
    fn stays(&self) -> Duration {
        if self.is_brief {
            BRIEF
        } else if self.button.is_some() || self.is_long {
            BUTTON_STAYS
        } else {
            WORD_STAYS
        }
    }
}

impl Open {
    /// Whether a page in the window is still to come.
    fn is_waiting(&self) -> bool {
        let mut pages = self.chapters.visible().into_iter();
        pages.any(|(which, page)| {
            let reading = self.chapters.get(which);
            !reading.is_some_and(|reading| reading.is_skipped(page.page))
                && matches!(self.page(which, page.page), PageState::Loading)
        })
    }

    /// Whether some pages in the window are those of the file as it was before.
    #[cfg(test)]
    fn shows_old_pages(&self) -> bool {
        let mut pages = self.chapters.visible().into_iter();
        pages.any(|(which, page)| {
            let chapter = self.chapter(which);
            chapter.is_some_and(|chapter| self.pages.is_old(&chapter.archive, page.page))
        })
    }

    fn which(&self, archive: u64) -> Option<Which> {
        let is = |chapter: Option<&Chapter>| {
            chapter.is_some_and(|chapter| chapter.archive.id() == archive)
        };
        if is(Some(&self.current)) {
            Some(Which::Current)
        } else if is(self.before.chapter()) {
            Some(Which::Before)
        } else if is(self.after.chapter()) {
            Some(Which::After)
        } else {
            None
        }
    }

    fn which_has(&self, page: &LoadedPage) -> Option<Which> {
        [Which::Current, Which::Before, Which::After]
            .into_iter()
            .find(|which| {
                self.chapter(*which)
                    .is_some_and(|chapter| page.is_of(&chapter.archive))
            })
    }

    fn chapter(&self, which: Which) -> Option<&Chapter> {
        match which {
            Which::Current => Some(&self.current),
            Which::Before => self.before.chapter(),
            Which::After => self.after.chapter(),
        }
    }

    fn chapter_mut(&mut self, which: Which) -> Option<&mut Chapter> {
        let neighbour = match which {
            Which::Current => return Some(&mut self.current),
            Which::Before => &mut self.before,
            Which::After => &mut self.after,
        };
        match neighbour {
            Neighbour::Open(chapter) => Some(chapter),
            _ => None,
        }
    }

    fn page(&self, which: Which, page: usize) -> PageState<'_> {
        match self.chapter(which) {
            Some(chapter) => self.pages.state(&chapter.archive, page),
            None => PageState::Loading,
        }
    }
}

impl Chapter {
    /// The name of the part of the volume, or of the document, that a place is in.
    fn part_at(&self, position: Position) -> Option<&str> {
        let rank = self.part_rank(position)?;
        Some(self.parts[rank].name.as_str())
    }

    fn part_rank(&self, position: Position) -> Option<usize> {
        let is_before = |part: &&Part| {
            let start = part.position;
            // A title is just under the place that the contents say.
            start.page < position.page
                || (start.page == position.page && start.offset <= position.offset + 0.02)
        };
        self.parts.iter().rposition(|part| is_before(&part))
    }

    fn place(&self, position: Position) -> Place {
        let (checksum, size) = self.archive.page_mark(position.page);
        Place {
            position,
            checksum,
            size: Some(size),
            around: None,
        }
    }

    /// The next opening of the book does not read them again.
    fn keep_sizes(&self, sizes: &[(usize, Result<PageSize, PageError>)], desk: &Desk<'_>) {
        let sizes = sizes.iter().filter_map(|(page, size)| {
            let bytes = self.archive.page_mark(*page).1;
            Some((*page, bytes, *size.as_ref().ok()?))
        });
        (desk.send)(Command::KeepSizes {
            book: self.book.id,
            sizes: sizes.collect(),
        });
    }
}

impl Visit {
    fn is_look(&self, reading: &Reading) -> bool {
        !self.is_reading && !reading.is_read()
    }
}

impl Neighbour {
    fn chapter(&self) -> Option<&Chapter> {
        match self {
            Self::Open(chapter) => Some(chapter),
            _ => None,
        }
    }
}

/// Dropping the handle stops the opening.
fn open_file(
    book: &Book,
    mode: Option<Mode>,
    password: &str,
    message: impl Fn(BookId, Result<Opened, BookError>) -> Message + Send + 'static,
) -> (Task<Message>, task::Handle) {
    let id = book.id;
    let opening = reader::open(book.path.clone(), mode, password.to_string());
    let opening = Task::perform(opening, move |opened| message(id, opened));
    let (opening, handle) = opening.abortable();
    (opening, handle.abort_on_drop())
}

fn set_view(reading: &mut Reading, view: Size, scale: f32, strip_zoom: Option<f64>) {
    reading.set_view(view.width, view.height, scale);
    if reading.mode() == Mode::Strip
        && let Some(zoom) = strip_zoom
    {
        reading.set_zoom(zoom, (view.width / 2.0, 0.0));
    }
}

fn save_place(chapter: &Chapter, reading: &Reading, desk: &Desk<'_>) {
    if let Some(look) = &chapter.look {
        (desk.send)(Command::SavePlace {
            book: chapter.book.id,
            place: look.place.clone(),
            share: look.share,
            is_read: look.is_read,
        });
        return;
    }
    let visit = chapter.visit.as_ref();
    if visit.is_some_and(|visit| visit.is_look(reading)) {
        return;
    }
    let most = if chapter.archive.is_partial() {
        END_OF_WHAT_IS_LEFT
    } else {
        1.0
    };
    (desk.send)(Command::SavePlace {
        book: chapter.book.id,
        place: chapter.place(reading.position()),
        share: reading.progress().min(most),
        is_read: reading.is_read() && !chapter.archive.is_partial(),
    });
}

/// At the end of a chapter: "Chapter 13: read", unless its file lost the real
/// end.
fn words_at_end(chapter: &Chapter, is_read: bool) -> String {
    let key = if chapter.archive.is_partial() {
        "reading_chapter_damaged"
    } else if is_read {
        "reading_chapter_read"
    } else {
        "reading_chapter_end"
    };
    t_with(key, &[("chapter", &wording::name(&chapter.book))])
}

/// "Chapter 14. Chapter 13 cannot be read.", or "Chapter 14. 13 is not in the
/// folder." `is_alone` is for a book without a series. After a damaged chapter
/// that nothing follows, there is no end to speak of.
fn words_about_next(chapter: &Chapter, next: &Next<'_>, is_alone: bool) -> String {
    let missing = next.left_out.map(|book| {
        let is_gone = book.presence != Presence::Here;
        (wording::name(book), is_gone, false)
    });
    let absent = next
        .absent
        .map(|gap| (gap.numbers.clone(), true, gap.count > 1));
    match (next.book, missing.or(absent)) {
        (None, None) if chapter.archive.is_partial() => String::new(),
        (Some(book), Some((missing, is_gone, are_many))) => {
            let key = match (is_gone, are_many) {
                (true, true) => "reading_next_after_many",
                (true, false) => "reading_next_after_missing",
                (false, _) => "reading_next_after_gap",
            };
            let next = wording::name(book);
            t_with(key, &[("next", &next), ("missing", &missing)])
        }
        (Some(book), None) => wording::name(book),
        (None, Some((missing, is_gone, _))) => {
            let key = if is_gone {
                "reading_only_missing"
            } else {
                "reading_only_gap"
            };
            t_with(key, &[("missing", &missing)])
        }
        (None, None) if is_alone => t("reading_the_end").to_string(),
        (None, None) => t("reading_up_to_date").to_string(),
    }
}
