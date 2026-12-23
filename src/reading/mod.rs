//! The open book: moving in it, saving the place, and its controls.
//!
//! On a wide window it stays beside the shelves, small. Opened, it takes the
//! whole window and nothing else shows but the page and a thin line.

mod controls;
mod draw;
mod loading;
mod moving;

pub use controls::view;

use crate::archive::{Archive, BookError};
use crate::i18n::{t, t_with};
use crate::library::{
    Book, BookId, Bookmark, BookmarkId, Command, Library, Place, Series, SeriesChoice,
};
use crate::motion::{Fade, Glide};
use crate::picture::{PageError, PageSize};
use crate::reader::{
    self, Chapters, Direction, Fit, LoadedPage, Mode, OpenBook, PageSizes, PageState, Pages,
    Position, Reading, Which,
};
use crate::wording;
use iced::advanced::image::Allocation;
use iced::mouse::ScrollDelta;
use iced::task;
use iced::time::{Duration, Instant};
use iced::widget::operation;
use iced::{Point, Size, Task};

/// How long the book takes to fill the window.
const OPENING: Duration = Duration::from_millis(260);
const CONTROLS: Duration = Duration::from_millis(140);
/// How long the controls stay after the pointer has left the edge.
const CONTROLS_STAY: Duration = Duration::from_millis(1_500);
/// The place is saved once the reader stops, and now and then during a long
/// movement.
const SAVE_AT_REST: Duration = Duration::from_secs(2);
const SAVE_WHILE_MOVING: Duration = Duration::from_secs(5);
/// How long a word about what was done stays, and one with a button.
const WORD_STAYS: Duration = Duration::from_secs(4);
const BUTTON_STAYS: Duration = Duration::from_secs(9);
/// How much of a damaged file is read at the last page that is left: it is not
/// finished, whatever the reader does.
const END_OF_WHAT_IS_LEFT: f64 = 0.99;
/// A press of an arrow, as a share of the window.
const ARROW: f32 = 0.12;
/// The field of the panels, to give it the focus.
pub const FIELD: &str = "reading-field";

#[derive(Debug, Clone)]
pub enum Message {
    Opened(BookId, Result<OpenBook, BookError>),
    NeighbourOpened(Which, BookId, Result<OpenBook, BookError>),
    Sizes(u64, PageSizes),
    Decoded(LoadedPage),
    /// The tiles of a page are on the graphics card.
    Ready(LoadedPage, Vec<Allocation>),
    Pointer(Option<Point>),
    Wheel(ScrollDelta),
    Press(Point),
    Release,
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
    /// Back to the place left by a jump.
    Return,
    /// Adds a bookmark here, or removes the one that is here.
    ToggleBookmark,
    RemoveBookmark(BookmarkId),
    /// Takes back the removal of a bookmark.
    PutBack(BookId, Bookmark),
    Show(Panel),
    ShowControls,
    Retry,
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
    },
    Bookmarks,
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
    /// At one end of the book: a second step opens the next one or the one
    /// before.
    offer: Option<bool>,

    /// The first and last moves since the place was saved.
    unsaved: Option<(Instant, Instant)>,
    /// The saved place and its share, when the file ends before it. The rest can
    /// be on its way, so both are kept as they are until the reader moves.
    beyond: Option<(Place, f64)>,
    rested: bool,
    bookmarks: Vec<Bookmark>,
    /// The next list of bookmarks has a new one, to write a note for.
    noting: bool,
}

/// Something said for a moment, with a button when there is something to do
/// about it.
struct Word {
    text: String,
    button: Option<(&'static str, Action)>,
    /// It takes longer to read.
    is_long: bool,
    since: Instant,
}

enum Stage {
    Opening {
        since: Instant,
        /// Where to open it. The library can say something else meanwhile.
        at: Place,
        /// The place left for that one, to return to.
        left: Option<Position>,
        /// Stops unpacking the file when another book is opened.
        _file: task::Handle,
    },
    Open(Box<Open>),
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
    archive: Archive,
    parts: Vec<(usize, String)>,
    /// Stops reading the sizes when the chapter is closed.
    _sizes: task::Handle,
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
    /// pointer.
    Thread(f64),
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
        let (task, file) = open_file(&book, choice.mode, Message::Opened);
        let reader = Self {
            choice,
            guess: None,
            is_new: book.progress.opened.is_none(),
            is_secret: false,
            moved: None,
            stage: Stage::Opening {
                since: now,
                at: at.unwrap_or_else(|| book.progress.start()),
                left: left.then_some(book.progress.place.position),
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
            unsaved: None,
            beyond: None,
            rested: false,
            bookmarks: Vec::new(),
            noting: false,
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

    /// The chapter offered at one end of the book, forward or not.
    pub fn offered(&self) -> Option<bool> {
        self.offer
    }

    /// Whether the end is reached and nothing comes after it: one step more goes
    /// back to the shelves.
    pub fn is_over(&self, library: &Library) -> bool {
        self.offer == Some(true) && library.around(self.book.id, true).0.is_none()
    }

    pub fn has_failed(&self) -> bool {
        matches!(self.stage, Stage::Failed(_))
    }

    /// Whether the file has other contents than when it was opened.
    pub fn is_outdated(&self, library: &Library) -> bool {
        let Stage::Open(open) = &self.stage else {
            return false;
        };
        let opened = &open.current.book;
        library
            .find(opened.id)
            .is_some_and(|(series, index)| series.books[index].fingerprint != opened.fingerprint)
    }

    /// Whether a page in the window is still to come.
    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        let is_waiting = |open: &Open| {
            let mut pages = open.chapters.visible().into_iter();
            pages.any(|(which, page)| matches!(open.page(which, page.page), PageState::Loading))
        };
        self.settled
            && match &self.stage {
                Stage::Opening { .. } => true,
                Stage::Open(open) => is_waiting(open),
                Stage::Failed(_) => false,
            }
    }

    /// Where the reader is, once the book is open.
    pub fn position(&self) -> Option<Position> {
        self.reading().map(Reading::position)
    }

    /// The mode chosen for the series, or the one guessed for this book.
    fn mode(&self) -> Option<Mode> {
        self.choice.mode.or(self.guess)
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        self.glide.is_moving() || self.whole.is_moving(now) || self.controls.is_moving(now)
    }

    /// Fills the window, or goes back beside the shelves.
    pub fn set_whole(&mut self, whole: bool, desk: &Desk<'_>) {
        let was_whole = self.is_whole();
        if !whole && was_whole {
            self.save(desk);
            self.panel = None;
            self.offer = None;
            self.word = None;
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
            }
        }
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
        let view = self.view_size();
        let zoom = self.choice.strip_zoom.filter(|_| settled && inset == 0.0);
        if let Stage::Open(open) = &mut self.stage {
            open.chapters
                .update_all(|reading| set_view(reading, view, scale, zoom));
        }
        self.load()
    }

    fn view_size(&self) -> Size {
        Size::new(
            (self.size.width - 2.0 * self.inset).max(1.0),
            self.size.height.max(1.0),
        )
    }

    /// For the settings of the series, changed while the book is open.
    pub fn set_library(&mut self, library: &Library) {
        if let Some((series, index)) = library.find(self.book.id) {
            self.book = series.books[index].clone();
            self.choice = series.choice;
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
        self.bookmarks = bookmarks;
        if let Some(bookmark) = added
            && std::mem::take(&mut self.noting)
        {
            self.panel = Some(Panel::Note {
                book,
                bookmark,
                note: String::new(),
            });
            return operation::focus(FIELD);
        }
        Task::none()
    }

    /// Whether something comes with time: a place to save, words or controls that
    /// leave, a book that takes long to open.
    pub fn is_waiting(&self, now: Instant) -> bool {
        !self.settled
            || self.unsaved.is_some()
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
        if let Some((first, last)) = self.unsaved {
            if since(last) > SAVE_AT_REST {
                if self.is_whole()
                    && !self.rested
                    && self.beyond.is_none()
                    && let Stage::Open(open) = &mut self.stage
                {
                    // A chapter that fits in the window was read by now.
                    open.chapters.current_mut().rest();
                    self.rested = true;
                }
                self.save(desk);
            } else if since(first) > SAVE_WHILE_MOVING {
                self.save(desk);
                self.unsaved = Some((now, last));
            }
        }
        Task::none()
    }

    pub fn frame(&mut self, desk: &Desk<'_>) -> Task<Message> {
        if !self.glide.is_moving() {
            return Task::none();
        }
        let part = self.glide.frame(desk.now);
        self.scroll(part, desk)
    }

    // Saving.

    fn touch(&mut self, now: Instant) {
        let first = self.unsaved.map_or(now, |(first, _)| first);
        self.unsaved = Some((first, now));
        self.rested = false;
    }

    /// Saves the place now, if it changed.
    pub fn save(&mut self, desk: &Desk<'_>) {
        if self.unsaved.take().is_none() {
            return;
        }
        if let Some((place, share)) = self.beyond {
            (desk.send)(Command::SavePlace {
                book: self.book.id,
                place,
                share,
            });
        } else if let Stage::Open(open) = &self.stage {
            save_place(&open.current, open.chapters.current(), desk);
        }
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
            since: now,
        });
    }

    // Bookmarks.

    /// The bookmark on what shows at the top of the window.
    fn bookmark_here(&self) -> Option<&Bookmark> {
        let reading = self.reading()?;
        let here = reading.position();
        let near = match reading.mode() {
            Mode::Page => 2.0,
            Mode::Strip => 0.01,
        };
        self.bookmarks.iter().find(|bookmark| {
            let place = bookmark.place.position;
            place.page == here.page && (place.offset - here.offset).abs() < near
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
        (desk.send)(Command::AddBookmark {
            book: self.book.id,
            place: open.current.place(position),
            note: String::new(),
        });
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
                    Ok(book) => self.opened(book, desk),
                    Err(error) => {
                        self.stage = Stage::Failed(error);
                        Task::none()
                    }
                }
            }
            Message::NeighbourOpened(which, id, opened) => {
                self.neighbour_opened(which, id, opened, desk)
            }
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
                    let gutters = picture.gutters.clone();
                    let number = page.page();
                    open.chapters
                        .update(which, |reading| reading.set_gutters(number, &gutters));
                }
                open.pages.finish(page, allocations);
                self.load()
            }
            Message::Pointer(at) => {
                if at != self.pointer {
                    self.pointer_moved = desk.now;
                }
                self.pointer = at;
                if self.is_whole() && self.is_near_edge() && self.drag.is_none() {
                    self.controls_used = desk.now;
                    self.controls.turn(true, desk.now);
                }
                match at {
                    Some(at) => self.drag_to(at, desk),
                    None => Task::none(),
                }
            }
            Message::Wheel(delta) => self.wheel(delta, desk),
            Message::Press(at) => self.press(at, desk),
            Message::Release => self.release(desk),
            Message::Typed(typed) => {
                match &mut self.panel {
                    Some(Panel::GoTo(value)) => {
                        *value = typed.chars().filter(char::is_ascii_digit).take(6).collect();
                    }
                    Some(Panel::Note { note, .. }) => *note = typed.chars().take(300).collect(),
                    _ => {}
                }
                Task::none()
            }
            Message::Submit => match self.panel.take() {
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
                }) => {
                    let note = note.trim().to_string();
                    if !note.is_empty() {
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
        }
    }

    pub fn act(&mut self, action: Action, desk: &Desk<'_>) -> Task<Message> {
        match action {
            Action::Step(forward) => self.step(forward, desk),
            Action::Line(down) => {
                let distance = self.size.height * ARROW;
                self.glide(if down { distance } else { -distance }, desk)
            }
            Action::TurnLeft | Action::TurnRight => {
                let Stage::Open(open) = &mut self.stage else {
                    return Task::none();
                };
                let reading = open.chapters.current_mut();
                if reading.mode() == Mode::Strip {
                    let left_to_right = reading.direction() == Direction::LeftToRight;
                    return self.step((action == Action::TurnRight) == left_to_right, desk);
                }
                let _ = self.glide.finish();
                let step = if action == Action::TurnLeft {
                    reading.turn_left()
                } else {
                    reading.turn_right()
                };
                self.after_step(step, desk)
            }
            Action::Start => self.jump(Position::default(), desk),
            Action::End => {
                // The name of the next chapter is written where it was.
                self.word = None;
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
                self.jump(end, desk)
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
            Action::Return => {
                self.word = None;
                let _ = self.glide.finish();
                let went = match &mut self.stage {
                    Stage::Open(open) => open.chapters.current_mut().return_back(),
                    _ => false,
                };
                if went {
                    self.after_move(true, None, desk)
                } else {
                    Task::none()
                }
            }
            Action::ToggleBookmark => {
                self.toggle_bookmark(desk);
                Task::none()
            }
            Action::RemoveBookmark(bookmark) => {
                self.remove_bookmark(bookmark, desk);
                Task::none()
            }
            Action::PutBack(book, Bookmark { place, note, .. }) => {
                self.word = None;
                (desk.send)(Command::AddBookmark { book, place, note });
                Task::none()
            }
            Action::Show(panel) => {
                let same = self.panel.as_ref().is_some_and(|open| {
                    std::mem::discriminant(open) == std::mem::discriminant(&panel)
                });
                self.panel = (!same).then_some(panel);
                match self.panel {
                    Some(Panel::GoTo(_)) => operation::focus(FIELD),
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
                    open.pages.retry();
                    return self.load();
                }
                self.open_other(self.book.clone(), None, desk.now)
            }
            // The window does these before they come here.
            Action::Fullscreen | Action::Close => Task::none(),
        }
    }

    /// Hides what is over the page. False when there was nothing.
    pub fn step_out(&mut self, now: Instant) -> bool {
        if self.drag.take().is_some() || self.panel.take().is_some() || self.offer.take().is_some()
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
    /// are.
    fn page_numbers(&self) -> Option<(usize, usize)> {
        let Stage::Open(open) = &self.stage else {
            return None;
        };
        let which = open.chapters.in_the_middle();
        let reading = open.chapters.get(which)?;
        let page = match which {
            // It has just come in.
            Which::After => 0,
            _ => reading.current_page(),
        };
        Some((page + 1, reading.page_count()))
    }

    /// What there is after the book at `which`, for the words between chapters:
    /// the next one, and one that cannot be read in between.
    fn following<'l>(
        &self,
        which: Which,
        library: &'l Library,
    ) -> (Option<&'l Book>, Option<&'l Book>) {
        let id = match &self.stage {
            Stage::Open(open) => match which {
                Which::Current => open.current.book.id,
                Which::Before => match open.before.chapter() {
                    Some(chapter) => chapter.book.id,
                    None => return (None, None),
                },
                Which::After => match open.after.chapter() {
                    Some(chapter) => chapter.book.id,
                    None => return (None, None),
                },
            },
            _ => self.book.id,
        };
        library.around(id, true)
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
        if self.button.is_some() || self.is_long {
            BUTTON_STAYS
        } else {
            WORD_STAYS
        }
    }
}

impl Open {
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

    fn page(&self, which: Which, page: usize) -> PageState<'_> {
        match self.chapter(which) {
            Some(chapter) => self.pages.state(&chapter.archive, page),
            None => PageState::Loading,
        }
    }
}

impl Chapter {
    fn place(&self, position: Position) -> Place {
        let (checksum, size) = self.archive.page_mark(position.page);
        Place {
            position,
            checksum,
            size: Some(size),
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
    message: impl Fn(BookId, Result<OpenBook, BookError>) -> Message + Send + 'static,
) -> (Task<Message>, task::Handle) {
    let id = book.id;
    let opening = Task::perform(reader::open(book.path.clone(), mode), move |opened| {
        message(id, opened)
    });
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
    let most = if chapter.archive.is_partial() {
        END_OF_WHAT_IS_LEFT
    } else {
        1.0
    };
    (desk.send)(Command::SavePlace {
        book: chapter.book.id,
        place: chapter.place(reading.position()),
        share: reading.progress().min(most),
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

/// "Chapter 14. Chapter 13 cannot be read." `is_alone` is for a book without a
/// series. After a damaged chapter that nothing follows, there is no end to
/// speak of.
fn words_about_next(
    chapter: &Chapter,
    (next, left_out): (Option<&Book>, Option<&Book>),
    is_alone: bool,
) -> String {
    match (next, left_out) {
        (None, None) if chapter.archive.is_partial() => String::new(),
        (Some(next), Some(left_out)) => t_with(
            "reading_next_after_gap",
            &[
                ("next", &wording::name(next)),
                ("missing", &wording::name(left_out)),
            ],
        ),
        (Some(next), None) => wording::name(next),
        (None, Some(left_out)) => {
            t_with("reading_only_gap", &[("missing", &wording::name(left_out))])
        }
        (None, None) if is_alone => t("reading_the_end").to_string(),
        (None, None) => t("reading_up_to_date").to_string(),
    }
}
