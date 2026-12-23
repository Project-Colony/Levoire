//! The database: which books are known, where the reader is in each, the
//! bookmarks, and the choices made for a series.
//!
//! It holds nothing that comes from the book files alone except as a copy, so
//! the only thing that cannot be made again is what the reader did.

mod chosen;
mod codes;
mod copies;
mod lock;
mod open;
mod pages;
mod repeats;
mod schema;

pub use chosen::ChosenCover;
pub use copies::{CopyFacts, CopyProblem, look_at};
pub use open::StoreProblem;
pub use repeats::{Repeat, Repeats, Skipped};

use super::examine::Facts;
use super::scan::{Changes, Found, Known};
use super::{BookId, Bookmark, BookmarkId, Place, Progress, SeriesChoice};
use crate::archive::BookError;
use crate::i18n::t;
use crate::reader::Position;
use crate::wording;
use codes::{
    colour_from, direction_code, direction_from, fit_code, fit_from, mode_code, mode_from,
    path_bytes, path_from, problem_from,
};
use lock::Lock;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, Transaction, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct Store {
    db: Connection,
    /// `None` when what happens in this session is not saved.
    path: Option<PathBuf>,
    lock: Option<Lock>,
}

/// A row of `books`.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredBook {
    pub id: BookId,
    pub path: PathBuf,
    pub size: u64,
    pub fingerprint: u32,
    pub pages_key: Option<u64>,
    pub missing: bool,
    pub added: i64,
    /// `None` until the file has been examined.
    pub facts: Option<Result<Facts, BookError>>,
    /// The table of its pages is there.
    pub is_listed: bool,
    pub is_marked: bool,
    pub finished_on: Option<String>,
    pub is_shifted: bool,
    pub progress: Progress,
}

/// The book `?1` with its copies, which share what the reader did. The files are
/// the same, down to the pages.
const TWINS: &str = "id IN (
    SELECT twin.id FROM books AS one JOIN books AS twin
        ON twin.size = one.size AND twin.fingerprint = one.fingerprint
            AND twin.pages_key = one.pages_key
        WHERE one.id = ?1
    UNION SELECT ?1)";

impl Store {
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

    /// The books that have a place on the shelves. One whose file is gone keeps
    /// it when the reader did something with it. Otherwise its row waits for the
    /// file to come back.
    pub fn books(&self) -> rusqlite::Result<Vec<StoredBook>> {
        self.db
            .prepare_cached(&format!(
                "{SELECT_BOOK} WHERE forgotten = 0 AND path IS NOT NULL
                    AND (missing = 0 OR opened IS NOT NULL OR finished
                        OR EXISTS (SELECT 1 FROM bookmarks WHERE book = books.id))"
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

    /// The book at this place, whatever became of it.
    pub fn book_at(&self, path: &Path) -> rusqlite::Result<Option<StoredBook>> {
        self.db
            .prepare_cached(&format!("{SELECT_BOOK} WHERE path = ?1"))?
            .query_row([path_bytes(path)], stored_book)
            .optional()
    }

    /// Makes every book be examined again, after the covers were deleted.
    pub fn forget_facts(&self) -> rusqlite::Result<()> {
        self.db.execute("UPDATE books SET pages = NULL", [])?;
        Ok(())
    }

    /// Takes books off the shelves with their copies, or puts them back. A
    /// missing one also comes back when its file does.
    pub fn set_forgotten(&mut self, books: &[BookId], forgotten: bool) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        for id in books {
            change
                .prepare_cached(&format!("UPDATE books SET forgotten = ?2 WHERE {TWINS}"))?
                .execute(params![id.0, forgotten])?;
        }
        change.commit()
    }

    /// Deletes for good the books that were forgotten and whose file is gone,
    /// with their bookmarks: these ones with their copies, or all of them. Gives
    /// the size and the fingerprint of the files that no book has any more.
    pub fn remove_forgotten(&self, books: Option<&[BookId]>) -> rusqlite::Result<Vec<(u64, u32)>> {
        const GONE: &str = "forgotten AND missing";
        const FILE: &str = "RETURNING size, fingerprint";
        let read = |row: &Row| Ok((row.get(0)?, row.get(1)?));
        let mut files: Vec<(u64, u32)> = Vec::new();
        match books {
            None => {
                let mut delete = self
                    .db
                    .prepare(&format!("DELETE FROM books WHERE {GONE} {FILE}"))?;
                for file in delete.query_map([], read)? {
                    files.push(file?);
                }
            }
            Some(books) => {
                let mut delete = self.db.prepare(&format!(
                    "DELETE FROM books WHERE {GONE} AND {TWINS} {FILE}"
                ))?;
                for id in books {
                    for file in delete.query_map([id.0], read)? {
                        files.push(file?);
                    }
                }
            }
        }
        let mut used = self
            .db
            .prepare("SELECT 1 FROM books WHERE size = ?1 AND fingerprint = ?2")?;
        let mut unused = Vec::new();
        for (size, fingerprint) in files {
            if !used.exists(params![size, fingerprint])? {
                unused.push((size, fingerprint));
            }
        }
        Ok(unused)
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
    /// read, even after a session with the clock ahead. A place whose page is
    /// not in the file now can be saved again as it was, and keeps its name.
    /// `is_read` once the end was reached, wherever the reader is now.
    pub fn save_place(
        &self,
        id: BookId,
        place: Place,
        share: f64,
        is_read: bool,
    ) -> rusqlite::Result<()> {
        let now = now();
        let last: i64 = self
            .db
            .prepare_cached(&format!(
                "SELECT coalesce(max(opened), 0) FROM books WHERE NOT ({TWINS})"
            ))?
            .query_row([id.0], |row| row.get(0))?;
        self.db
            .prepare_cached(&format!(
                "UPDATE books SET page = ?2, offset = ?3, page_checksum = ?4, page_size = ?5,
                    page_name = CASE WHEN page = ?2 AND page_checksum IS ?4 AND page_size IS ?5
                        THEN page_name END,
                    progress = ?6, opened = ?7, put_back = 0, moved_from = NULL,
                    finished_at = coalesce(finished_at, CASE WHEN ?9 THEN ?8 END),
                    finished = finished OR ?9 WHERE {TWINS}"
            ))?
            .execute(params![
                id.0,
                place.position.page,
                place.position.offset,
                place.checksum,
                place.size,
                share,
                now.max(last + 1),
                now,
                is_read
            ])?;
        Ok(())
    }

    /// Replaces all that is known of the reading of these books: marking them
    /// as read or not, or undoing that.
    pub fn set_progress(&mut self, books: &[(BookId, Progress)]) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        for (id, progress) in books {
            change
                .prepare_cached(&format!(
                    "UPDATE books SET page = ?2, offset = ?3, page_checksum = ?4, page_size = ?5,
                        page_name = CASE WHEN page = ?2 THEN page_name END,
                        progress = ?6, finished = ?7, opened = ?8, put_back = ?9,
                        finished_at = ?10, moved_from = ?11 WHERE {TWINS}"
                ))?
                .execute(params![
                    id.0,
                    progress.place.position.page,
                    progress.place.position.offset,
                    progress.place.checksum,
                    progress.place.size,
                    progress.share,
                    progress.finished,
                    progress.opened,
                    progress.put_back,
                    progress.finished_at,
                    progress.moved_from
                ])?;
        }
        change.commit()
    }

    /// Whether the first two pages of a book are side by side.
    pub fn set_shifted(&self, id: BookId, shifted: bool) -> rusqlite::Result<()> {
        self.db
            .prepare_cached(&format!("UPDATE books SET shifted = ?2 WHERE {TWINS}"))?
            .execute(params![id.0, shifted])?;
        Ok(())
    }

    /// Those of its copies too.
    pub fn bookmarks(&self, book: BookId) -> rusqlite::Result<Vec<Bookmark>> {
        self.db
            .prepare_cached(&format!(
                "SELECT id, page, offset, page_checksum, page_size, note, created FROM bookmarks
                    WHERE book IN (SELECT id FROM books WHERE {TWINS})
                    ORDER BY page, offset, id"
            ))?
            .query_map([book.0], |row| {
                Ok(Bookmark {
                    id: BookmarkId(row.get(0)?),
                    place: place(row, 1)?,
                    note: row.get(5)?,
                    created: row.get(6)?,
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
            "INSERT INTO bookmarks (book, page, offset, page_checksum, page_size, note, created)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                book.0,
                place.position.page,
                place.position.offset,
                place.checksum,
                place.size,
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

    /// What the user chose for each series.
    pub fn choices(&self) -> rusqlite::Result<HashMap<PathBuf, SeriesChoice>> {
        self.db
            .prepare_cached(
                "SELECT folder, mode, direction, fit, strip_zoom, pairs, margins FROM series",
            )?
            .query_map([], |row| {
                let choice = SeriesChoice {
                    mode: row.get::<_, Option<String>>(1)?.and_then(mode_from),
                    direction: row.get::<_, Option<String>>(2)?.and_then(direction_from),
                    fit: row.get::<_, Option<String>>(3)?.and_then(fit_from),
                    strip_zoom: row.get(4)?,
                    pairs: row.get(5)?,
                    margins: row.get(6)?,
                };
                Ok((path_from(row.get(0)?), choice))
            })?
            .collect()
    }

    pub fn set_choice(&self, folder: &Path, choice: SeriesChoice) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO series (folder, mode, direction, fit, strip_zoom, pairs, margins)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                path_bytes(folder),
                choice.mode.map(mode_code),
                choice.direction.map(direction_code),
                choice.fit.map(fit_code),
                choice.strip_zoom,
                choice.pairs,
                choice.margins
            ],
        )?;
        Ok(())
    }
}

/// What is kept for a series, with its columns besides the folder.
const OF_A_SERIES: [(&str, &str); 3] = [
    ("series", "mode, direction, fit, strip_zoom, pairs, margins"),
    ("covers", "picture, colour"),
    ("repeats", "checksum, size, skipped, picture"),
];

/// The choices made for a series follow its books to another folder, unless
/// that one has its own. A lone book has choices of its own, under its path.
fn follow_series(change: &Transaction, from: &Path, to: &Path) -> rusqlite::Result<()> {
    let folders = (from.parent(), to.parent());
    let steps = [
        (Some(from), Some(to)),
        (Some(from), folders.1),
        (folders.0, folders.1),
    ];
    for step in steps {
        let (Some(from), Some(to)) = step else {
            continue;
        };
        for (table, columns) in OF_A_SERIES {
            change
                .prepare_cached(&format!(
                    "INSERT OR IGNORE INTO {table} (folder, {columns})
                        SELECT ?2, {columns} FROM {table} WHERE folder = ?1"
                ))?
                .execute(params![path_bytes(from), path_bytes(to)])?;
        }
    }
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
    follow_twin(db, BookId(db.last_insert_rowid()))
}

/// A book that was never opened gets what the reader did with a copy of it.
fn follow_twin(db: &Connection, id: BookId) -> rusqlite::Result<()> {
    const SHARED: &str = "page, offset, page_checksum, page_size, page_name, progress,
        finished, opened, put_back, finished_at, moved_from, shifted";
    db.prepare_cached(&format!(
        "UPDATE books SET ({SHARED}) = (
                SELECT {SHARED} FROM books
                    WHERE id <> ?1 AND forgotten = 0 AND (opened IS NOT NULL OR finished) AND {TWINS}
                    ORDER BY opened DESC LIMIT 1)
            WHERE id = ?1 AND opened IS NULL AND NOT finished AND EXISTS (
                SELECT 1 FROM books
                    WHERE id <> ?1 AND forgotten = 0 AND (opened IS NOT NULL OR finished) AND {TWINS})"
    ))?
    .execute([id.0])?;
    Ok(())
}

const SELECT_BOOK: &str = "SELECT id, path, size, fingerprint, missing, added,
    pages, problem, title, number, volume, cover, colour,
    page, offset, page_checksum, page_size, progress, finished, opened, put_back,
    finished_at, moved_from, pages_key,
    EXISTS (SELECT 1 FROM pages WHERE book = books.id),
    EXISTS (SELECT 1 FROM bookmarks WHERE book = books.id),
    date(finished_at / 1000, 'unixepoch', 'localtime'), is_partial, shifted FROM books";

fn stored_book(row: &Row) -> rusqlite::Result<StoredBook> {
    let facts = match (row.get(6)?, row.get::<_, Option<String>>(7)?) {
        (None, _) => None,
        (Some(_), Some(problem)) => Some(Err(problem_from(&problem))),
        (Some(pages), None) => Some(Ok(Facts {
            pages,
            title: row.get(8)?,
            number: row.get(9)?,
            volume: row.get(10)?,
            is_partial: row.get(27)?,
            cover: row.get(11)?,
            colour: row.get::<_, Option<u32>>(12)?.map(colour_from),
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
        pages_key: row.get(23)?,
        is_listed: row.get(24)?,
        is_marked: row.get(25)?,
        finished_on: row.get(26)?,
        is_shifted: row.get(28)?,
        progress: Progress {
            place: place(row, 13)?,
            share: row.get(17)?,
            finished: row.get(18)?,
            opened: row.get(19)?,
            put_back: row.get(20)?,
            finished_at: row.get(21)?,
            moved_from: row.get(22)?,
        },
    })
}

/// Reads a place from four columns: page, offset, checksum and size.
fn place(row: &Row, first: usize) -> rusqlite::Result<Place> {
    Ok(Place {
        position: Position {
            page: row.get(first)?,
            offset: row.get(first + 1)?,
        },
        checksum: row.get(first + 2)?,
        size: row.get(first + 3)?,
    })
}

/// Milliseconds since 1970.
fn now() -> i64 {
    let age = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    i64::try_from(age.as_millis()).unwrap_or(i64::MAX)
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

/// What someone reads is their own business. A folder that lets nobody write is
/// left so.
#[cfg(unix)]
fn protect(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let protected = std::fs::metadata(path).and_then(|file| {
        let mode = file.permissions().mode();
        if mode & 0o077 == 0 {
            return Ok(());
        }
        std::fs::set_permissions(path, PermissionsExt::from_mode(mode & 0o700))
    });
    if let Err(error) = protected {
        tracing::warn!("{} stays readable by others: {error}", path.display());
    }
}

/// The folder of the user is already closed to the others there.
#[cfg(not(unix))]
fn protect(_path: &Path) {}

#[cfg(test)]
mod tests;
