//! The window: its state, what each message does, and how it is drawn.

mod copies;
mod keys;
#[cfg(test)]
mod pictures;
mod sheet;
#[cfg(test)]
mod tests;
mod undo;
mod view;

pub use copies::{Copies, CopiesMessage, contents as copy_contents, date as copy_date};
pub use sheet::{Sheet, SheetAction};

use crate::i18n::{self, t, t_with};
use crate::library::{
    Book, BookId, Command, Event as LibraryEvent, Librarian, Library, Place, Places, Presence,
    Progress, SeriesChoice,
};
use crate::open_with;
use crate::platform;
use crate::preferences::{self, Language, Prefs};
use crate::reading::{self, Action, Desk, Reader};
use crate::shelves::{self, FootKind, Shelf, Shelves, Spot, Target};
use crate::single_instance::{Request, Requests};
use crate::wording;
use colony_ui::preferences::Change;
use colony_ui::theme::{active_palette, effective_accent};
use iced::futures::StreamExt;
use iced::time::{Duration, Instant};
use iced::widget::operation;
use iced::{Element, Event, Size, Subscription, Task, Theme, event, keyboard, window};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use undo::{Given, Undo};

/// From this width, the open book stays beside the shelves.
const WIDE: f32 = 980.0;
/// Its share of the window there, and the space around its page.
const BESIDE: f32 = 0.326;
const WIDEST_BESIDE: f32 = 640.0;
const AROUND_PAGE: f32 = 0.159;
/// How long a word about something done stays.
const NOTICE_STAYS: Duration = Duration::from_secs(7);
const TICK: Duration = Duration::from_millis(250);
/// The field of the search.
pub const SEARCH: &str = "search";

/// What to show at the bottom of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub words: String,
    /// It stays until it is closed.
    pub is_bad: bool,
    pub can_undo: bool,
    since: Instant,
}

pub struct App {
    prefs: Prefs,
    /// Where preferences are saved. `None` keeps them in memory: in the tests,
    /// and on a system without a configuration folder.
    prefs_path: Option<PathBuf>,
    preferences_open: bool,
    /// The selected Preferences category, an index into the category list.
    category: usize,
    /// The open sections of the Preferences page, by key.
    expanded: HashSet<String>,

    librarian: Option<Librarian>,
    /// The first list of books has come.
    knows_library: bool,
    shelves: Shelves,
    reader: Option<Reader>,
    sheet: Option<Sheet>,
    notice: Option<Notice>,
    /// What was dismissed of the trouble with the folders.
    hidden_trouble: Option<String>,
    /// A button has the keyboard, and not the books.
    is_on_button: bool,
    /// The key that moves the page now, or did last.
    moving_key: Option<iced::keyboard::Key>,
    /// What can be taken back, the last one at the end.
    undo: Vec<Undo>,
    /// The book opened elsewhere than at its place, and where.
    left_place: Option<(BookId, Place)>,
    copies: Copies,
    /// The last book is to be opened as soon as it is known.
    resume: bool,

    window: Option<window::Id>,
    size: Size,
    scale: f32,
    fullscreen: bool,
    now: Instant,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Sent by the program's name, by the page's Close button and by Escape.
    TogglePreferences,
    Category(usize),
    ToggleSection(&'static str),
    Preference(Change),
    Language(Language),
    ScrollPreferences(f32),

    Window(window::Id, window::Event),
    Scale(f32),
    Key(keyboard::Event),
    Frame(Instant),
    Tick(Instant),
    /// The session ends.
    Terminate,

    Library(LibraryEvent),
    Request(Request),
    Shelves(shelves::Message),
    Reading(reading::Message),
    Sheet(SheetAction),

    PickFolder,
    PickFile,
    /// `None` when nothing was chosen.
    FolderPicked(Option<PathBuf>),
    FilePicked(Option<PathBuf>),
    RemoveFolder(PathBuf),
    Refresh,
    ClearCovers,
    Copies(CopiesMessage),
    /// Whether the file manager offers Levoire to open books.
    OfferOpenWith(bool),
    /// Puts words on the clipboard.
    Copy(String),

    Search(String),
    OpenSearch,
    CloseSearch,
    /// Enter in the field of the search.
    OpenFocused,
    AllShelves,
    CloseVolume,

    Undo,
    DismissNotice,
    DismissTrouble,
    /// Whether a button has the keyboard.
    OnButton(bool),
}

impl App {
    /// The window without its library: for the tests, and what `boot` starts
    /// from.
    fn new(prefs: Prefs, prefs_path: Option<PathBuf>, librarian: Option<Librarian>) -> Self {
        // Before any text is made.
        prefs.apply();
        Self {
            prefs,
            prefs_path,
            preferences_open: false,
            category: 0,
            expanded: HashSet::new(),
            librarian,
            knows_library: false,
            shelves: Shelves::default(),
            reader: None,
            sheet: None,
            notice: None,
            hidden_trouble: None,
            is_on_button: false,
            undo: Vec::new(),
            moving_key: None,
            left_place: None,
            copies: Copies::Closed,
            resume: false,
            window: None,
            size: Size::ZERO,
            scale: 1.0,
            fullscreen: false,
            now: Instant::now(),
        }
    }

    /// The state at launch, with the saved preferences in effect before the
    /// first frame is drawn.
    pub fn boot(request: &Request, requests: Option<Requests>) -> (Self, Task<Message>) {
        let prefs_path = preferences::file_path();
        let loaded = prefs_path
            .as_deref()
            .map_or(Ok(Prefs::default()), preferences::load);
        let (prefs, prefs_error) = match loaded {
            Ok(prefs) => (prefs, None),
            Err(error) => (Prefs::default(), Some(error)),
        };
        let (librarian, events, places_error) = match Places::usual() {
            Ok(places) => {
                let (librarian, events) = Librarian::start(places);
                (Some(librarian), Task::run(events, Message::Library), None)
            }
            Err(error) => (None, Task::none(), Some(error)),
        };

        let mut app = Self::new(prefs, prefs_path, librarian);
        if let Some(error) = prefs_error {
            tracing::warn!("cannot read the preferences: {error}");
            app.warn(t_with("preferences_load_failed", &[("error", &error)]));
        }
        if let Some(error) = places_error {
            tracing::error!("no folder for the library: {error}");
            app.warn(t_with(
                "library_unavailable",
                &[("reason", &error.to_string())],
            ));
        }
        app.send(Command::SetFolders(app.prefs.folders.clone()));
        match request {
            Request::Show => {}
            Request::Open(path) => app.send(Command::Open(path.clone())),
            Request::Resume => app.resume = true,
        }
        let requests = match requests {
            Some(requests) => Task::run(asked(requests), Message::Request),
            None => Task::none(),
        };
        (app, Task::batch([events, requests]))
    }

    fn send(&self, command: Command) {
        if let Some(librarian) = &self.librarian {
            librarian.send(command);
        }
    }

    fn library(&self) -> &Library {
        self.shelves.library()
    }

    /// Does something with the open book, if there is one.
    fn with_reader(
        &mut self,
        act: impl FnOnce(&mut Reader, &Desk<'_>) -> Task<reading::Message>,
    ) -> Task<Message> {
        let Some(reader) = &mut self.reader else {
            return Task::none();
        };
        let is_secret = reader.is_secret();
        let send = |command: Command| {
            // Nothing that this reader does is ever written.
            if let Some(librarian) = &self.librarian
                && !(is_secret && command.leaves_trace())
            {
                librarian.send(command);
            }
        };
        let desk = Desk {
            library: self.shelves.library(),
            send: &send,
            now: self.now,
        };
        act(reader, &desk).map(Message::Reading)
    }

    fn is_reading(&self) -> bool {
        self.reader.as_ref().is_some_and(Reader::is_whole)
    }

    // What is said at the bottom of the window.

    fn say(&mut self, words: String, can_undo: bool) {
        self.notice = Some(Notice {
            words,
            is_bad: false,
            can_undo,
            since: self.now,
        });
    }

    fn warn(&mut self, words: String) {
        self.notice = Some(Notice {
            words,
            is_bad: true,
            can_undo: false,
            since: self.now,
        });
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if !matches!(message, Message::Frame(_) | Message::Tick(_)) {
            self.now = Instant::now();
        }
        match message {
            Message::TogglePreferences => {
                self.preferences_open = !self.preferences_open;
                self.copies = Copies::Closed;
                self.category = 0;
                self.expanded.clear();
                Task::none()
            }
            Message::Category(index) => {
                self.category = index;
                Task::none()
            }
            Message::ToggleSection(key) => {
                if !self.expanded.remove(key) {
                    self.expanded.insert(key.to_string());
                }
                Task::none()
            }
            Message::Preference(change) => {
                self.prefs.standard.update(change);
                if matches!(change, Change::Theme { .. }) {
                    self.say(t("theme_applied").to_string(), false);
                }
                self.save_preferences();
                self.arrange()
            }
            Message::Language(language) => {
                self.prefs.language = language;
                i18n::set_locale(language.locale());
                self.save_preferences();
                self.arrange()
            }
            Message::ScrollPreferences(distance) => view::scroll_preferences(distance),

            Message::Window(id, event) => self.window_event(id, event),
            Message::Scale(scale) => {
                self.scale = scale;
                self.arrange()
            }
            Message::Key(event) => self.key(event),
            Message::Frame(now) => self.frame(now),
            Message::Tick(now) => self.tick(now),
            Message::Terminate => self.close(),

            Message::Library(event) => self.library_event(event),
            Message::Request(request) => {
                let resumed = match request {
                    Request::Open(path) => {
                        self.send(Command::Open(path));
                        Task::none()
                    }
                    // The book that is open is the one to go on with.
                    Request::Resume if !self.is_reading() => {
                        self.resume = true;
                        self.go_on()
                    }
                    Request::Resume | Request::Show => Task::none(),
                };
                let front = self.window.map_or_else(Task::none, come_to_front);
                Task::batch([resumed, front])
            }
            Message::Shelves(message) => self.shelves_message(message),
            Message::Reading(message) => self.reading_message(message),
            Message::Sheet(action) => self.sheet_action(action),

            Message::PickFolder => Task::perform(platform::pick_folder(), Message::FolderPicked),
            Message::PickFile => Task::perform(platform::pick_file(), Message::FilePicked),
            Message::FolderPicked(folder) => {
                if let Some(folder) = folder {
                    self.add_folder(folder);
                }
                Task::none()
            }
            Message::FilePicked(file) => {
                if let Some(file) = file {
                    self.send(Command::Open(file));
                }
                Task::none()
            }
            Message::RemoveFolder(folder) => {
                let folders = &mut self.prefs.folders;
                if let Some(rank) = folders.iter().position(|known| *known == folder) {
                    folders.remove(rank);
                    self.folders_changed();
                    let name = folder.file_name().unwrap_or(folder.as_os_str());
                    let name = name.to_string_lossy();
                    let words = t_with("folder_removed", &[("folder", &name)]);
                    self.done(Undo::Folder(rank, folder.clone()), words);
                }
                Task::none()
            }
            Message::Refresh => {
                self.send(Command::Refresh);
                self.say(t("empty_searching").to_string(), false);
                Task::none()
            }
            Message::ClearCovers => {
                self.send(Command::ClearCovers);
                self.say(t("covers_cleared").to_string(), false);
                Task::none()
            }

            Message::Copies(message) => self.copies_message(message),
            Message::OfferOpenWith(offered) => {
                self.offer_open_with(offered);
                Task::none()
            }
            Message::Copy(words) => {
                self.say(t("copied").to_string(), false);
                iced::clipboard::write(words)
            }

            Message::OpenSearch => self.search(String::new()),
            Message::Search(query) => self.shelves.set_query(Some(query)).map(Message::Shelves),
            Message::CloseSearch => self.shelves.set_query(None).map(Message::Shelves),
            Message::OpenFocused => match self.shelves.focus().cloned() {
                Some(spot) => self.open_from_shelf(&spot),
                None => Task::none(),
            },
            Message::AllShelves => self.shelves.open_shelf(None).map(Message::Shelves),
            Message::CloseVolume => self.shelves.close_volume().map(Message::Shelves),

            Message::Undo => self.undo(),
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::DismissTrouble => {
                self.hidden_trouble = view::trouble(self);
                self.arrange()
            }
            Message::OnButton(is_on_button) => {
                self.is_on_button = is_on_button;
                Task::none()
            }
        }
    }

    // The window itself.

    fn window_event(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        match event {
            window::Event::Opened { size, .. } => {
                self.window = Some(id);
                self.size = size;
                Task::batch([self.arrange(), window::scale_factor(id).map(Message::Scale)])
            }
            window::Event::Resized(size) => {
                self.size = size;
                // A wider window can have room for the open book again.
                Task::batch([self.arrange(), self.fill_beside()])
            }
            window::Event::Rescaled(scale) => {
                self.scale = scale;
                self.arrange()
            }
            window::Event::Unfocused => {
                let saved = self.with_reader(|reader, desk| {
                    // The key can be let go in another window.
                    reader.stop_running();
                    reader.save(desk);
                    Task::none()
                });
                self.keep_pace();
                saved
            }
            window::Event::CloseRequested => self.close(),
            window::Event::FileDropped(path) => {
                if path.is_dir() {
                    self.add_folder(path);
                } else {
                    self.send(Command::Open(path));
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Saves what is left to save, then ends the program.
    fn close(&mut self) -> Task<Message> {
        self.keep_pace();
        let _ = self.with_reader(|reader, desk| {
            reader.save(desk);
            Task::none()
        });
        if let Some(librarian) = &self.librarian {
            librarian.close();
        }
        iced::exit()
    }

    /// Keeps the speed of the scroll by itself, once it was changed.
    fn keep_pace(&mut self) {
        if let Some(reader) = &self.reader
            && reader.pace() != self.prefs.seconds_per_screen
        {
            self.prefs.seconds_per_screen = reader.pace();
            self.save_preferences();
        }
    }

    /// Gives the shelves and the open book their place, after anything that
    /// changes it.
    fn arrange(&mut self) -> Task<Message> {
        if self.size == Size::ZERO {
            return Task::none();
        }
        let beside = self.beside();
        let shelves = Size::new(self.size.width - beside, self.size.height);
        let header = view::header_height(self);
        // The size of the text or the colours can have changed, not only the
        // room.
        let shelves = Task::batch([
            self.shelves.set_room(shelves, header),
            self.shelves.arrange(),
        ])
        .map(Message::Shelves);
        // The theme and the size of the text change a page of text too.
        let place = self.place_reader();
        let lines = self.with_reader(|reader, _| reader.arrange_novel());
        Task::batch([shelves, place, lines])
    }

    /// The width of the open book beside the shelves.
    fn beside(&self) -> f32 {
        if self.reader.is_some() && self.size.width >= WIDE {
            (self.size.width * BESIDE).min(WIDEST_BESIDE).round()
        } else {
            0.0
        }
    }

    /// The width of the open book now, which changes while it opens.
    fn reader_width(&self) -> f32 {
        let beside = self.beside();
        let whole = self
            .reader
            .as_ref()
            .map_or(0.0, |reader| reader.whole_share(self.now));
        if whole >= 1.0 {
            // On a screen with a scale like 1.5, this is not a whole number.
            return self.size.width;
        }
        (beside + (self.size.width - beside) * whole).round()
    }

    fn place_reader(&mut self) -> Task<Message> {
        let width = self.reader_width();
        let size = Size::new(width, self.size.height);
        let (now, scale) = (self.now, self.scale);
        self.with_reader(|reader, _| {
            let whole = reader.whole_share(now);
            let settled = if reader.is_whole() {
                whole >= 1.0
            } else {
                whole <= 0.0
            };
            let inset = (width * AROUND_PAGE * (1.0 - whole)).round();
            reader.place(size, inset, scale, settled && width > 0.0)
        })
    }

    fn is_moving(&self) -> bool {
        self.shelves.is_moving(self.now)
            || self
                .reader
                .as_ref()
                .is_some_and(|reader| reader.is_moving(self.now))
    }

    /// Whether time alone changes something. A window at rest is not drawn
    /// again.
    fn is_waiting(&self) -> bool {
        let is_leaving = |reader: &Reader| !reader.is_whole() && self.beside() == 0.0;
        self.notice.as_ref().is_some_and(|notice| !notice.is_bad)
            || self
                .reader
                .as_ref()
                .is_some_and(|reader| reader.is_waiting(self.now) || is_leaving(reader))
    }

    fn frame(&mut self, now: Instant) -> Task<Message> {
        self.now = now;
        self.shelves.frame(now);
        let read = self.with_reader(|reader, desk| reader.frame(desk));
        let place = self.place_reader();
        let is_away = |reader: &Reader| !reader.is_whole() && reader.whole_share(now) <= 0.0;
        if self.beside() == 0.0 && self.reader.as_ref().is_some_and(is_away) {
            self.reader = None;
        }
        Task::batch([read, place])
    }

    fn tick(&mut self, now: Instant) -> Task<Message> {
        self.now = now;
        let is_old = |notice: &Notice| {
            !notice.is_bad && now.saturating_duration_since(notice.since) > NOTICE_STAYS
        };
        if self.notice.as_ref().is_some_and(is_old) {
            self.notice = None;
        }
        // Without frames, nobody else looks whether the book is closed.
        let placed = if self.is_moving() {
            Task::none()
        } else {
            self.frame(now)
        };
        Task::batch([placed, self.with_reader(|reader, desk| reader.tick(desk))])
    }

    // The library.

    fn library_event(&mut self, event: LibraryEvent) -> Task<Message> {
        match event {
            LibraryEvent::Library(library) => {
                self.knows_library = true;
                let shelves = self.shelves.set_library(library).map(Message::Shelves);
                // A folder that comes or goes changes the header.
                let room = Size::new(self.size.width - self.beside(), self.size.height);
                let header = view::header_height(self);
                let header = self.shelves.set_room(room, header).map(Message::Shelves);
                if let Some(sheet) = &self.sheet
                    && self.library().find(sheet.book).is_none()
                {
                    self.sheet = None;
                }
                let _ = self.with_reader(|reader, desk| {
                    reader.set_library(desk);
                    Task::none()
                });
                Task::batch([shelves, header, self.fill_beside(), self.go_on()])
            }
            LibraryEvent::Opened { book, choice } => {
                // The library knows its number in the series.
                let known = self.library().find(book.id);
                let (book, choice) = known.map_or((*book, choice), |(series, index)| {
                    (series.books[index].clone(), series.choice)
                });
                self.open(book, choice, None)
            }
            LibraryEvent::NotOpened { path, error } => {
                self.warn(format!(
                    "{}\n{}",
                    path.file_name().unwrap_or(path.as_os_str()).display(),
                    error.message()
                ));
                Task::none()
            }
            LibraryEvent::Bookmarks {
                book,
                bookmarks,
                added,
            } => {
                if let Some(sheet) = &mut self.sheet
                    && sheet.book == book
                {
                    sheet.bookmarks.clone_from(&bookmarks);
                }
                self.with_reader(|reader, _| reader.set_bookmarks(book, bookmarks, added))
            }
            LibraryEvent::Repeats { book, repeats } => {
                self.with_reader(|reader, _| reader.set_repeats(book, repeats))
            }
            LibraryEvent::Refreshed { new, gone } => {
                let found = [("found_new", new), ("found_gone", gone)];
                let found = found.into_iter().filter(|(_, count)| *count > 0);
                let words: Vec<String> = found
                    .map(|(key, count)| wording::counted(key, count))
                    .collect();
                let words = if words.is_empty() {
                    t("found_nothing").to_string()
                } else {
                    words.join(" ")
                };
                self.say(words, false);
                Task::none()
            }
            LibraryEvent::Copies(copies) => {
                self.copies_listed(copies);
                Task::none()
            }
            LibraryEvent::CopyFound(found) => {
                self.copy_found(found);
                Task::none()
            }
            LibraryEvent::CopySaved(saved) => {
                self.copy_saved(saved);
                Task::none()
            }
            LibraryEvent::Restored(restored) => self.copy_restored(restored),
            LibraryEvent::Store(problem) => {
                self.warn(problem.message());
                Task::none()
            }
            LibraryEvent::NotSaved(reason) => {
                self.warn(t_with("library_not_saved", &[("reason", &reason)]));
                Task::none()
            }
        }
    }

    /// Opens the last book at its place, when that was asked for.
    fn go_on(&mut self) -> Task<Message> {
        if !self.resume || !self.knows_library {
            return Task::none();
        }
        let last = self.library().to_resume();
        if let Some((book, choice)) = last.map(|(book, choice)| (book.clone(), choice)) {
            self.resume = false;
            return self.open(book, choice, None);
        }
        // Its file can still be found.
        if !self.library().searching {
            self.resume = false;
            self.say(t("resume_nothing").to_string(), false);
        }
        Task::none()
    }

    fn offer_open_with(&mut self, offered: bool) {
        let done = open_with::file()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
            .and_then(|file| {
                if offered {
                    open_with::offer(&file, &open_with::binary()?)?;
                } else {
                    open_with::withdraw(&file)?;
                }
                open_with::refresh(&file);
                Ok(())
            });
        if let Err(error) = done {
            tracing::warn!("the entry of the file manager is as it was: {error}");
            let reason = match error.kind() {
                io::ErrorKind::AlreadyExists => t("open_with_not_ours").to_string(),
                _ => wording::reason(&error),
            };
            self.warn(t_with("open_with_failed", &[("reason", &reason)]));
        }
    }

    fn add_folder(&mut self, folder: PathBuf) {
        // Inside another one, its books are already there.
        if self
            .prefs
            .folders
            .iter()
            .any(|known| folder.starts_with(known))
        {
            self.say(t("folder_known").to_string(), false);
            return;
        }
        self.prefs
            .folders
            .retain(|known| !known.starts_with(&folder));
        self.prefs.folders.push(folder);
        self.folders_changed();
    }

    fn folders_changed(&mut self) {
        self.save_preferences();
        self.send(Command::SetFolders(self.prefs.folders.clone()));
    }

    /// Writes the preferences after a change; there is no Save button. A
    /// failure is shown, and the change still applies until the window closes.
    fn save_preferences(&mut self) {
        let Some(path) = &self.prefs_path else {
            return;
        };
        if let Err(error) = preferences::save(path, &self.prefs) {
            tracing::warn!("cannot save the preferences: {error}");
            self.warn(t_with(
                "preferences_save_failed",
                &[("error", &wording::reason(&error))],
            ));
        }
    }

    // Opening and closing books.

    /// Keeps the last book read beside the shelves, when there is room.
    fn fill_beside(&mut self) -> Task<Message> {
        if self.is_reading() || self.size.width < WIDE {
            return Task::none();
        }
        let last = self.library().last_read();
        let shown = self.reader.as_ref();
        let shown = shown.filter(|reader| !reader.is_outdated(self.library()));
        let shown = shown.map(|reader| reader.book().id);
        if last.map(|book| book.id) == shown {
            return Task::none();
        }
        let Some(book) = last.cloned() else {
            self.reader = None;
            return self.arrange();
        };
        let choice = self.choice_of(book.id);
        self.keep_pace();
        let (mut reader, task) = Reader::open(book, choice, None, self.now);
        reader.set_pace(self.prefs.seconds_per_screen);
        reader.set_novel_choice(self.prefs.novels);
        self.reader = Some(reader);
        Task::batch([self.arrange(), task.map(Message::Reading)])
    }

    fn choice_of(&self, id: BookId) -> SeriesChoice {
        self.library()
            .find(id)
            .map(|(series, _)| series.choice)
            .unwrap_or_default()
    }

    /// Opens a book over the whole window: where the reader left it, or `at`
    /// another place.
    fn open(&mut self, book: Book, choice: SeriesChoice, at: Option<Place>) -> Task<Message> {
        self.open_as(book, choice, at, false)
    }

    /// The same, and `is_secret` leaves no trace of this reading.
    fn open_as(
        &mut self,
        book: Book,
        choice: SeriesChoice,
        at: Option<Place>,
        is_secret: bool,
    ) -> Task<Message> {
        self.sheet = None;
        self.preferences_open = false;
        // What was said on the shelves would be over the page.
        self.notice = self.notice.take().filter(|notice| notice.is_bad);
        if book.presence != Presence::Here {
            self.warn(format!("{}\n{}", book.title, t("book_missing")));
            return Task::none();
        }
        let shown = self.reader.as_ref();
        let is_here = at.is_none()
            && shown
                .is_some_and(|shown| shown.book().id == book.id && shown.is_secret() == is_secret);
        let opening = if is_here {
            Task::none()
        } else {
            let _ = self.with_reader(|reader, desk| {
                reader.save(desk);
                Task::none()
            });
            self.keep_pace();
            let (mut reader, task) = Reader::open(book, choice, at, self.now);
            reader.set_pace(self.prefs.seconds_per_screen);
            reader.set_novel_choice(self.prefs.novels);
            if is_secret {
                reader.leave_no_trace();
            }
            self.reader = Some(reader);
            task.map(Message::Reading)
        };
        let whole = self.with_reader(|reader, desk| {
            reader.set_whole(true, desk);
            Task::none()
        });
        Task::batch([opening, whole, self.arrange()])
    }

    fn open_from_shelf(&mut self, spot: &Spot) -> Task<Message> {
        if let Some(volume) = self.shelves.volume_at(spot) {
            return self.shelves.open_volume(volume).map(Message::Shelves);
        }
        let Some((series, index)) = self.library().find(spot.book) else {
            return Task::none();
        };
        let (book, choice) = (series.books[index].clone(), series.choice);
        let focus = self
            .shelves
            .set_focus(Some(spot.clone()))
            .map(Message::Shelves);
        Task::batch([focus, self.open(book, choice, None)])
    }

    fn close_book(&mut self) -> Task<Message> {
        let closed = self.with_reader(|reader, desk| {
            reader.set_whole(false, desk);
            Task::none()
        });
        let window = if self.fullscreen {
            self.toggle_fullscreen()
        } else {
            Task::none()
        };
        self.offer_left_place();
        let is_secret = self.reader.as_ref().is_some_and(Reader::is_secret);
        if is_secret {
            self.reader = None;
        }
        // Nothing of a book that failed, or that was read without a trace, can
        // stay beside the shelves, nor a file that was replaced since.
        let is_stale =
            |reader: &Reader| reader.has_failed() || reader.is_outdated(self.shelves.library());
        let beside = if is_secret || self.reader.as_ref().is_some_and(is_stale) {
            self.fill_beside()
        } else {
            Task::none()
        };
        Task::batch([closed, window, beside, self.arrange()])
    }

    fn toggle_fullscreen(&mut self) -> Task<Message> {
        self.fullscreen = !self.fullscreen;
        let mode = if self.fullscreen {
            window::Mode::Fullscreen
        } else {
            window::Mode::Windowed
        };
        self.window
            .map_or_else(Task::none, |id| window::set_mode(id, mode))
    }

    fn reading_message(&mut self, message: reading::Message) -> Task<Message> {
        match &message {
            reading::Message::Do(Action::Close) => return self.close_book(),
            reading::Message::Do(Action::Fullscreen) => return self.toggle_fullscreen(),
            reading::Message::Do(Action::Copy(words)) => {
                return self.update(Message::Copy(words.clone()));
            }
            // The button of the offer at the end says so.
            reading::Message::Do(action) | reading::Message::Key(action)
                if matches!(action, Action::Chapter(true) | Action::Step(true))
                    && self
                        .reader
                        .as_ref()
                        .is_some_and(|reader| reader.is_over(self.library())) =>
            {
                return self.close_book();
            }
            // Beside the shelves, a click opens the book.
            reading::Message::Press(_) if !self.is_reading() => {
                let whole = self.with_reader(|reader, desk| {
                    reader.set_whole(true, desk);
                    Task::none()
                });
                return Task::batch([whole, self.arrange()]);
            }
            // And the wheel leaves it where it is: it only reads an open one.
            reading::Message::Wheel(delta) if !self.is_reading() => {
                let message = shelves::Message::Wheel(*delta, None);
                return self.shelves_message(message);
            }
            _ => {}
        }
        let task = self.with_reader(|reader, desk| reader.update(message, desk));
        self.keep_novel_choice();
        task
    }

    /// Keeps how the novels are shown, for all of them.
    fn keep_novel_choice(&mut self) {
        if let Some(reader) = &self.reader
            && reader.novel_choice() != self.prefs.novels
        {
            self.prefs.novels = reader.novel_choice();
            self.save_preferences();
        }
    }

    // The shelves.

    fn shelves_message(&mut self, message: shelves::Message) -> Task<Message> {
        match &message {
            shelves::Message::Press(Target::Book(spot)) => {
                let spot = spot.clone();
                return self.open_from_shelf(&spot);
            }
            shelves::Message::Press(Target::Name(shelf)) => {
                let shelf = shelf.clone();
                return self.shelves.open_shelf(Some(shelf)).map(Message::Shelves);
            }
            shelves::Message::Press(Target::Foot(FootKind::OpenFile)) => {
                return self.update(Message::PickFile);
            }
            shelves::Message::Press(Target::Foot(_)) => return self.update(Message::PickFolder),
            shelves::Message::Menu(spot) => {
                let spot = spot.clone();
                return self.open_sheet(spot);
            }
            _ => {}
        }
        self.shelves.update(message, self.now).map(Message::Shelves)
    }

    fn open_sheet(&mut self, spot: Spot) -> Task<Message> {
        if let Some(volume) = self.shelves.volume_at(&spot) {
            return self.shelves.open_volume(volume).map(Message::Shelves);
        }
        let series = self.library().find(spot.book).map(|(series, _)| series);
        let sheet = Sheet::new(spot.book);
        self.sheet = Some(match series {
            Some(series) => sheet.with_pictures(series),
            None => sheet,
        });
        self.send(Command::ListBookmarks(spot.book));
        let focus = self.shelves.set_focus(Some(spot));
        self.shelves.hide_card();
        focus.map(Message::Shelves)
    }

    /// Opens the search with what was typed on the shelves.
    fn search(&mut self, typed: String) -> Task<Message> {
        Task::batch([
            self.shelves.set_query(Some(typed)).map(Message::Shelves),
            operation::focus(SEARCH),
            operation::move_cursor_to_end(SEARCH),
        ])
    }

    fn sheet_action(&mut self, action: SheetAction) -> Task<Message> {
        let Some(sheet) = &self.sheet else {
            return Task::none();
        };
        let id = sheet.book;
        let around = match &action {
            SheetAction::At(place) => {
                let mut marks = sheet.bookmarks.iter();
                let mark = marks.find(|mark| mark.place == *place);
                mark.and_then(|mark| mark.around.clone())
            }
            _ => None,
        };
        let Some((series, index)) = self.library().find(id) else {
            self.sheet = None;
            return Task::none();
        };
        let book = series.books[index].clone();
        let folder = series.folder.clone();
        let choice = series.choice;
        let all: Vec<BookId> = series.books.iter().map(|book| book.id).collect();
        let name = wording::name(&book);
        self.sheet = None;
        match action {
            SheetAction::Close => {}
            SheetAction::Open => return self.open(book, choice, None),
            SheetAction::FromStart => return self.open_at(book, choice, Place::default()),
            SheetAction::Secretly => return self.open_as(book, choice, None, true),
            SheetAction::At(place) => {
                let task = self.open_at(book, choice, place);
                if let Some(reader) = &mut self.reader {
                    reader.look_for(around);
                }
                return task;
            }
            SheetAction::Read(read) => {
                let (mark, key): (fn(Progress) -> Progress, _) = if read {
                    (Progress::marked_read, "marked_read")
                } else {
                    (|_| Progress::default(), "marked_unread")
                };
                self.mark(&[id], mark, wording::counted(key, 1));
            }
            SheetAction::AllBefore => {
                let books = self.library().unread_before(id);
                let words = wording::counted("marked_read", books.len());
                self.mark(&books, Progress::marked_read, words);
            }
            SheetAction::PutBack => {
                let put_back = |progress| Progress {
                    put_back: true,
                    ..progress
                };
                self.mark(&[id], put_back, t_with("put_back", &[("book", &name)]));
            }
            SheetAction::Forget => self.forget(vec![id]),
            SheetAction::ForgetSeries => self.forget(all),
            SheetAction::ShowFile => {
                if let Err(error) = platform::show_file(&book.path) {
                    self.warn(t_with(
                        "show_file_failed",
                        &[("reason", &error.to_string())],
                    ));
                }
            }
            SheetAction::ShowAgain(page) => {
                self.send(Command::DecideRepeat {
                    folder,
                    page,
                    skips: false,
                });
                self.say(t("sheet_shown_again").to_string(), false);
            }
            SheetAction::OwnCovers => {
                self.send(Command::ForgetCover(folder));
                self.say(t("cover_forgotten").to_string(), false);
            }
            SheetAction::WholeSeries => {
                let shelf = Shelf::Series(folder);
                return self.shelves.open_shelf(Some(shelf)).map(Message::Shelves);
            }
        }
        Task::none()
    }

    fn forget(&mut self, books: Vec<BookId>) {
        let words = wording::counted("forgotten", books.len());
        self.send(Command::SetForgotten {
            books: books.clone(),
            forgotten: true,
        });
        self.done(Undo::Forgotten(books), words);
    }

    /// Changes the progress of books, and remembers the one they had.
    fn mark(&mut self, books: &[BookId], change: fn(Progress) -> Progress, words: String) {
        let library = self.library();
        let given: Vec<Given> = books
            .iter()
            .filter_map(|id| {
                let (series, index) = library.find(*id)?;
                let before = series.books[index].progress;
                Some(Given {
                    book: *id,
                    before,
                    after: change(before),
                })
            })
            .collect();
        let after = given.iter().map(|given| (given.book, given.after));
        self.send(Command::SetProgress(after.collect()));
        self.done(Undo::Progress(given), words);
    }

    // What the window listens to.

    pub fn subscription(&self) -> Subscription<Message> {
        let events = event::listen_with(|event, status, id| match event {
            Event::Window(event) => Some(Message::Window(id, event)),
            // Escape closes a panel even from its field, which keeps it.
            Event::Keyboard(
                event @ keyboard::Event::KeyPressed {
                    key: keyboard::Key::Named(keyboard::key::Named::Escape),
                    ..
                },
            ) => Some(Message::Key(event)),
            Event::Keyboard(event @ keyboard::Event::KeyReleased { .. }) => {
                Some(Message::Key(event))
            }
            Event::Keyboard(event @ keyboard::Event::KeyPressed { .. })
                if status == event::Status::Ignored =>
            {
                Some(Message::Key(event))
            }
            _ => None,
        });
        let frames = if self.is_moving() {
            window::frames().map(Message::Frame)
        } else {
            Subscription::none()
        };
        let ticks = if self.is_waiting() {
            iced::time::every(TICK).map(Message::Tick)
        } else {
            Subscription::none()
        };
        Subscription::batch([
            events,
            frames,
            ticks,
            Subscription::run(platform::terminated).map(|()| Message::Terminate),
        ])
    }

    /// The iced theme built from the active palette, so the widgets colony-ui
    /// does not draw (scrollbars, the drop-down list) match the rest.
    pub fn theme(&self) -> Theme {
        let palette = active_palette();
        Theme::custom(
            "Colony",
            iced::theme::Palette {
                background: palette.bg_primary,
                text: palette.text_primary,
                primary: effective_accent(),
                success: palette.success,
                warning: palette.warning,
                danger: palette.error,
            },
        )
    }

    pub fn title(&self) -> String {
        match &self.reader {
            Some(reader) if reader.is_whole() => {
                let series = self.library().find(reader.book().id);
                let name = wording::full_name(series.map(|(series, _)| series), reader.book());
                format!("{name} - {}", crate::NAME)
            }
            _ => crate::NAME.to_string(),
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        view::window(self)
    }

    pub fn preferences_file(&self) -> Option<&Path> {
        self.prefs_path.as_deref()
    }
}

/// Wayland lets no program take the focus by itself: there the window only asks
/// for attention, and the compositor decides what to do of it.
fn come_to_front(window: window::Id) -> Task<Message> {
    let attention = Some(window::UserAttention::Informational);
    Task::batch([
        window::gain_focus(window),
        window::request_user_attention(window, attention),
    ])
}

/// What the later launches ask for. The lock that makes this the only one
/// lives as long as the stream.
fn asked(requests: Requests) -> impl iced::futures::Stream<Item = Request> {
    iced::futures::stream::unfold(requests, |mut requests| async move {
        let request = requests.receiver.next().await?;
        Some((request, requests))
    })
}
