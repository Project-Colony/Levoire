//! The thread that keeps the library: it alone touches the database, and it
//! has the folders searched, watched and examined.
//!
//! The window sends [`Command`]s and never waits. The answers are [`Event`]s,
//! mostly a new [`Library`] each time something changed.

use super::arrange::{Extras, alone, arrange};
use super::examine::{self, Examined};
use super::scan::{self, Scan};
use super::store::{
    self, ChosenCover, CopyFacts, CopyProblem, Repeats, Skipped, Store, StoreProblem, StoredBook,
    look_at,
};
use super::watch::Watch;
use super::{
    Book, BookId, Bookmark, BookmarkId, Folder, Library, NewMark, Outside, Place, Progress,
    SeriesChoice,
};
use crate::NAME;
use crate::archive::{self, BookError, unpack};
use crate::picture::{PageError, PageSize};
use colony_ui::paths;
use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// A file being copied changes all the time: the search waits until it has
/// been quiet for this long.
const QUIET: Duration = Duration::from_secs(2);
/// But not longer than this after the first change.
const PATIENCE: Duration = Duration::from_secs(20);
/// How often an unplugged disk is looked for.
const DISK_CHECK: Duration = Duration::from_secs(10);
/// Books are examined by the dozen each second. The shelves are not redrawn
/// for each of them.
const BETWEEN_LIBRARIES: Duration = Duration::from_millis(250);
/// How many books are examined at once: enough to be quick, few enough to
/// leave the processor to the page being read.
const EXAMINERS: usize = 3;
/// What the name of a chosen cover starts with, in the folder of the covers.
const CHOSEN: &str = "chosen-";
/// How long closing the program waits for the last position to be saved.
const LAST_SAVE: Duration = Duration::from_secs(3);

/// Where the library keeps its own files.
#[derive(Debug, Clone)]
pub struct Places {
    pub database: PathBuf,
    /// In the cache: covers can be made again.
    pub covers: PathBuf,
}

impl Places {
    pub fn usual() -> io::Result<Self> {
        Ok(Self {
            database: paths::locate::data_dir(NAME)?.join("library.db"),
            covers: paths::locate::cache_dir(NAME)?.join("covers"),
        })
    }
}

/// What is known of the pages of a book: their size in bytes, and their
/// dimensions once they were read.
pub type KnownSizes = Vec<(u64, Option<PageSize>)>;

#[derive(Debug, Clone)]
pub enum Command {
    /// The folders of the library, all of them.
    SetFolders(Vec<PathBuf>),
    /// Search the folders again now.
    Refresh,
    /// A file chosen by the user, in the library or not. Answered by
    /// [`Event::Opened`] or [`Event::NotOpened`].
    Open(PathBuf),
    /// The place in the book being read. It also makes it the last one read.
    SavePlace {
        book: BookId,
        place: Place,
        share: f64,
        /// Its end was reached by reading, wherever the reader is now.
        is_read: bool,
    },
    /// Marks books as read or not, puts them back on their shelf, or gives them
    /// what they had before.
    SetProgress(Vec<(BookId, Progress)>),
    /// Takes books off the shelves, or puts them back. Their files stay.
    SetForgotten {
        books: Vec<BookId>,
        forgotten: bool,
    },
    /// The mode, direction and width for all the books of a folder.
    SetChoice {
        folder: PathBuf,
        choice: SeriesChoice,
    },
    /// Puts the first page of a book beside the second one, or alone.
    SetShifted {
        book: BookId,
        shifted: bool,
    },
    /// Looks in the books of a series for the pages of one of them. Answered by
    /// [`Event::Repeats`].
    LookForRepeats {
        book: BookId,
        among: Vec<BookId>,
        folder: PathBuf,
    },
    /// Skips a page in all the books of a series, or shows it and never asks
    /// again.
    DecideRepeat {
        folder: PathBuf,
        page: Skipped,
        skips: bool,
    },
    /// Makes a page the cover of a series. `from` is the line of a strip at the
    /// top of the window.
    ChooseCover {
        folder: PathBuf,
        book: PathBuf,
        page: usize,
        from: Option<f64>,
    },
    /// Gives the books of a series their own covers again.
    ForgetCover(PathBuf),
    /// Answered by [`Event::Bookmarks`], like the three that follow.
    ListBookmarks(BookId),
    AddBookmark(BookId, NewMark),
    SetNote {
        book: BookId,
        bookmark: BookmarkId,
        note: String,
    },
    RemoveBookmark {
        book: BookId,
        bookmark: BookmarkId,
    },
    /// Deletes the covers, which are then made again.
    ClearCovers,
    /// A document ended the process that reads it several times. It is not looked
    /// into again until its file changes, or somebody opens it.
    Refuse(BookId),
    /// Asks for the pages of a book, for a thread that opens it.
    TellSizes {
        book: BookId,
        to: Sender<KnownSizes>,
    },
    /// The dimensions of pages that had to be read, each with its number and its
    /// size in bytes.
    KeepSizes {
        book: BookId,
        sizes: Vec<(usize, u64, PageSize)>,
    },
    /// Answered by [`Event::Copies`].
    ListCopies,
    /// Asks what a file holds before restoring it. Answered by
    /// [`Event::CopyFound`].
    LookAtCopy(PathBuf),
    /// Answered by [`Event::CopySaved`].
    SaveCopy(PathBuf),
    /// Puts a copy in the place of the library. Answered by [`Event::Restored`]:
    /// every [`BookId`] known before that means nothing any more.
    RestoreCopy(PathBuf),
}

impl Command {
    /// Whether it writes that a book was read, or how.
    pub fn leaves_trace(&self) -> bool {
        match self {
            Self::SavePlace { .. }
            | Self::SetProgress(_)
            | Self::SetChoice { .. }
            | Self::AddBookmark(..)
            | Self::SetNote { .. }
            | Self::RemoveBookmark { .. }
            | Self::SetShifted { .. }
            | Self::DecideRepeat { .. }
            | Self::ChooseCover { .. }
            | Self::KeepSizes { .. } => true,
            Self::SetFolders(_)
            | Self::Refresh
            | Self::Open(_)
            | Self::SetForgotten { .. }
            | Self::ListBookmarks(_)
            | Self::LookForRepeats { .. }
            | Self::ForgetCover(_)
            | Self::ClearCovers
            | Self::Refuse(_)
            | Self::TellSizes { .. }
            | Self::ListCopies
            | Self::LookAtCopy(_)
            | Self::SaveCopy(_)
            | Self::RestoreCopy(_) => false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    Library(Arc<Library>),
    /// The book of [`Command::Open`], with what was chosen for its folder.
    Opened {
        book: Box<Book>,
        choice: SeriesChoice,
    },
    NotOpened {
        path: PathBuf,
        error: BookError,
    },
    Bookmarks {
        book: BookId,
        bookmarks: Vec<Bookmark>,
        /// The one that [`Command::AddBookmark`] just made.
        added: Option<BookmarkId>,
    },
    Repeats {
        book: BookId,
        repeats: Repeats,
    },
    /// The end of the search asked for with [`Command::Refresh`], with how many
    /// books are new and how many files are gone.
    Refreshed {
        new: usize,
        gone: usize,
    },
    /// The copies of the library that Levoire made, the most recent first.
    Copies(Vec<CopyFacts>),
    CopyFound(Result<CopyFacts, CopyProblem>),
    CopySaved(Result<PathBuf, CopyProblem>),
    Restored(Result<(), CopyProblem>),
    /// At the start: the database could not be used as it was.
    Store(StoreProblem),
    /// Something was not written in the database, with the reason in the active
    /// language.
    NotSaved(String),
}

/// The window's end of the library.
#[derive(Debug)]
pub struct Librarian {
    inbox: Sender<Message>,
    finished: Receiver<()>,
}

enum Message {
    Command(Command),
    /// From the watch.
    Changed,
    /// `None` when the search was cancelled.
    Searched(Option<Scan>),
    Examined {
        id: BookId,
        fingerprint: u32,
        examined: Result<Examined, BookError>,
    },
    /// The cover of [`Command::ChooseCover`].
    CoverMade {
        folder: PathBuf,
        cover: Result<ChosenCover, PageError>,
    },
    Close,
}

impl Librarian {
    /// Starts the thread. The stream gives the events, and ends after
    /// [`Librarian::close`].
    pub fn start(places: Places) -> (Self, impl Stream<Item = Event> + use<>) {
        let (inbox, messages) = mpsc::channel();
        let (events, stream) = unbounded();
        let (done, finished) = mpsc::channel();
        let own = inbox.clone();
        thread::spawn(move || {
            let mut keeper = Keeper::new(places, own, events);
            keeper.run(&messages);
            // Closes the database before saying so.
            drop(keeper);
            let _ = done.send(());
        });
        (Self { inbox, finished }, stream)
    }

    pub fn send(&self, command: Command) {
        // It fails only once closed, when there is nobody left to answer.
        let _ = self.inbox.send(Message::Command(command));
    }

    /// Ends the thread once all that was sent is written. To call before the
    /// program ends, or the last position could be lost.
    pub fn close(&self) {
        let _ = self.inbox.send(Message::Close);
        if self.finished.recv_timeout(LAST_SAVE) == Err(RecvTimeoutError::Timeout) {
            tracing::warn!("the library did not close in time");
        }
    }
}

struct Keeper {
    store: Store,
    covers: PathBuf,
    inbox: Sender<Message>,
    events: UnboundedSender<Event>,
    watch: Watch,

    folders: Vec<Folder>,
    unreadable: Vec<PathBuf>,
    others: BTreeMap<&'static str, usize>,
    /// The way to stop the search under way.
    search: Option<Arc<AtomicBool>>,
    /// A search was asked for while another one was under way.
    search_again: bool,
    /// The user waits for the result of a search.
    refreshing: bool,
    /// The first and last change since the last search.
    changes: Option<(Instant, Instant)>,
    /// When to look for the disks that are not there.
    disk_check: Instant,

    to_examine: VecDeque<StoredBook>,
    examining: HashSet<BookId>,
    /// Books that failed for a reason that can pass. They wait for the next
    /// search.
    postponed: HashSet<BookId>,
    /// Those forgotten in this session, which can still come back.
    forgotten: HashSet<BookId>,

    /// The chosen covers and the skipped pages. `None` when they have to be read
    /// again.
    extras: Option<Extras>,

    /// Whether the window's library is out of date, and when it was sent.
    outdated: bool,
    sent: Option<Instant>,
}

impl Keeper {
    fn new(places: Places, inbox: Sender<Message>, events: UnboundedSender<Event>) -> Self {
        let (store, problem) = Store::open(&places.database);
        let watch = Watch::new({
            let inbox = inbox.clone();
            move || {
                let _ = inbox.send(Message::Changed);
            }
        });
        let keeper = Self {
            covers: places.covers,
            inbox,
            events,
            watch,
            folders: Vec::new(),
            unreadable: Vec::new(),
            others: BTreeMap::new(),
            search: None,
            search_again: false,
            refreshing: false,
            changes: None,
            disk_check: Instant::now(),
            to_examine: VecDeque::new(),
            examining: HashSet::new(),
            postponed: HashSet::new(),
            forgotten: HashSet::new(),
            extras: None,
            outdated: false,
            sent: None,
            store,
        };
        if let Some(problem) = problem {
            tracing::warn!("database: {problem:?}");
            keeper.tell(Event::Store(problem));
        }
        keeper
    }

    fn run(&mut self, messages: &Receiver<Message>) {
        loop {
            let message = match self.wake_up() {
                Some(when) => messages.recv_timeout(when.saturating_duration_since(Instant::now())),
                None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let result = match message {
                Ok(Message::Close) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(message) => self.receive(message),
                Err(RecvTimeoutError::Timeout) => Ok(()),
            };
            if let Err(error) = result.and_then(|()| self.catch_up()) {
                tracing::error!("database: {error}");
                self.tell(Event::NotSaved(store::reason(&error)));
            }
        }
        if let Some(search) = &self.search {
            search.store(true, Ordering::Relaxed);
        }
        self.remove_forgotten();
        if let Err(error) = self.store.copy_of_the_day() {
            tracing::warn!("the database was not copied: {error:?}");
        }
    }

    /// Nobody can take it back any more.
    fn remove_forgotten(&mut self) {
        let books: Vec<BookId> = self.forgotten.drain().collect();
        if books.is_empty() {
            return;
        }
        match self.store.remove_forgotten(Some(&books)) {
            Ok(files) => {
                for (size, fingerprint) in files {
                    let cover = examine::cover_path(&self.covers, size, fingerprint);
                    let _ = fs::remove_file(examine::small_pages_path(&cover));
                    let _ = fs::remove_file(cover);
                }
            }
            Err(error) => tracing::error!("the forgotten books are still there: {error}"),
        }
        // The covers chosen for the series that went with them.
        if let Err(error) = self.read_extras() {
            tracing::warn!("the chosen covers were not looked at: {error}");
        }
    }

    fn tell(&self, event: Event) {
        // The window can be closed already.
        let _ = self.events.unbounded_send(event);
    }

    /// When there is something to do even if no message comes.
    fn wake_up(&self) -> Option<Instant> {
        let search = self.search_due();
        let library = self.outdated.then(|| {
            self.sent
                .map_or_else(Instant::now, |sent| sent + BETWEEN_LIBRARIES)
        });
        let disk = self
            .folders
            .iter()
            .any(|folder| !folder.available)
            .then_some(self.disk_check);
        [search, library, disk].into_iter().flatten().min()
    }

    fn search_due(&self) -> Option<Instant> {
        // One at a time: this one starts when the other ends.
        if self.search.is_some() {
            return None;
        }
        if self.search_again {
            return Some(Instant::now());
        }
        let (first, last) = self.changes?;
        Some((last + QUIET).min(first + PATIENCE))
    }

    /// Does what is due.
    fn catch_up(&mut self) -> rusqlite::Result<()> {
        let now = Instant::now();
        if self.disk_check <= now {
            self.disk_check = now + DISK_CHECK;
            let is_back = |folder: &Folder| !folder.available && has_files(&folder.path);
            if self.search.is_none() && self.folders.iter().any(is_back) {
                self.start_search()?;
            }
        }
        if self.search_due().is_some_and(|due| due <= Instant::now()) {
            self.start_search()?;
        }
        if self.outdated && self.sent.is_none_or(|sent| sent + BETWEEN_LIBRARIES <= now) {
            self.outdated = false;
            self.sent = Some(now);
            let library = self.library()?;
            self.tell(Event::Library(Arc::new(library)));
        }
        Ok(())
    }

    fn receive(&mut self, message: Message) -> rusqlite::Result<()> {
        match message {
            Message::Command(command) => self.obey(command),
            Message::Changed => {
                let now = Instant::now();
                self.changes = Some((self.changes.map_or(now, |(first, _)| first), now));
                Ok(())
            }
            Message::Searched(scan) => self.end_search(scan),
            Message::Examined {
                id,
                fingerprint,
                examined,
            } => self.end_examination(id, fingerprint, &examined),
            Message::CoverMade { folder, cover } => match cover {
                Ok(cover) => self.set_cover(&folder, Some(&cover)),
                Err(error) => {
                    self.tell(Event::NotSaved(error.message()));
                    Ok(())
                }
            },
            // Handled by the loop.
            Message::Close => Ok(()),
        }
    }

    fn obey(&mut self, command: Command) -> rusqlite::Result<()> {
        match command {
            Command::SetFolders(folders) => {
                self.folders = folders
                    .into_iter()
                    .map(|path| Folder {
                        // The search will tell, but its result is far off for
                        // a big folder.
                        available: has_files(&path),
                        watched: false,
                        path,
                    })
                    .collect();
                self.unreadable.clear();
                self.others.clear();
                self.outdated = true;
                self.start_search()
            }
            Command::Refresh => {
                self.refreshing = true;
                self.start_search()
            }
            Command::Open(path) => self.open(path),
            Command::SavePlace {
                book,
                place,
                share,
                is_read,
            } => {
                self.outdated = true;
                self.store.save_place(book, &place, share, is_read)
            }
            Command::SetShifted { book, shifted } => {
                self.outdated = true;
                self.store.set_shifted(book, shifted)
            }
            Command::LookForRepeats {
                book,
                among,
                folder,
            } => {
                let repeats = self.store.repeats(book, &among, &folder)?;
                self.tell(Event::Repeats { book, repeats });
                Ok(())
            }
            Command::DecideRepeat {
                folder,
                page,
                skips,
            } => {
                self.outdated = true;
                self.extras = None;
                self.store.decide(&folder, &page, skips)
            }
            Command::ChooseCover {
                folder,
                book,
                page,
                from,
            } => {
                self.make_cover(folder, book, page, from);
                Ok(())
            }
            Command::ForgetCover(folder) => self.set_cover(&folder, None),
            Command::SetForgotten { books, forgotten } => {
                self.outdated = true;
                if forgotten {
                    self.forgotten.extend(&books);
                }
                self.store.set_forgotten(&books, forgotten)
            }
            Command::SetProgress(books) => {
                self.outdated = true;
                self.store.set_progress(&books)
            }
            Command::SetChoice { folder, choice } => {
                self.outdated = true;
                self.store.set_choice(&folder, choice)
            }
            Command::ListBookmarks(book) => self.list_bookmarks(book, None),
            Command::AddBookmark(book, mark) => {
                let added = self.store.add_bookmark(book, &mark)?;
                self.list_bookmarks(book, Some(added))
            }
            Command::SetNote {
                book,
                bookmark,
                note,
            } => {
                self.store.set_note(bookmark, &note)?;
                self.list_bookmarks(book, None)
            }
            Command::RemoveBookmark { book, bookmark } => {
                self.store.remove_bookmark(bookmark)?;
                self.list_bookmarks(book, None)
            }
            Command::ClearCovers => self.clear_covers(),
            Command::Refuse(book) => {
                self.outdated = true;
                self.store.refuse(book)
            }
            Command::TellSizes { book, to } => {
                // The book can be closed already.
                let _ = to.send(self.store.known_pages(book)?);
                Ok(())
            }
            Command::KeepSizes { book, sizes } => self.store.keep_sizes(book, &sizes),
            Command::ListCopies => {
                // With the date of the last one.
                self.outdated = true;
                self.tell(Event::Copies(self.store.list_copies()));
                Ok(())
            }
            Command::LookAtCopy(path) => {
                self.tell(Event::CopyFound(look_at(&path)));
                Ok(())
            }
            Command::SaveCopy(path) => {
                let saved = self.store.save_copy(&path).map(|()| path);
                self.tell(Event::CopySaved(saved));
                Ok(())
            }
            Command::RestoreCopy(path) => self.restore(&path),
        }
    }

    fn restore(&mut self, copy: &Path) -> rusqlite::Result<()> {
        let restored = self.store.restore(copy);
        let is_done = restored.is_ok();
        self.tell(Event::Restored(restored));
        if !is_done {
            return Ok(());
        }
        self.to_examine.clear();
        self.postponed.clear();
        self.forgotten.clear();
        self.extras = None;
        self.start_search()
    }

    fn list_bookmarks(&self, book: BookId, added: Option<BookmarkId>) -> rusqlite::Result<()> {
        let bookmarks = self.store.bookmarks(book)?;
        self.tell(Event::Bookmarks {
            book,
            bookmarks,
            added,
        });
        Ok(())
    }

    // Searching.

    /// Starts over when a search is already under way: it could have passed
    /// the place that changed.
    fn start_search(&mut self) -> rusqlite::Result<()> {
        if let Some(search) = &self.search {
            search.store(true, Ordering::Relaxed);
            self.search_again = true;
            return Ok(());
        }
        self.search_again = false;
        self.changes = None;
        self.outdated = true;
        // Watching starts before the search, so nothing falls between the two.
        self.watch_folders();

        let known = self.store.known()?;
        let folders: Vec<PathBuf> = self
            .folders
            .iter()
            .map(|folder| folder.path.clone())
            .collect();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.search = Some(cancelled.clone());
        let inbox = self.inbox.clone();
        thread::spawn(move || {
            let scan = scan::scan(&folders, &known, &cancelled);
            let _ = inbox.send(Message::Searched(scan));
        });
        Ok(())
    }

    fn watch_folders(&mut self) {
        let available = self.folders.iter().filter(|folder| folder.available);
        self.watch
            .set(available.map(|folder| folder.path.as_path()));
        for folder in &mut self.folders {
            folder.watched = self.watch.watches(&folder.path);
        }
    }

    fn end_search(&mut self, scan: Option<Scan>) -> rusqlite::Result<()> {
        let cancelled = self
            .search
            .take()
            .is_none_or(|search| search.load(Ordering::Relaxed));
        self.outdated = true;
        // A search that ended just before it was cancelled looked in the
        // folders of before.
        let Some(scan) = scan.filter(|_| !cancelled) else {
            return Ok(());
        };

        for folder in &mut self.folders {
            folder.available = !scan.unreadable.contains(&folder.path);
        }
        self.watch_folders();
        self.unreadable = scan
            .unreadable
            .iter()
            .filter(|path| self.folders.iter().all(|folder| folder.path != **path))
            .cloned()
            .collect();
        self.others = scan.others.clone();

        let folders: Vec<PathBuf> = self
            .folders
            .iter()
            .map(|folder| folder.path.clone())
            .collect();
        let known = self.store.known()?;
        // The same file under another spelling, through a link for example, is
        // not a copy: the book found takes its place in the library.
        let real_folders: Vec<PathBuf> = folders
            .iter()
            .filter_map(|folder| fs::canonicalize(folder).ok())
            .collect();
        let is_elsewhere = |path: &Path| {
            fs::canonicalize(path)
                .is_ok_and(|path| !real_folders.iter().any(|folder| path.starts_with(folder)))
        };
        let changes = scan::reconcile(&known, &folders, scan, is_elsewhere);
        tracing::info!(
            "search: {} new books, {} changed, {} missing",
            changes.new.len(),
            changes.updated.len(),
            changes.missing.len()
        );
        self.store.apply(&changes)?;
        // The choices follow a series that moved.
        self.extras = None;
        if std::mem::take(&mut self.refreshing) {
            self.tell(Event::Refreshed {
                new: changes.new.len(),
                gone: changes.missing.len(),
            });
        }
        self.postponed.clear();
        self.plan_examinations()
    }

    // Examining.

    /// Lists the books never examined, and those whose cover is gone from the
    /// cache.
    fn plan_examinations(&mut self) -> rusqlite::Result<()> {
        let books = self.store.books()?;
        self.to_examine = books
            .into_iter()
            .filter(|book| {
                let due = match &book.facts {
                    None => true,
                    // Version 0.1.0 did not keep the table of the pages.
                    Some(Ok(facts)) => {
                        !book.is_listed || (facts.cover && !self.cover(book).exists())
                    }
                    // bsdtar can have been installed since.
                    Some(Err(BookError::NoTool)) => unpack::is_possible(),
                    Some(Err(_)) => false,
                };
                due && !book.missing
                    && self.is_reachable(&book.path)
                    && !self.postponed.contains(&book.id)
            })
            .collect();
        self.examine_next();
        Ok(())
    }

    fn is_reachable(&self, path: &Path) -> bool {
        self.folders
            .iter()
            .any(|folder| folder.available && path.starts_with(&folder.path))
    }

    fn cover(&self, book: &StoredBook) -> PathBuf {
        examine::cover_path(&self.covers, book.size, book.fingerprint)
    }

    fn examine_next(&mut self) {
        while self.examining.len() < EXAMINERS
            && let Some(book) = self.to_examine.pop_front()
        {
            if !self.examining.insert(book.id) {
                continue;
            }
            let cover = self.cover(&book);
            let inbox = self.inbox.clone();
            thread::spawn(move || {
                let examined =
                    panic::catch_unwind(AssertUnwindSafe(|| examine::examine(&book.path, &cover)));
                let _ = inbox.send(Message::Examined {
                    id: book.id,
                    fingerprint: book.fingerprint,
                    examined: examined.unwrap_or(Err(BookError::Damaged)),
                });
            });
        }
    }

    fn end_examination(
        &mut self,
        id: BookId,
        fingerprint: u32,
        examined: &Result<Examined, BookError>,
    ) -> rusqlite::Result<()> {
        self.examining.remove(&id);
        self.outdated = true;
        let saved = match examined {
            Err(
                error @ (BookError::Missing
                | BookError::Unreadable(_)
                | BookError::NoRoom
                | BookError::LinuxOnly),
            ) => {
                tracing::warn!("book {} not examined: {error:?}", id.0);
                self.postponed.insert(id);
                Ok(())
            }
            examined => self.store.set_facts(id, fingerprint, examined),
        };
        self.examine_next();
        saved
    }

    fn clear_covers(&mut self) -> rusqlite::Result<()> {
        // Only what `examine` writes, and nothing else that could be there.
        for entry in fs::read_dir(&self.covers).into_iter().flatten().flatten() {
            let path = entry.path();
            let ours = path
                .extension()
                .is_some_and(|extension| extension == "jpg" || extension == "tmp");
            if ours && let Err(error) = fs::remove_file(&path) {
                tracing::warn!("cannot delete {}: {error}", path.display());
            }
        }
        self.outdated = true;
        self.extras = None;
        self.store.forget_facts()?;
        self.plan_examinations()
    }

    // The covers that the reader chooses.

    /// Reads the page on a thread of its own: the archive can take long to open.
    fn make_cover(&self, folder: PathBuf, book: PathBuf, page: usize, from: Option<f64>) {
        let inbox = self.inbox.clone();
        thread::spawn(move || {
            let made = || examine::cover_from(&book, page, from);
            let made = panic::catch_unwind(AssertUnwindSafe(made));
            let cover = made.unwrap_or(Err(PageError::Damaged));
            let cover = cover.map(|(picture, colour)| ChosenCover { picture, colour });
            let _ = inbox.send(Message::CoverMade { folder, cover });
        });
    }

    fn set_cover(&mut self, folder: &Path, cover: Option<&ChosenCover>) -> rusqlite::Result<()> {
        self.outdated = true;
        self.extras = None;
        self.store.set_cover(folder, cover)
    }

    /// Reads what was chosen for the series. The shelves load a cover from its
    /// file, which is made again when the cache was cleared, and deleted when no
    /// series has it any more.
    fn read_extras(&self) -> rusqlite::Result<Extras> {
        let mut covers = HashMap::new();
        for (folder, ChosenCover { picture, colour }) in self.store.chosen_covers()? {
            let name = format!("{CHOSEN}{:08x}.jpg", crc32fast::hash(&picture));
            let path = self.covers.join(name);
            if !path.exists()
                && let Err(error) = examine::write(&path, &picture)
            {
                tracing::warn!("cannot save the cover {}: {error}", path.display());
            }
            covers.insert(folder, (path, colour));
        }
        for entry in fs::read_dir(&self.covers).into_iter().flatten().flatten() {
            let is_chosen = entry.file_name().to_string_lossy().starts_with(CHOSEN);
            let path = entry.path();
            if is_chosen
                && covers.values().all(|(used, _)| *used != path)
                && let Err(error) = fs::remove_file(&path)
            {
                tracing::warn!("cannot delete {}: {error}", path.display());
            }
        }
        let skipped = self.store.skipped()?;
        Ok(Extras { covers, skipped })
    }

    // What the window gets.

    fn library(&mut self) -> rusqlite::Result<Library> {
        let extras = match self.extras.take() {
            Some(extras) => extras,
            None => self.read_extras()?,
        };
        let library = self.library_with(&extras);
        self.extras = Some(extras);
        library
    }

    fn library_with(&self, extras: &Extras) -> rusqlite::Result<Library> {
        let (books, choices) = (self.store.books()?, self.store.choices()?);
        let outside = self.last_outside(&books, &choices);
        let cover = |book: &StoredBook| self.cover(book);
        Ok(Library {
            series: arrange(books, &self.folders, &choices, extras, cover),
            folders: self.folders.clone(),
            searching: self.search.is_some(),
            to_examine: self.to_examine.len() + self.examining.len(),
            unreadable: self.unreadable.clone(),
            others: self.others.clone(),
            last_copy: self.store.last_copy(),
            outside,
        })
    }

    /// The last book read among those that are in none of the folders, as one
    /// opened from the file manager is. Its file has to be there.
    fn last_outside(
        &self,
        books: &[StoredBook],
        choices: &HashMap<PathBuf, SeriesChoice>,
    ) -> Option<Outside> {
        let is_inside = |book: &StoredBook| {
            let mut folders = self.folders.iter();
            folders.any(|folder| book.path.starts_with(&folder.path))
        };
        let mut read: Vec<&StoredBook> = books
            .iter()
            .filter(|book| book.progress.is_under_way() && !book.progress.put_back)
            .filter(|book| {
                let is_locked = archive::is_document(&book.path)
                    && matches!(book.facts, Some(Err(BookError::Locked)));
                (is_locked || !matches!(book.facts, Some(Err(_)))) && !is_inside(book)
            })
            .collect();
        read.sort_by_key(|book| Reverse(book.progress.opened));
        let last = read.into_iter().find(|book| book.path.exists())?.clone();
        Some(Outside {
            choice: choice_apart(choices, &last.path),
            book: alone(last.clone(), self.cover(&last)),
        })
    }

    fn open(&mut self, path: PathBuf) -> rusqlite::Result<()> {
        // A path typed in a terminal is relative to its folder.
        let path = std::path::absolute(&path).unwrap_or(path);
        let error = if archive::is_book(&path) || path.is_dir() {
            match scan::describe(&path) {
                Ok(found) => {
                    let known = self.store.known()?;
                    let path = scan::usual_path(&known, &found);
                    return self.open_found(scan::Found { path, ..found }, &known);
                }
                Err(error) => error.into(),
            }
        } else {
            BookError::NotSupported
        };
        self.tell(Event::NotOpened { path, error });
        Ok(())
    }

    /// Finds the book of this file, or adds it. It is compared like the result
    /// of a search, so it keeps its place if it comes from elsewhere.
    fn open_found(&mut self, found: scan::Found, known: &[scan::Known]) -> rusqlite::Result<()> {
        let path = found.path.clone();
        let scan = Scan {
            found: vec![found],
            ..Scan::default()
        };
        let changes = scan::reconcile(known, &[], scan, Path::exists);
        self.store.apply(&changes)?;
        // Someone who opens a book has not forgotten it.
        self.store.remember(&path)?;
        self.outdated = true;

        let Some(stored) = self.store.book_at(&path)? else {
            self.tell(Event::NotOpened {
                path,
                error: BookError::Missing,
            });
            return Ok(());
        };
        let choice = choice_apart(&self.store.choices()?, &path);
        let cover = self.cover(&stored);
        let book = alone(stored, cover);
        self.tell(Event::Opened {
            book: Box::new(book),
            choice,
        });
        Ok(())
    }
}

/// What was chosen for a book apart from the library. Version 0.1.0 kept it for
/// its folder.
fn choice_apart(choices: &HashMap<PathBuf, SeriesChoice>, book: &Path) -> SeriesChoice {
    let choice = choices.get(book).or_else(|| choices.get(book.parent()?));
    choice.copied().unwrap_or_default()
}

/// Whether a folder is there with something in it. The place where a disk is
/// plugged in can stay, empty, without the disk.
fn has_files(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
}

#[cfg(test)]
mod tests;
