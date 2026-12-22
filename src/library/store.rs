//! The database: which books are known, where the reader is in each, the
//! bookmarks, and the choices made for a series.
//!
//! It holds nothing that comes from the book files alone except as a copy, so
//! the only thing that cannot be made again is what the reader did.

use super::examine::Facts;
use super::scan::{Changes, Found, Known};
use super::{BookId, Bookmark, BookmarkId, Progress, SeriesChoice};
use crate::archive::BookError;
use crate::i18n::{t, t_with};
use crate::reader::{Direction, Mode, Position};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, Transaction, params};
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
        missing INTEGER NOT NULL DEFAULT 0,
        added INTEGER NOT NULL,

        -- Read from the file. NULL in `pages` means: not read yet.
        pages INTEGER,
        problem TEXT,
        title TEXT,
        number TEXT,
        volume TEXT,
        colour INTEGER,

        -- What the reader did.
        page INTEGER NOT NULL DEFAULT 0,
        offset REAL NOT NULL DEFAULT 0,
        progress REAL NOT NULL DEFAULT 0,
        finished INTEGER NOT NULL DEFAULT 0,
        opened INTEGER
    );
    CREATE INDEX books_by_contents ON books (size, fingerprint);

    CREATE TABLE bookmarks (
        id INTEGER PRIMARY KEY,
        book INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        page INTEGER NOT NULL,
        offset REAL NOT NULL,
        note TEXT NOT NULL,
        created INTEGER NOT NULL
    );
    CREATE INDEX bookmarks_by_book ON bookmarks (book);

    CREATE TABLE series (
        folder BLOB PRIMARY KEY,
        mode TEXT,
        direction TEXT
    );
"];

/// Why a database could not be opened as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreProblem {
    /// Written by a more recent Levoire. It is left alone, and what happens in
    /// this session is not saved.
    Newer,
    /// Damaged. It was set aside under this name and a new one was started.
    SetAside(PathBuf),
    /// It cannot be opened, with the reason. This session is not saved.
    Unavailable(String),
}

impl StoreProblem {
    /// What to tell the user, in the active language.
    pub fn message(&self) -> String {
        match self {
            Self::Newer => t("library_newer").to_string(),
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
    pub added: i64,
    /// `None` until the file has been examined.
    pub facts: Option<Result<Facts, BookError>>,
    pub progress: Progress,
}

impl Store {
    /// Opens the database, and always gives one that works: when the file
    /// cannot be used, the problem says what became of it.
    pub fn open(path: &Path) -> (Self, Option<StoreProblem>) {
        match Self::at(path) {
            Ok(store) => (store, None),
            Err(OpenError::Newer) => (Self::in_memory(), Some(StoreProblem::Newer)),
            Err(OpenError::Damaged) => match set_aside(path) {
                Ok(aside) => match Self::at(path) {
                    Ok(store) => (store, Some(StoreProblem::SetAside(aside))),
                    Err(error) => Self::unavailable(error),
                },
                Err(error) => Self::unavailable(OpenError::Other(error.to_string())),
            },
            Err(error) => Self::unavailable(error),
        }
    }

    fn unavailable(error: OpenError) -> (Self, Option<StoreProblem>) {
        let reason = match error {
            OpenError::Other(reason) => reason,
            error => format!("{error:?}"),
        };
        (Self::in_memory(), Some(StoreProblem::Unavailable(reason)))
    }

    /// A database that is lost when the program ends.
    pub fn in_memory() -> Self {
        let db = Connection::open_in_memory().expect("SQLite opens a database in memory");
        Self::prepare(db).expect("the migrations apply to an empty database")
    }

    fn at(path: &Path) -> Result<Self, OpenError> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|error| OpenError::Other(error.to_string()))?;
        }
        Self::prepare(Connection::open(path)?)
    }

    fn prepare(mut db: Connection) -> Result<Self, OpenError> {
        // With the write-ahead log, a power cut can lose the last seconds but
        // not damage the file, and saving a position does not wait for the
        // disk.
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", true)?;

        let change = db.transaction()?;
        let version: usize = change.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let Some(missing) = MIGRATIONS.get(version..) else {
            return Err(OpenError::Newer);
        };
        for migration in missing {
            change.execute_batch(migration)?;
        }
        change.pragma_update(None, "user_version", MIGRATIONS.len())?;
        change.commit()?;
        Ok(Self { db })
    }

    // The library.

    /// Every book ever seen, to compare with the disk.
    pub fn known(&self) -> rusqlite::Result<Vec<Known>> {
        self.db
            .prepare_cached("SELECT id, path, size, modified, fingerprint, missing FROM books")?
            .query_map([], |row| {
                Ok(Known {
                    id: BookId(row.get(0)?),
                    path: row.get::<_, Option<Vec<u8>>>(1)?.map(path_from),
                    size: row.get(2)?,
                    modified: row.get(3)?,
                    fingerprint: row.get(4)?,
                    missing: row.get(5)?,
                })
            })?
            .collect()
    }

    /// The books that are where they were last seen.
    pub fn books(&self) -> rusqlite::Result<Vec<StoredBook>> {
        self.db
            .prepare_cached(&format!(
                "{SELECT_BOOK} WHERE missing = 0 AND path IS NOT NULL"
            ))?
            .query_map([], stored_book)?
            .collect()
    }

    pub fn book(&self, id: BookId) -> rusqlite::Result<Option<StoredBook>> {
        self.db
            .prepare_cached(&format!("{SELECT_BOOK} WHERE id = ?1 AND path IS NOT NULL"))?
            .query_row([id.0], stored_book)
            .optional()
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
                        missing = 0 WHERE id = ?1",
                )?
                .execute(params![
                    update.id.0,
                    path_bytes(&found.path),
                    found.size,
                    found.modified,
                    found.fingerprint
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
                    colour = ?8 WHERE id = ?1 AND fingerprint = ?2",
            )?
            .execute(params![
                id.0,
                fingerprint,
                facts.map_or(0, |facts| facts.pages),
                problem,
                facts.and_then(|facts| facts.title.as_deref()),
                facts.and_then(|facts| facts.number.as_deref()),
                facts.and_then(|facts| facts.volume.as_deref()),
                colour,
            ])?;
        Ok(())
    }

    /// Makes every book be examined again, after the covers were deleted.
    pub fn forget_facts(&self) -> rusqlite::Result<()> {
        self.db.execute("UPDATE books SET pages = NULL", [])?;
        Ok(())
    }

    // What the reader did.

    /// Saves the place in a book that is being read.
    pub fn save_place(
        &self,
        id: BookId,
        position: Position,
        progress: f64,
    ) -> rusqlite::Result<()> {
        self.db
            .prepare_cached(
                "UPDATE books SET page = ?2, offset = ?3, progress = ?4, opened = ?5,
                    finished = finished OR ?4 >= 1 WHERE id = ?1",
            )?
            .execute(params![
                id.0,
                position.page,
                position.offset,
                progress,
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
                    "UPDATE books SET page = ?2, offset = ?3, progress = ?4, finished = ?5,
                        opened = ?6 WHERE id = ?1",
                )?
                .execute(params![
                    id.0,
                    progress.position.page,
                    progress.position.offset,
                    progress.share,
                    progress.finished,
                    progress.opened
                ])?;
        }
        change.commit()
    }

    pub fn bookmarks(&self, book: BookId) -> rusqlite::Result<Vec<Bookmark>> {
        self.db
            .prepare_cached(
                "SELECT id, page, offset, note, created FROM bookmarks WHERE book = ?1
                    ORDER BY page, offset, id",
            )?
            .query_map([book.0], |row| {
                Ok(Bookmark {
                    id: BookmarkId(row.get(0)?),
                    position: position(row, 1, 2)?,
                    note: row.get(3)?,
                    created: row.get(4)?,
                })
            })?
            .collect()
    }

    pub fn add_bookmark(
        &self,
        book: BookId,
        position: Position,
        note: &str,
    ) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT INTO bookmarks (book, page, offset, note, created) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![book.0, position.page, position.offset, note, now()],
        )?;
        Ok(())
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
            .prepare_cached("SELECT mode, direction FROM series WHERE folder = ?1")?
            .query_row([path_bytes(folder)], |row| {
                Ok(SeriesChoice {
                    mode: row.get::<_, Option<String>>(0)?.and_then(mode_from),
                    direction: row.get::<_, Option<String>>(1)?.and_then(direction_from),
                })
            })
            .optional()?;
        Ok(choice.unwrap_or_default())
    }

    pub fn set_choice(&self, folder: &Path, choice: SeriesChoice) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT INTO series (folder, mode, direction) VALUES (?1, ?2, ?3)
                ON CONFLICT (folder) DO UPDATE SET mode = ?2, direction = ?3",
            params![
                path_bytes(folder),
                choice.mode.map(mode_code),
                choice.direction.map(direction_code)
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
            "INSERT OR IGNORE INTO series (folder, mode, direction)
                SELECT ?2, mode, direction FROM series WHERE folder = ?1",
        )?
        .execute(params![path_bytes(from), path_bytes(to)])?;
    Ok(())
}

fn insert(db: &Connection, found: &Found) -> rusqlite::Result<()> {
    db.prepare_cached(
        "INSERT INTO books (path, size, modified, fingerprint, added) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        path_bytes(&found.path),
        found.size,
        found.modified,
        found.fingerprint,
        now()
    ])?;
    Ok(())
}

const SELECT_BOOK: &str = "SELECT id, path, size, fingerprint, added, pages, problem, title,
    number, volume, colour, page, offset, progress, finished, opened FROM books";

fn stored_book(row: &Row) -> rusqlite::Result<StoredBook> {
    let facts = match (row.get(5)?, row.get::<_, Option<String>>(6)?) {
        (None, _) => None,
        (Some(_), Some(problem)) => Some(Err(problem_from(&problem))),
        (Some(pages), None) => Some(Ok(Facts {
            pages,
            title: row.get(7)?,
            number: row.get(8)?,
            volume: row.get(9)?,
            colour: row.get::<_, Option<u32>>(10)?.map(|colour| {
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
        added: row.get(4)?,
        facts,
        progress: Progress {
            position: position(row, 11, 12)?,
            share: row.get(13)?,
            finished: row.get(14)?,
            opened: row.get(15)?,
        },
    })
}

fn position(row: &Row, page: usize, offset: usize) -> rusqlite::Result<Position> {
    Ok(Position {
        page: row.get(page)?,
        offset: row.get(offset)?,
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

/// Only for the errors that stay as long as the file does not change. The
/// others are never saved.
fn problem_code(error: &BookError) -> &'static str {
    match error {
        BookError::TooLarge => "too large",
        BookError::NoPages => "no pages",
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
            _ => Self::Other(error.to_string()),
        }
    }
}

/// Renames a damaged database instead of deleting it: someone could still save
/// the positions it holds.
fn set_aside(path: &Path) -> std::io::Result<PathBuf> {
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
    Ok(aside)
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

    fn at(page: usize, offset: f64) -> Position {
        Position { page, offset }
    }

    fn facts() -> Facts {
        Facts {
            pages: 20,
            title: Some("Le départ".into()),
            number: Some("4.5".into()),
            volume: None,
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
            .map(|book| (book.path, book.progress.position.page))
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
            direction: None,
        };
        let manga = SeriesChoice {
            mode: Some(Mode::Page),
            direction: Some(Direction::RightToLeft),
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
        assert_eq!(store.book(id).unwrap().unwrap().facts, None);

        store.set_facts(id, 77, &Ok(facts())).unwrap();
        assert_eq!(store.book(id).unwrap().unwrap().facts, None, "an old file");
        store.set_facts(id, 0, &Ok(facts())).unwrap();
        assert_eq!(store.book(id).unwrap().unwrap().facts, Some(Ok(facts())));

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
        let book = store.book(id).unwrap().unwrap();
        assert_eq!((book.facts, book.fingerprint), (None, 5));
        assert_eq!(book.progress.position, at(3, 0.0));

        for problem in [BookError::Damaged, BookError::TooLarge, BookError::NoPages] {
            store.set_facts(id, 5, &Err(problem.clone())).unwrap();
            let book = store.book(id).unwrap().unwrap();
            assert_eq!(book.facts, Some(Err(problem)));
        }
    }

    #[test]
    fn a_finished_book_stays_finished_when_it_is_read_again() {
        let (mut store, ids) = with_books(&["/l/1.cbz"]);
        store.save_place(ids[0], at(9, 0.25), 1.0).unwrap();
        store.save_place(ids[0], at(1, 0.0), 0.2).unwrap();

        let read = store.book(ids[0]).unwrap().unwrap().progress;
        assert!(read.finished && read.opened.is_some());
        assert_eq!((read.position, read.share), (at(1, 0.0), 0.2));

        store
            .set_progress(&[(ids[0], Progress::default())])
            .unwrap();
        let unread = store.book(ids[0]).unwrap().unwrap().progress;
        assert_eq!(unread, Progress::default());
        store.set_progress(&[(ids[0], read)]).unwrap();
        assert_eq!(store.book(ids[0]).unwrap().unwrap().progress, read);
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
            .map(|mark| (mark.position.page, mark.note.as_str()))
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
    fn a_damaged_database_is_set_aside() {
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
