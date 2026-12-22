//! The database: which books are known, where the reader is in each, the
//! bookmarks, and the choices made for a series.
//!
//! It holds nothing that comes from the book files alone except as a copy, so
//! the only thing that cannot be made again is what the reader did.

use super::examine::Facts;
use super::scan::{Changes, Found, Known};
use super::{BookId, Bookmark, BookmarkId, Place, Progress, SeriesChoice};
use crate::archive::BookError;
use crate::i18n::{t, t_with};
use crate::reader::{Direction, Fit, Mode, Position};
use crate::wording;
use rusqlite::backup::Backup;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Row, Transaction, params};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Each entry brings the database from one version to the next. Never change
/// one that was released: add another.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE books (
        id INTEGER PRIMARY KEY,
        -- NULL when another book is now at the place of this one.
        path BLOB UNIQUE,
        size INTEGER NOT NULL,
        modified INTEGER NOT NULL,
        fingerprint INTEGER NOT NULL,
        pages_key INTEGER,
        missing INTEGER NOT NULL DEFAULT 0,
        forgotten INTEGER NOT NULL DEFAULT 0,
        added INTEGER NOT NULL,

        -- Read from the file. NULL in `pages` means: not read yet.
        pages INTEGER,
        problem TEXT,
        title TEXT,
        number TEXT,
        volume TEXT,
        cover INTEGER NOT NULL DEFAULT 0,
        colour INTEGER,

        -- What the reader did.
        page INTEGER NOT NULL DEFAULT 0,
        offset REAL NOT NULL DEFAULT 0,
        -- The checksum of that page, to find it in another version of the file.
        page_checksum INTEGER,
        progress REAL NOT NULL DEFAULT 0,
        finished INTEGER NOT NULL DEFAULT 0,
        put_back INTEGER NOT NULL DEFAULT 0,
        opened INTEGER
    );

    CREATE TABLE bookmarks (
        id INTEGER PRIMARY KEY,
        book INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        page INTEGER NOT NULL,
        offset REAL NOT NULL,
        page_checksum INTEGER,
        note TEXT NOT NULL,
        created INTEGER NOT NULL
    );
    CREATE INDEX bookmarks_by_book ON bookmarks (book);

    CREATE TABLE series (
        folder BLOB PRIMARY KEY,
        mode TEXT,
        direction TEXT,
        fit TEXT,
        strip_zoom REAL
    );
"];

/// How many daily copies of the database are kept.
const COPIES: usize = 7;

/// Why a database could not be opened as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreProblem {
    /// Written by a more recent Levoire. It is left alone, and what happens in
    /// this session is not saved.
    Newer,
    /// Damaged. It was set aside under this name, and the copy made that day
    /// took its place.
    Restored { aside: PathBuf, day: String },
    /// Gone or empty, as after a power cut. The copy made that day took its
    /// place.
    Replaced { day: String },
    /// Damaged and without a good copy. It was set aside under this name and a
    /// new one was started.
    SetAside(PathBuf),
    /// It cannot be written, with the reason. What it holds is shown when it can
    /// still be read, but this session is not saved.
    Unavailable(String),
}

impl StoreProblem {
    /// What to tell the user, in the active language.
    pub fn message(&self) -> String {
        match self {
            Self::Newer => t("library_newer").to_string(),
            Self::Restored { aside, day } => t_with(
                "library_restored",
                &[("path", &aside.display().to_string()), ("day", day)],
            ),
            Self::Replaced { day } => t_with("library_replaced", &[("day", day)]),
            Self::SetAside(path) => t_with(
                "library_set_aside",
                &[("path", &path.display().to_string())],
            ),
            Self::Unavailable(reason) => t_with("library_unavailable", &[("reason", reason)]),
        }
    }
}

pub struct Store {
    db: Connection,
}

/// A row of `books`.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredBook {
    pub id: BookId,
    pub path: PathBuf,
    pub size: u64,
    pub fingerprint: u32,
    pub missing: bool,
    pub added: i64,
    /// `None` until the file has been examined.
    pub facts: Option<Result<Facts, BookError>>,
    pub progress: Progress,
}

impl Store {
    /// Opens the database, and always gives one that works: when the file
    /// cannot be used, the problem says what became of it.
    pub fn open(path: &Path) -> (Self, Option<StoreProblem>) {
        // Copies without a database: it was lost, this is not a first start.
        let can_be_new = copies(path).is_ok_and(|copies| copies.is_empty());
        let (store, problem) = match Self::at(path, can_be_new) {
            Ok(store) => (store, None),
            Err(OpenError::Newer) => return (Self::in_memory(), Some(StoreProblem::Newer)),
            Err(OpenError::Damaged) => match Self::repair(path) {
                Ok((store, problem)) => (store, Some(problem)),
                Err(error) => return Self::unavailable(path, error),
            },
            Err(error) => return Self::unavailable(path, error),
        };
        if let Err(error) = store.copy_of_the_day(path) {
            tracing::warn!("the database was not copied: {error:?}");
        }
        (store, problem)
    }

    /// A full or read-only disk keeps nothing from being read, so the places
    /// still show.
    fn unavailable(path: &Path, error: OpenError) -> (Self, Option<StoreProblem>) {
        let reason = match error {
            OpenError::Other(reason) => reason,
            error => format!("{error:?}"),
        };
        let store = Self::read_only(path).unwrap_or_else(|error| {
            tracing::warn!("the database cannot be read either: {error:?}");
            Self::in_memory()
        });
        (store, Some(StoreProblem::Unavailable(reason)))
    }

    /// What the database holds, copied in memory.
    fn read_only(path: &Path) -> Result<Self, OpenError> {
        let read_only = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut store = Self {
            db: Connection::open_in_memory()?,
        };
        let copied = Connection::open_with_flags(path, read_only)
            .and_then(|file| copy_all(&file, &mut store.db));
        if copied.is_err() {
            // Reading the log of the last changes takes room on the disk. The
            // file alone is complete up to the last time Levoire was closed.
            let file = Connection::open_with_flags(
                format!("file:{}?immutable=1", uri_path(path)),
                read_only | OpenFlags::SQLITE_OPEN_URI,
            )?;
            copy_all(&file, &mut store.db)?;
        }
        if store.version()? > MIGRATIONS.len() {
            return Err(OpenError::Newer);
        }
        store.migrate(MIGRATIONS)?;
        Ok(store)
    }

    /// Sets a damaged database aside and puts the most recent good copy in its
    /// place, or a new one.
    fn repair(path: &Path) -> Result<(Self, StoreProblem), OpenError> {
        let aside = set_aside(path)?;
        for copy in copies(path)?.into_iter().rev() {
            put_in_place(&copy, path)?;
            if let Ok(store) = Self::at(path, false) {
                let day = day_of(&copy);
                let problem = match aside {
                    Some(aside) => StoreProblem::Restored { aside, day },
                    None => StoreProblem::Replaced { day },
                };
                return Ok((store, problem));
            }
        }
        // The last copy tried is not good either.
        if path.exists() {
            fs::remove_file(path)?;
        }
        let aside = aside.unwrap_or_else(|| path.to_path_buf());
        Ok((Self::at(path, true)?, StoreProblem::SetAside(aside)))
    }

    /// Copies the database the first time it is opened each day.
    fn copy_of_the_day(&self, path: &Path) -> Result<(), OpenError> {
        let folder = copies_folder(path);
        let copy = folder.join(format!("{COPY_NAME}{}.db", today()?));
        if copy.exists() {
            return Ok(());
        }
        fs::create_dir_all(&folder)?;
        self.copy_to(&copy)?;
        let copies = copies(path)?;
        for old in &copies[..copies.len().saturating_sub(COPIES)] {
            fs::remove_file(old)?;
        }
        Ok(())
    }

    /// Writes under another name first, so that a copy is never half made.
    fn copy_to(&self, copy: &Path) -> Result<(), OpenError> {
        let temporary = copy.with_extension("tmp");
        if temporary.exists() {
            fs::remove_file(&temporary)?;
        }
        let name = temporary
            .to_str()
            .ok_or_else(|| OpenError::Other("the folder has a name that is not text".into()))?;
        self.db.execute("VACUUM INTO ?1", [name])?;
        sync(&temporary)?;
        Ok(fs::rename(&temporary, copy)?)
    }

    /// A database that is lost when the program ends.
    pub fn in_memory() -> Self {
        let mut store = Self {
            db: Connection::open_in_memory().expect("SQLite opens a database in memory"),
        };
        store
            .migrate(MIGRATIONS)
            .expect("the migrations apply to an empty database");
        store
    }

    /// Opens this file. Only a new database can be empty.
    fn at(path: &Path, can_be_new: bool) -> Result<Self, OpenError> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut store = Self {
            db: Connection::open(path)?,
        };
        let check: String = store
            .db
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if check != "ok" {
            tracing::error!("the database is damaged: {check}");
            return Err(OpenError::Damaged);
        }

        let version = store.version()?;
        if version > MIGRATIONS.len() {
            return Err(OpenError::Newer);
        }
        if version == 0 && !can_be_new {
            return Err(OpenError::Damaged);
        }
        if version > 0 && version < MIGRATIONS.len() {
            let folder = copies_folder(path);
            fs::create_dir_all(&folder)?;
            store.copy_to(&folder.join(format!("before-update-of-version-{version}.db")))?;
        }

        // With the write-ahead log, a power cut can lose the last seconds but
        // not damage the file, and saving a position does not wait for the
        // disk.
        store.db.pragma_update(None, "journal_mode", "WAL")?;
        store.db.pragma_update(None, "synchronous", "NORMAL")?;
        store.migrate(MIGRATIONS)?;
        Ok(store)
    }

    fn version(&self) -> rusqlite::Result<usize> {
        self.db
            .pragma_query_value(None, "user_version", |row| row.get(0))
    }

    /// Applies the migrations that this database does not have yet, all of
    /// them or none.
    fn migrate(&mut self, migrations: &[&str]) -> rusqlite::Result<()> {
        self.db.pragma_update(None, "foreign_keys", true)?;
        let version = self.version()?;
        let change = self.db.transaction()?;
        for migration in &migrations[version..] {
            change.execute_batch(migration)?;
        }
        change.pragma_update(None, "user_version", migrations.len())?;
        change.commit()
    }

    // The library.

    /// Every book ever seen, to compare with the disk.
    pub fn known(&self) -> rusqlite::Result<Vec<Known>> {
        self.db
            .prepare_cached(
                "SELECT id, path, size, modified, fingerprint, pages_key, missing FROM books",
            )?
            .query_map([], |row| {
                Ok(Known {
                    id: BookId(row.get(0)?),
                    path: row.get::<_, Option<Vec<u8>>>(1)?.map(path_from),
                    size: row.get(2)?,
                    modified: row.get(3)?,
                    fingerprint: row.get(4)?,
                    pages_key: row.get(5)?,
                    missing: row.get(6)?,
                })
            })?
            .collect()
    }

    /// The books that have a place on the shelves, missing ones included.
    pub fn books(&self) -> rusqlite::Result<Vec<StoredBook>> {
        self.db
            .prepare_cached(&format!(
                "{SELECT_BOOK} WHERE forgotten = 0 AND path IS NOT NULL"
            ))?
            .query_map([], stored_book)?
            .collect()
    }

    /// Writes what a scan found, all of it or nothing.
    pub fn apply(&mut self, changes: &Changes) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;

        // The places are freed first: chapters that are renamed in a row take
        // the place of one another.
        let taken = changes
            .updated
            .iter()
            .map(|update| &update.found)
            .chain(&changes.new);
        for found in taken {
            change
                .prepare_cached("UPDATE books SET path = NULL WHERE path = ?1")?
                .execute([path_bytes(&found.path)])?;
        }
        for id in &changes.missing {
            change
                .prepare_cached("UPDATE books SET missing = 1 WHERE id = ?1")?
                .execute([id.0])?;
        }
        for update in &changes.updated {
            if let Some(from) = &update.from {
                follow_series(&change, from, &update.found.path)?;
            }
            let found = &update.found;
            change
                .prepare_cached(
                    "UPDATE books SET path = ?2, size = ?3, modified = ?4, fingerprint = ?5,
                        pages_key = ?6, missing = 0,
                        forgotten = forgotten AND NOT missing WHERE id = ?1",
                )?
                .execute(params![
                    update.id.0,
                    path_bytes(&found.path),
                    found.size,
                    found.modified,
                    found.fingerprint,
                    found.pages_key
                ])?;
            if update.other_contents {
                change
                    .prepare_cached("UPDATE books SET pages = NULL, problem = NULL WHERE id = ?1")?
                    .execute([update.id.0])?;
            }
        }
        for found in &changes.new {
            insert(&change, found)?;
        }
        change.commit()
    }

    /// Records what was read in a file, unless the file changed meanwhile.
    pub fn set_facts(
        &self,
        id: BookId,
        fingerprint: u32,
        facts: &Result<Facts, BookError>,
    ) -> rusqlite::Result<()> {
        let problem = facts.as_ref().err().map(problem_code);
        let facts = facts.as_ref().ok();
        let colour = facts
            .and_then(|facts| facts.colour)
            .map(|[red, green, blue]| u32::from_be_bytes([0, red, green, blue]));
        self.db
            .prepare_cached(
                "UPDATE books SET pages = ?3, problem = ?4, title = ?5, number = ?6, volume = ?7,
                    cover = ?8, colour = ?9 WHERE id = ?1 AND fingerprint = ?2",
            )?
            .execute(params![
                id.0,
                fingerprint,
                facts.map_or(0, |facts| facts.pages),
                problem,
                facts.and_then(|facts| facts.title.as_deref()),
                facts.and_then(|facts| facts.number.as_deref()),
                facts.and_then(|facts| facts.volume.as_deref()),
                facts.is_some_and(|facts| facts.cover),
                colour,
            ])?;
        Ok(())
    }

    /// Makes every book be examined again, after the covers were deleted.
    pub fn forget_facts(&self) -> rusqlite::Result<()> {
        self.db.execute("UPDATE books SET pages = NULL", [])?;
        Ok(())
    }

    /// Takes books off the shelves, or puts them back. A missing one also comes
    /// back when its file does.
    pub fn set_forgotten(&mut self, books: &[BookId], forgotten: bool) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        for id in books {
            change
                .prepare_cached("UPDATE books SET forgotten = ?2 WHERE id = ?1")?
                .execute(params![id.0, forgotten])?;
        }
        change.commit()
    }

    /// Puts the book of this file back on the shelves.
    pub fn remember(&self, path: &Path) -> rusqlite::Result<()> {
        self.db.execute(
            "UPDATE books SET forgotten = 0 WHERE path = ?1",
            [path_bytes(path)],
        )?;
        Ok(())
    }

    // What the reader did.

    /// Saves the place in a book that is being read. It becomes the last one
    /// read, even after a session with the clock ahead.
    pub fn save_place(&self, id: BookId, place: Place, share: f64) -> rusqlite::Result<()> {
        self.db
            .prepare_cached(
                "UPDATE books SET page = ?2, offset = ?3, page_checksum = ?4, progress = ?5,
                    opened = max(?6, (SELECT coalesce(max(opened), 0) + 1 FROM books WHERE id <> ?1)),
                    finished = finished OR ?5 >= 1, put_back = 0 WHERE id = ?1",
            )?
            .execute(params![
                id.0,
                place.position.page,
                place.position.offset,
                place.checksum,
                share,
                now()
            ])?;
        Ok(())
    }

    /// Replaces all that is known of the reading of these books: marking them
    /// as read or not, or undoing that.
    pub fn set_progress(&mut self, books: &[(BookId, Progress)]) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        for (id, progress) in books {
            change
                .prepare_cached(
                    "UPDATE books SET page = ?2, offset = ?3, page_checksum = ?4, progress = ?5,
                        finished = ?6, opened = ?7, put_back = ?8 WHERE id = ?1",
                )?
                .execute(params![
                    id.0,
                    progress.place.position.page,
                    progress.place.position.offset,
                    progress.place.checksum,
                    progress.share,
                    progress.finished,
                    progress.opened,
                    progress.put_back
                ])?;
        }
        change.commit()
    }

    pub fn bookmarks(&self, book: BookId) -> rusqlite::Result<Vec<Bookmark>> {
        self.db
            .prepare_cached(
                "SELECT id, page, offset, page_checksum, note, created FROM bookmarks
                    WHERE book = ?1
                    ORDER BY page, offset, id",
            )?
            .query_map([book.0], |row| {
                Ok(Bookmark {
                    id: BookmarkId(row.get(0)?),
                    place: place(row, 1)?,
                    note: row.get(4)?,
                    created: row.get(5)?,
                })
            })?
            .collect()
    }

    pub fn add_bookmark(
        &self,
        book: BookId,
        place: Place,
        note: &str,
    ) -> rusqlite::Result<BookmarkId> {
        self.db.execute(
            "INSERT INTO bookmarks (book, page, offset, page_checksum, note, created)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                book.0,
                place.position.page,
                place.position.offset,
                place.checksum,
                note,
                now()
            ],
        )?;
        Ok(BookmarkId(self.db.last_insert_rowid()))
    }

    pub fn set_note(&self, bookmark: BookmarkId, note: &str) -> rusqlite::Result<()> {
        self.db.execute(
            "UPDATE bookmarks SET note = ?2 WHERE id = ?1",
            params![bookmark.0, note],
        )?;
        Ok(())
    }

    pub fn remove_bookmark(&self, bookmark: BookmarkId) -> rusqlite::Result<()> {
        self.db
            .execute("DELETE FROM bookmarks WHERE id = ?1", [bookmark.0])?;
        Ok(())
    }

    /// What the user chose for the books of a folder.
    pub fn choice(&self, folder: &Path) -> rusqlite::Result<SeriesChoice> {
        let choice = self
            .db
            .prepare_cached(
                "SELECT mode, direction, fit, strip_zoom FROM series WHERE folder = ?1",
            )?
            .query_row([path_bytes(folder)], |row| {
                Ok(SeriesChoice {
                    mode: row.get::<_, Option<String>>(0)?.and_then(mode_from),
                    direction: row.get::<_, Option<String>>(1)?.and_then(direction_from),
                    fit: row.get::<_, Option<String>>(2)?.and_then(fit_from),
                    strip_zoom: row.get(3)?,
                })
            })
            .optional()?;
        Ok(choice.unwrap_or_default())
    }

    pub fn set_choice(&self, folder: &Path, choice: SeriesChoice) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO series (folder, mode, direction, fit, strip_zoom)
                VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                path_bytes(folder),
                choice.mode.map(mode_code),
                choice.direction.map(direction_code),
                choice.fit.map(fit_code),
                choice.strip_zoom
            ],
        )?;
        Ok(())
    }
}

/// The choices made for a series follow its books to another folder, unless
/// that one has its own.
fn follow_series(change: &Transaction, from: &Path, to: &Path) -> rusqlite::Result<()> {
    let (Some(from), Some(to)) = (from.parent(), to.parent()) else {
        return Ok(());
    };
    change
        .prepare_cached(
            "INSERT OR IGNORE INTO series (folder, mode, direction, fit, strip_zoom)
                SELECT ?2, mode, direction, fit, strip_zoom FROM series WHERE folder = ?1",
        )?
        .execute(params![path_bytes(from), path_bytes(to)])?;
    Ok(())
}

fn insert(db: &Connection, found: &Found) -> rusqlite::Result<()> {
    db.prepare_cached(
        "INSERT INTO books (path, size, modified, fingerprint, pages_key, added)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        path_bytes(&found.path),
        found.size,
        found.modified,
        found.fingerprint,
        found.pages_key,
        now()
    ])?;
    Ok(())
}

const SELECT_BOOK: &str = "SELECT id, path, size, fingerprint, missing, added,
    pages, problem, title, number, volume, cover, colour,
    page, offset, page_checksum, progress, finished, opened, put_back FROM books";

fn stored_book(row: &Row) -> rusqlite::Result<StoredBook> {
    let facts = match (row.get(6)?, row.get::<_, Option<String>>(7)?) {
        (None, _) => None,
        (Some(_), Some(problem)) => Some(Err(problem_from(&problem))),
        (Some(pages), None) => Some(Ok(Facts {
            pages,
            title: row.get(8)?,
            number: row.get(9)?,
            volume: row.get(10)?,
            cover: row.get(11)?,
            colour: row.get::<_, Option<u32>>(12)?.map(|colour| {
                let [_, red, green, blue] = colour.to_be_bytes();
                [red, green, blue]
            }),
        })),
    };
    Ok(StoredBook {
        id: BookId(row.get(0)?),
        path: path_from(row.get(1)?),
        size: row.get(2)?,
        fingerprint: row.get(3)?,
        missing: row.get(4)?,
        added: row.get(5)?,
        facts,
        progress: Progress {
            place: place(row, 13)?,
            share: row.get(16)?,
            finished: row.get(17)?,
            opened: row.get(18)?,
            put_back: row.get(19)?,
        },
    })
}

/// Reads a place from three columns: page, offset and checksum.
fn place(row: &Row, first: usize) -> rusqlite::Result<Place> {
    Ok(Place {
        position: Position {
            page: row.get(first)?,
            offset: row.get(first + 1)?,
        },
        checksum: row.get(first + 2)?,
    })
}

/// Milliseconds since 1970.
fn now() -> i64 {
    let age = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    i64::try_from(age.as_millis()).unwrap_or(i64::MAX)
}

// The words written in the database. They stay the same for ever, whatever the
// types are called.

fn mode_code(mode: Mode) -> &'static str {
    match mode {
        Mode::Page => "page",
        Mode::Strip => "strip",
    }
}

fn mode_from(code: String) -> Option<Mode> {
    match code.as_str() {
        "page" => Some(Mode::Page),
        "strip" => Some(Mode::Strip),
        _ => None,
    }
}

fn direction_code(direction: Direction) -> &'static str {
    match direction {
        Direction::LeftToRight => "ltr",
        Direction::RightToLeft => "rtl",
    }
}

fn direction_from(code: String) -> Option<Direction> {
    match code.as_str() {
        "ltr" => Some(Direction::LeftToRight),
        "rtl" => Some(Direction::RightToLeft),
        _ => None,
    }
}

fn fit_code(fit: Fit) -> &'static str {
    match fit {
        Fit::Page => "page",
        Fit::Width => "width",
    }
}

fn fit_from(code: String) -> Option<Fit> {
    match code.as_str() {
        "page" => Some(Fit::Page),
        "width" => Some(Fit::Width),
        _ => None,
    }
}

/// Only for the errors that stay as long as the file does not change. The
/// others are never saved.
fn problem_code(error: &BookError) -> &'static str {
    match error {
        BookError::TooLarge => "too large",
        BookError::NoPages => "no pages",
        BookError::Disguised => "disguised",
        BookError::Damaged
        | BookError::Missing
        | BookError::Unreadable(_)
        | BookError::NotSupported => "damaged",
    }
}

fn problem_from(code: &str) -> BookError {
    match code {
        "too large" => BookError::TooLarge,
        "no pages" => BookError::NoPages,
        "disguised" => BookError::Disguised,
        _ => BookError::Damaged,
    }
}

/// A file name on Linux is any bytes, and archives made elsewhere do hold
/// names in old encodings. They are kept as they are.
#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec()
}

#[cfg(unix)]
fn path_from(bytes: Vec<u8>) -> PathBuf {
    <OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes).into()
}

/// Windows names are UTF-16. The very rare one that is not valid text is not
/// found again under the name written here, so its place in the book is not
/// kept.
#[cfg(not(unix))]
fn path_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(not(unix))]
fn path_from(bytes: Vec<u8>) -> PathBuf {
    OsString::from(String::from_utf8_lossy(&bytes).into_owned()).into()
}

#[derive(Debug)]
enum OpenError {
    Newer,
    Damaged,
    Other(String),
}

impl From<rusqlite::Error> for OpenError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => Self::Damaged,
            _ => {
                tracing::error!("database: {error}");
                Self::Other(reason(&error))
            }
        }
    }
}

impl From<std::io::Error> for OpenError {
    fn from(error: std::io::Error) -> Self {
        tracing::error!("database: {error}");
        Self::Other(wording::reason(&error))
    }
}

/// Why the database could not be used, in the active language when it is one
/// of the usual reasons.
pub fn reason(error: &rusqlite::Error) -> String {
    match error.sqlite_error_code() {
        Some(ErrorCode::DiskFull) => t("reason_disk_full").to_string(),
        Some(ErrorCode::ReadOnly | ErrorCode::PermissionDenied | ErrorCode::CannotOpen) => {
            t("reason_refused").to_string()
        }
        _ => error.to_string(),
    }
}

fn copy_all(from: &Connection, to: &mut Connection) -> rusqlite::Result<()> {
    Backup::new(from, to)?.run_to_completion(1_000, Duration::ZERO, None)
}

/// A path as SQLite reads it in a URI.
fn uri_path(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    path.replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23")
}

/// The start of the name of a daily copy. The day follows.
const COPY_NAME: &str = "library-";

fn copies_folder(path: &Path) -> PathBuf {
    path.with_file_name("backups")
}

/// The date of today, in the form it has in the name of a copy.
fn today() -> rusqlite::Result<String> {
    Connection::open_in_memory()?.query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))
}

fn day_of(copy: &Path) -> String {
    let name = copy.file_stem().unwrap_or_default().to_string_lossy();
    name.trim_start_matches(COPY_NAME).to_string()
}

/// Copies a daily copy to the place of the database. The disk has it before it
/// takes the name, or a power cut could leave an empty file.
fn put_in_place(copy: &Path, path: &Path) -> std::io::Result<()> {
    let temporary = path.with_extension("tmp");
    fs::copy(copy, &temporary)?;
    sync(&temporary)?;
    fs::rename(&temporary, path)
}

/// Waits until the disk has all of a file. Windows wants the right to write it.
fn sync(path: &Path) -> std::io::Result<()> {
    fs::File::options().write(true).open(path)?.sync_all()
}

/// The daily copies, the oldest first. One dated after today was made with the
/// clock ahead: nobody knows how old it is, so it counts as older than the
/// others.
fn copies(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let folder = match fs::read_dir(copies_folder(path)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        folder => folder?,
    };
    let mut copies: Vec<PathBuf> = folder
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with(COPY_NAME) && name.ends_with(".db")
        })
        .collect();
    let today = today().unwrap_or_else(|_| "9999".to_string());
    copies.sort_by_cached_key(|copy| (day_of(copy) <= today, copy.clone()));
    Ok(copies)
}

/// Renames a damaged database instead of deleting it: someone could still save
/// the positions it holds. `None` when there was nothing in it.
fn set_aside(path: &Path) -> std::io::Result<Option<PathBuf>> {
    if fs::metadata(path).map_or(0, |file| file.len()) == 0 {
        return Ok(None);
    }
    let with_suffix = |path: &Path, suffix: &str| {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    };
    let aside = with_suffix(path, &format!(".damaged-{}", now()));
    fs::rename(path, &aside)?;
    // The log of the old database must not be applied to the new one.
    for log in ["-wal", "-shm"] {
        let _ = fs::rename(with_suffix(path, log), with_suffix(&aside, log));
    }
    Ok(Some(aside))
}

#[cfg(test)]
mod tests {
    use super::super::scan::Update;
    use super::*;

    fn found(path: &str, contents: u32) -> Found {
        Found {
            path: path.into(),
            size: 5_000_000_000,
            modified: 1,
            fingerprint: contents,
            pages_key: Some(u64::from(contents) | 5 << 32),
        }
    }

    fn with_books(paths: &[&str]) -> (Store, Vec<BookId>) {
        let mut store = Store::in_memory();
        let new = paths
            .iter()
            .enumerate()
            .map(|(index, path)| found(path, index as u32))
            .collect();
        store
            .apply(&Changes {
                new,
                ..Changes::default()
            })
            .unwrap();
        let ids = store.known().unwrap().iter().map(|book| book.id).collect();
        (store, ids)
    }

    fn moved(id: BookId, from: &str, to: &str, contents: u32) -> Update {
        Update {
            id,
            from: Some(from.into()),
            found: found(to, contents),
            other_contents: false,
        }
    }

    fn at(page: usize, offset: f64) -> Place {
        Place {
            position: Position { page, offset },
            checksum: Some(u32::MAX - page as u32),
        }
    }

    fn book(store: &Store, id: BookId) -> StoredBook {
        let books = store.books().unwrap();
        books.into_iter().find(|book| book.id == id).unwrap()
    }

    fn facts() -> Facts {
        Facts {
            pages: 20,
            title: Some("Le départ".into()),
            number: Some("4.5".into()),
            volume: None,
            cover: true,
            colour: Some([200, 0, 7]),
        }
    }

    #[test]
    fn chapters_renamed_in_a_row_keep_their_own_place() {
        let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz", "/l/3.cbz"]);
        for (page, id) in ids.iter().enumerate() {
            store.save_place(*id, at(page + 1, 0.5), 0.5).unwrap();
        }

        store
            .apply(&Changes {
                updated: vec![
                    moved(ids[1], "/l/2.cbz", "/l/1.cbz", 1),
                    moved(ids[2], "/l/3.cbz", "/l/2.cbz", 2),
                ],
                missing: vec![ids[0]],
                new: vec![found("/l/3.cbz", 9)],
            })
            .unwrap();

        let mut places: Vec<_> = store
            .books()
            .unwrap()
            .into_iter()
            .map(|book| (book.path, book.progress.place.position.page))
            .collect();
        places.sort();
        assert_eq!(
            places,
            [
                (PathBuf::from("/l/1.cbz"), 2),
                (PathBuf::from("/l/2.cbz"), 3),
                (PathBuf::from("/l/3.cbz"), 0),
            ]
        );
        let lost = &store.known().unwrap()[0];
        assert!(lost.missing && lost.path.is_none());
    }

    #[test]
    fn a_choice_follows_a_renamed_series_but_not_over_another_one() {
        let (mut store, ids) = with_books(&["/l/old/1.cbz"]);
        let strip = SeriesChoice {
            mode: Some(Mode::Strip),
            fit: Some(Fit::Width),
            strip_zoom: Some(1.1),
            direction: None,
        };
        let manga = SeriesChoice {
            mode: Some(Mode::Page),
            direction: Some(Direction::RightToLeft),
            ..SeriesChoice::default()
        };
        store.set_choice(Path::new("/l/old"), manga).unwrap();
        store.set_choice(Path::new("/l/old"), strip).unwrap();
        store.set_choice(Path::new("/l/other"), manga).unwrap();

        for (from, to) in [("old", "new"), ("new", "other")] {
            let (from, to) = (format!("/l/{from}/1.cbz"), format!("/l/{to}/1.cbz"));
            store
                .apply(&Changes {
                    updated: vec![moved(ids[0], &from, &to, 0)],
                    ..Changes::default()
                })
                .unwrap();
        }

        assert_eq!(store.choice(Path::new("/l/new")).unwrap(), strip);
        assert_eq!(store.choice(Path::new("/l/other")).unwrap(), manga);
        assert_eq!(
            store.choice(Path::new("/l/none")).unwrap(),
            SeriesChoice::default()
        );
    }

    #[test]
    fn facts_are_kept_until_the_file_changes() {
        let (mut store, ids) = with_books(&["/l/1.cbz"]);
        let id = ids[0];
        assert_eq!(book(&store, id).facts, None);

        store.set_facts(id, 77, &Ok(facts())).unwrap();
        assert_eq!(book(&store, id).facts, None, "an old file");
        store.set_facts(id, 0, &Ok(facts())).unwrap();
        assert_eq!(book(&store, id).facts, Some(Ok(facts())));

        store.save_place(id, at(3, 0.0), 0.2).unwrap();
        store
            .apply(&Changes {
                updated: vec![Update {
                    other_contents: true,
                    ..moved(id, "/l/1.cbz", "/l/1.cbz", 5)
                }],
                ..Changes::default()
            })
            .unwrap();
        let stored = book(&store, id);
        assert_eq!((stored.facts, stored.fingerprint), (None, 5));
        assert_eq!(stored.progress.place, at(3, 0.0));

        for problem in [
            BookError::Damaged,
            BookError::TooLarge,
            BookError::NoPages,
            BookError::Disguised,
        ] {
            store.set_facts(id, 5, &Err(problem.clone())).unwrap();
            let stored = book(&store, id);
            assert_eq!(stored.facts, Some(Err(problem)));
        }
    }

    #[test]
    fn a_finished_book_stays_finished_when_it_is_read_again() {
        let (mut store, ids) = with_books(&["/l/1.cbz"]);
        store.save_place(ids[0], at(9, 0.25), 1.0).unwrap();
        store.save_place(ids[0], at(1, 0.0), 0.2).unwrap();

        let read = book(&store, ids[0]).progress;
        assert!(read.finished && read.opened.is_some());
        assert_eq!((read.place, read.share), (at(1, 0.0), 0.2));

        store
            .set_progress(&[(ids[0], Progress::default())])
            .unwrap();
        let unread = book(&store, ids[0]).progress;
        assert_eq!(unread, Progress::default());
        store.set_progress(&[(ids[0], read)]).unwrap();
        assert_eq!(book(&store, ids[0]).progress, read);
    }

    #[test]
    fn bookmarks_come_in_the_order_of_the_book() {
        let (store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz"]);
        store.add_bookmark(ids[0], at(5, 0.5), "le duel").unwrap();
        store.add_bookmark(ids[0], at(2, 0.0), "").unwrap();
        store.add_bookmark(ids[1], at(1, 0.0), "autre").unwrap();

        let marks = store.bookmarks(ids[0]).unwrap();
        let places: Vec<_> = marks
            .iter()
            .map(|mark| (mark.place.position.page, mark.note.as_str()))
            .collect();
        assert_eq!(places, [(2, ""), (5, "le duel")]);

        store.set_note(marks[0].id, "carte").unwrap();
        store.remove_bookmark(marks[1].id).unwrap();
        let marks = store.bookmarks(ids[0]).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].note, "carte");
        assert_eq!(store.bookmarks(ids[1]).unwrap().len(), 1);
    }

    #[test]
    fn a_database_is_kept_from_one_start_to_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data").join("library.db");
        for start in 0..2 {
            let (mut store, problem) = Store::open(&path);
            assert_eq!(problem, None);
            assert_eq!(store.known().unwrap().len(), start);
            store
                .apply(&Changes {
                    new: vec![found(&format!("/l/{start}.cbz"), 0)],
                    ..Changes::default()
                })
                .unwrap();
        }
    }

    #[test]
    fn a_database_from_a_newer_version_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.db");
        drop(Store::open(&path));
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 999)
            .unwrap();
        let before = fs::read(&path).unwrap();

        let (store, problem) = Store::open(&path);
        assert_eq!(problem, Some(StoreProblem::Newer));
        assert!(store.known().unwrap().is_empty(), "it still works");
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_forgotten_book_leaves_the_shelves_until_its_file_is_back() {
        let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz"]);
        store
            .apply(&Changes {
                missing: vec![ids[0]],
                ..Changes::default()
            })
            .unwrap();
        assert!(book(&store, ids[0]).missing, "still on its shelf");
        store.save_place(ids[0], at(4, 0.0), 0.5).unwrap();

        store.set_forgotten(&ids, true).unwrap();
        assert!(store.books().unwrap().is_empty());
        store
            .apply(&Changes {
                updated: vec![
                    moved(ids[0], "/l/1.cbz", "/l/a.cbz", 0),
                    moved(ids[1], "/l/2.cbz", "/l/b.cbz", 1),
                ],
                ..Changes::default()
            })
            .unwrap();
        assert_eq!(book(&store, ids[0]).progress.place, at(4, 0.0));
        assert_eq!(store.books().unwrap().len(), 1, "the other never left");
        store.set_forgotten(&ids, false).unwrap();
        assert_eq!(store.books().unwrap().len(), 2);
    }

    /// Writes in the middle of the file, as a failing disk would.
    fn damage(path: &Path) {
        let mut bytes = fs::read(path).unwrap();
        let middle = bytes.len() / 2;
        bytes[4_096..middle + 4_096].fill(0x5a);
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_damaged_database_is_replaced_by_the_last_good_copy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.db");
        let (mut store, _) = Store::open(&path);
        store
            .apply(&Changes {
                new: vec![found("/l/1.cbz", 0)],
                ..Changes::default()
            })
            .unwrap();
        drop(store);
        let backups = copies_folder(&path);
        for old in fs::read_dir(&backups).unwrap() {
            fs::remove_file(old.unwrap().path()).unwrap();
        }
        let good = backups.join("library-2020-01-01.db");
        drop(Store::open(&path));
        let today = copies(&path).unwrap().remove(0);
        fs::rename(&today, &good).unwrap();
        // A more recent copy, but a bad one.
        fs::write(&today, "nothing").unwrap();
        damage(&path);

        let (store, problem) = Store::open(&path);
        assert_eq!(store.known().unwrap().len(), 1);
        let Some(StoreProblem::Restored { aside, day }) = problem else {
            panic!("{problem:?}");
        };
        assert!(aside.exists());
        assert_eq!(day, "2020-01-01");
    }

    /// A power cut can leave the name without the contents.
    #[test]
    fn a_lost_database_is_replaced_by_the_last_copy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.db");
        drop(Store::open(&path));
        let new = vec![found("/l/1.cbz", 0)];
        let (mut store, _) = Store::open(&path);
        store
            .apply(&Changes {
                new,
                ..Changes::default()
            })
            .unwrap();
        let good = copies_folder(&path).join("library-2020-01-01.db");
        store.copy_to(&good).unwrap();
        drop(store);
        for copy in copies(&path).unwrap() {
            if copy != good {
                fs::remove_file(copy).unwrap();
            }
        }

        let lose: [&dyn Fn(); 3] = [
            &|| fs::write(&path, "").unwrap(),
            &|| fs::write(&path, [0; 40_960]).unwrap(),
            &|| fs::remove_file(&path).unwrap(),
        ];
        for lose in lose {
            lose();
            let (store, problem) = Store::open(&path);
            assert!(problem.is_some(), "it is said");
            assert_eq!(store.known().unwrap().len(), 1);
            drop(store);
            let today = copies(&path).unwrap().pop().unwrap();
            assert_ne!(today, good);
            fs::remove_file(today).unwrap();
        }
    }

    #[test]
    fn copies_made_with_the_clock_ahead_do_not_replace_those_of_today() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.db");
        drop(Store::open(&path));
        let today = copies(&path).unwrap().remove(0);
        for day in 1..=7 {
            let ahead = today.with_file_name(format!("library-2999-01-0{day}.db"));
            fs::copy(&today, ahead).unwrap();
        }
        fs::remove_file(&today).unwrap();

        drop(Store::open(&path));
        let kept = copies(&path).unwrap();
        assert_eq!(kept.len(), COPIES);
        assert_eq!(kept.last(), Some(&today), "and it is the first to restore");
    }

    #[test]
    fn the_last_book_read_is_the_last_one_whatever_the_clock_was() {
        let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz"]);
        let ahead = Progress {
            opened: Some(now() + 1_000_000_000),
            ..Progress::default()
        };
        store.set_progress(&[(ids[0], ahead)]).unwrap();
        store.save_place(ids[1], at(1, 0.0), 0.5).unwrap();
        let opened = |id| book(&store, id).progress.opened;
        assert!(opened(ids[1]) > opened(ids[0]));
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_that_refuses_writing_still_shows_the_library() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("100% sure?");
        let path = data.join("library.db");
        let (mut store, _) = Store::open(&path);
        store
            .apply(&Changes {
                new: vec![found("/l/1.cbz", 0)],
                ..Changes::default()
            })
            .unwrap();
        drop(store);
        let allow = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(&path, 0o444);
        allow(&data, 0o555);
        let (store, problem) = Store::open(&path);
        allow(&data, 0o755);

        assert!(matches!(problem, Some(StoreProblem::Unavailable(_))));
        assert_eq!(store.known().unwrap().len(), 1);
    }

    #[test]
    fn a_copy_is_made_each_day_and_a_week_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.db");
        let backups = copies_folder(&path);
        fs::create_dir(&backups).unwrap();
        for day in 1..=9 {
            fs::write(backups.join(format!("library-2020-01-0{day}.db")), "").unwrap();
        }
        fs::write(backups.join("mine.db"), "").unwrap();

        drop(Store::at(&path, true));
        drop(Store::open(&path));
        let kept = copies(&path).unwrap();
        assert_eq!(kept.len(), COPIES);
        assert!(kept[0].ends_with("library-2020-01-04.db"));
        assert!(backups.join("mine.db").exists());
        let today = fs::metadata(&kept[6]).unwrap().modified().unwrap();
        drop(Store::open(&path));
        let again = fs::metadata(&kept[6]).unwrap().modified().unwrap();
        assert_eq!(today, again, "once a day");
    }

    #[test]
    fn a_migration_adds_to_what_is_there_or_does_nothing() {
        let (mut store, _) = with_books(&["/l/1.cbz"]);
        let more = [
            MIGRATIONS[0],
            "ALTER TABLE books ADD COLUMN rating INTEGER;",
        ];
        store.migrate(&more).unwrap();
        assert_eq!(
            (store.version().unwrap(), store.known().unwrap().len()),
            (2, 1)
        );

        let broken = [more[0], more[1], "DELETE FROM books; NOT SQL;"];
        assert!(store.migrate(&broken).is_err());
        assert_eq!(
            (store.version().unwrap(), store.known().unwrap().len()),
            (2, 1)
        );
    }

    #[test]
    fn a_damaged_database_without_a_copy_is_set_aside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.db");
        fs::write(&path, vec![b'x'; 5_000]).unwrap();

        let (store, problem) = Store::open(&path);
        let Some(StoreProblem::SetAside(aside)) = problem else {
            panic!("{problem:?}");
        };
        assert_eq!(fs::read(aside).unwrap(), vec![b'x'; 5_000]);
        assert!(store.known().unwrap().is_empty());
        drop(store);
        assert_eq!(Store::open(&path).1, None);
    }

    #[test]
    fn a_database_that_cannot_be_written_does_not_stop_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let blocked = folder.path().join("file");
        fs::write(&blocked, "").unwrap();
        let (store, problem) = Store::open(&blocked.join("library.db"));
        assert!(matches!(problem, Some(StoreProblem::Unavailable(_))));
        assert!(store.books().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_is_kept() {
        let bytes = b"/l/\xb0\xa1.cbz".to_vec();
        assert_eq!(path_bytes(&path_from(bytes.clone())), bytes);
    }
}
