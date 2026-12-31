//! The copies of the database: those made each day, the ones the user saves,
//! and what a copy holds before it takes the place of the library.

use super::codes::path_from;
use super::schema::MIGRATIONS;
use super::{OpenError, Store};
use crate::i18n::{t, t_with};
use crate::library::Moment;
use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How many daily copies of the database are kept.
pub const DAILY: usize = 7;
/// And how many of those made before a copy was restored.
const BEFORE_RESTORE: usize = 3;
/// The start of the name of a daily copy. The day follows.
const DAILY_NAME: &str = "library-";
const BEFORE_RESTORE_NAME: &str = "before-restore-";
const BEFORE_UPDATE_NAME: &str = "before-update-of-version-";

/// What a copy holds, to choose one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyFacts {
    pub path: PathBuf,
    pub made: Option<Moment>,
    pub books: usize,
    pub series: usize,
    /// How many of these books were opened or read.
    pub read: usize,
}

/// Why a copy cannot be saved or restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyProblem {
    /// Not a copy of a library, or a damaged one.
    NotACopy,
    /// Made by a more recent Levoire.
    Newer,
    /// Another window uses the library.
    OtherWindow,
    /// The library itself cannot be written in this session.
    NoLibrary,
    /// With the reason in the active language.
    Failed(String),
}

impl CopyProblem {
    /// What to tell the user, in the active language.
    pub fn message(&self) -> String {
        match self {
            Self::NotACopy => t("copy_not_one").to_string(),
            Self::Newer => t("copy_newer").to_string(),
            Self::OtherWindow => t("copy_other_window").to_string(),
            Self::NoLibrary => t("copy_no_library").to_string(),
            Self::Failed(reason) => t_with("copy_failed", &[("reason", reason)]),
        }
    }
}

impl From<OpenError> for CopyProblem {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::Newer => Self::Newer,
            OpenError::Damaged => Self::NotACopy,
            OpenError::Other(reason) => Self::Failed(reason),
        }
    }
}

impl From<rusqlite::Error> for CopyProblem {
    fn from(error: rusqlite::Error) -> Self {
        OpenError::from(error).into()
    }
}

impl From<io::Error> for CopyProblem {
    fn from(error: io::Error) -> Self {
        OpenError::from(error).into()
    }
}

impl Store {
    /// Copies the database once a day, when it is opened or closed. A library
    /// without a book is not worth it: that copy would be the one of a first day.
    pub fn copy_of_the_day(&self) -> Result<(), CopyProblem> {
        let Some(database) = self.path.as_deref() else {
            return Ok(());
        };
        let has_books = "SELECT EXISTS (SELECT 1 FROM books)";
        if !self.db.query_row(has_books, [], |row| row.get(0))? {
            return Ok(());
        }
        let today = Moment::now().ok_or_else(|| OpenError::Other("no date".into()))?;
        let copy = folder(database).join(format!("{DAILY_NAME}{}.db", today.day));
        if copy.exists() {
            return Ok(());
        }
        self.copy_to(&copy)?;
        Ok(remove_old(&daily(database)?, DAILY)?)
    }

    pub(super) fn copy_before_update(&self, database: &Path) -> Result<(), OpenError> {
        let version = self.version()?;
        self.copy_to(&folder(database).join(format!("{BEFORE_UPDATE_NAME}{version}.db")))
    }

    /// Writes under another name first, so that a copy is never half made, and
    /// reads it again before it counts as one.
    pub(super) fn copy_to(&self, copy: &Path) -> Result<(), OpenError> {
        if let Some(folder) = copy.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut name = copy.file_name().unwrap_or_default().to_os_string();
        name.push(".tmp");
        let temporary = copy.with_file_name(name);
        let made = self.write_copy(&temporary);
        if made.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        made?;
        Ok(fs::rename(&temporary, copy)?)
    }

    fn write_copy(&self, temporary: &Path) -> Result<(), OpenError> {
        if temporary.exists() {
            fs::remove_file(temporary)?;
        }
        let name = temporary
            .to_str()
            .ok_or_else(|| OpenError::Other(t("reason_name").into()))?;
        self.db.execute("VACUUM INTO ?1", [name])?;
        super::protect(temporary);
        sync(temporary)?;
        open_copy(temporary).map(drop)
    }

    /// Saves a copy where the user wants.
    pub fn save_copy(&self, copy: &Path) -> Result<(), CopyProblem> {
        let database = self.path.as_deref().ok_or(CopyProblem::NoLibrary)?;
        if is_same_file(copy, database) {
            return Err(CopyProblem::Failed(t("copy_onto_library").into()));
        }
        Ok(self.copy_to(copy)?)
    }

    /// The copies that Levoire made by itself, the most recent first.
    pub fn list_copies(&self) -> Vec<CopyFacts> {
        let Some(database) = &self.path else {
            return Vec::new();
        };
        let mut copies: Vec<_> = made_here(database)
            .into_iter()
            .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
            .collect();
        copies.sort_by(|left, right| right.cmp(left));
        copies
            .iter()
            .filter_map(|(_, path)| look_at(path).ok())
            .collect()
    }

    /// When Levoire made its last copy, whatever the reason was.
    pub fn last_copy(&self) -> Option<Moment> {
        let made = |path: &PathBuf| fs::metadata(path).ok()?.modified().ok();
        let copies = made_here(self.path.as_deref()?);
        copies.iter().filter_map(made).max().and_then(Moment::new)
    }

    /// Puts a copy in the place of the library, which is itself copied first.
    pub fn restore(&mut self, copy: &Path) -> Result<(), CopyProblem> {
        let database = self.path.clone().ok_or(CopyProblem::NoLibrary)?;
        // Its last changes are in another file, and would be lost.
        if is_same_file(copy, &database) {
            return Err(CopyProblem::Failed(t("copy_onto_library").into()));
        }
        // Brought to this version apart: the library changes at once, or not at
        // all.
        let mut restored = Self::in_memory();
        copy_all(&open_copy(copy)?, &mut restored.db)?;
        restored.migrate(MIGRATIONS)?;
        // Everything has to be readable, or the shelves would stay empty.
        let is_readable =
            restored.known().is_ok() && restored.books().is_ok() && restored.choices().is_ok();
        if !is_readable {
            return Err(CopyProblem::NotACopy);
        }

        let lock = self.lock.take().ok_or(CopyProblem::NoLibrary)?;
        let done = lock.alone(|| self.replace(&restored, &database));
        self.lock = Some(lock);
        Ok(done.ok_or(CopyProblem::OtherWindow)??)
    }

    fn replace(&mut self, restored: &Self, database: &Path) -> Result<(), OpenError> {
        let day = Moment::now().map(|now| now.day).unwrap_or_default();
        let name = format!("{BEFORE_RESTORE_NAME}{day}-{}.db", super::now());
        self.copy_to(&folder(database).join(name))?;
        remove_old(&named(database, &[BEFORE_RESTORE_NAME])?, BEFORE_RESTORE)?;
        self.db.flush_prepared_statement_cache();
        Ok(copy_all(&restored.db, &mut self.db)?)
    }
}

fn is_same_file(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).ok();
    real(one).is_some_and(|one| real(other) == Some(one))
}

/// What a copy holds. Its file is only read.
pub fn look_at(path: &Path) -> Result<CopyFacts, CopyProblem> {
    let copy = open_copy(path)?;
    // These columns are in every version.
    let (books, read) = copy.query_row(
        "SELECT count(*), count(CASE WHEN opened IS NOT NULL OR finished THEN 1 END)
            FROM books WHERE path IS NOT NULL AND NOT forgotten",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let folders: HashSet<PathBuf> = copy
        .prepare("SELECT path FROM books WHERE path IS NOT NULL AND NOT forgotten")?
        .query_map([], |row| Ok(path_from(row.get(0)?)))?
        .filter_map(|path| Some(path.ok()?.parent()?.to_path_buf()))
        .collect();
    Ok(CopyFacts {
        path: path.to_path_buf(),
        made: moment_of(path),
        books,
        series: folders.len(),
        read,
    })
}

/// Opens a copy without writing anything next to it, and checks that it is one.
/// It can come from anywhere, so it can have no program of its own in it.
pub(super) fn open_copy(path: &Path) -> Result<Connection, OpenError> {
    let copy = read_as_is(path)?;
    let check: String = copy.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    let version: usize = copy.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let programs: usize = copy.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type IN ('trigger', 'view')",
        [],
        |row| row.get(0),
    )?;
    if version > MIGRATIONS.len() {
        return Err(OpenError::Newer);
    }
    if check != "ok" || version == 0 || programs > 0 {
        return Err(OpenError::Damaged);
    }
    Ok(copy)
}

/// Reads a database file alone, without the log of its last changes.
pub(super) fn read_as_is(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        format!("file:{}?immutable=1", uri_path(path)),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI,
    )
}

/// A path as SQLite reads it in a URI.
fn uri_path(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    path.replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23")
}

pub(super) fn copy_all(from: &Connection, to: &mut Connection) -> rusqlite::Result<()> {
    Backup::new(from, to)?.run_to_completion(1_000, Duration::ZERO, None)
}

pub(super) fn folder(database: &Path) -> PathBuf {
    database.with_file_name("backups")
}

pub(super) fn moment_of(copy: &Path) -> Option<Moment> {
    Moment::new(fs::metadata(copy).ok()?.modified().ok()?)
}

fn day_of(copy: &Path) -> String {
    let name = copy.file_stem().unwrap_or_default().to_string_lossy();
    name.trim_start_matches(DAILY_NAME).to_string()
}

/// The copies whose name starts in one of these ways, in the order of their
/// names.
fn named(database: &Path, starts: &[&str]) -> io::Result<Vec<PathBuf>> {
    let folder = match fs::read_dir(folder(database)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        folder => folder?,
    };
    let mut copies: Vec<PathBuf> = folder
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.ends_with(".db") && starts.iter().any(|start| name.starts_with(start))
        })
        .collect();
    copies.sort();
    Ok(copies)
}

/// All the copies that Levoire made by itself.
fn made_here(database: &Path) -> Vec<PathBuf> {
    let starts = [DAILY_NAME, BEFORE_RESTORE_NAME, BEFORE_UPDATE_NAME];
    named(database, &starts).unwrap_or_default()
}

/// The daily copies, the oldest first. One dated after today was made with the
/// clock ahead: nobody knows how old it is, so it counts as older than the
/// others.
pub(super) fn daily(database: &Path) -> io::Result<Vec<PathBuf>> {
    let mut copies = named(database, &[DAILY_NAME])?;
    let today = Moment::now().map_or_else(|| "9999".to_string(), |now| now.day);
    copies.sort_by_cached_key(|copy| (day_of(copy) <= today, copy.clone()));
    Ok(copies)
}

fn remove_old(copies: &[PathBuf], kept: usize) -> Result<(), OpenError> {
    for old in &copies[..copies.len().saturating_sub(kept)] {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// Copies a daily copy to the place of the database. The disk has it before it
/// takes the name, or a power cut could leave an empty file.
pub(super) fn put_in_place(copy: &Path, database: &Path) -> io::Result<()> {
    let temporary = database.with_extension("tmp");
    fs::copy(copy, &temporary)?;
    sync(&temporary)?;
    fs::rename(&temporary, database)
}

/// Waits until the disk has all of a file. Windows wants the right to write it.
fn sync(path: &Path) -> io::Result<()> {
    fs::File::options().write(true).open(path)?.sync_all()
}
