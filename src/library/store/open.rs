//! Opening the database: checking it, updating it, and what to do when it is
//! damaged, lost or in use.

use super::copies::{self, copy_all, daily, moment_of, put_in_place, read_as_is};
use super::lock::Lock;
use super::schema::MIGRATIONS;
use super::{OpenError, Store, now, protect};
use crate::i18n::{t, t_with};
use crate::library::Moment;
use crate::wording;
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};

/// Why a database could not be opened as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreProblem {
    /// Written by a more recent Levoire. It is left alone, and what happens in
    /// this session is not saved.
    Newer,
    /// Damaged. It was set aside under this name, and the copy made then took
    /// its place.
    Restored {
        aside: PathBuf,
        copy: Option<Moment>,
    },
    /// Gone or empty, as after a power cut. The copy made then took its place.
    Replaced { copy: Option<Moment> },
    /// Damaged and without a good copy. It was set aside under this name and a
    /// new one was started.
    SetAside(PathBuf),
    /// It has to be repaired or updated, and another window uses it.
    Busy,
    /// It cannot be written, with the reason. What it holds is shown when it can
    /// still be read, but this session is not saved.
    Unavailable(String),
}

impl StoreProblem {
    /// What to tell the user, in the active language.
    pub fn message(&self) -> String {
        let when = |copy: &Option<Moment>| {
            copy.as_ref()
                .map_or_else(|| t("moment_unknown").to_string(), wording::moment)
        };
        match self {
            Self::Newer => t("library_newer").to_string(),
            Self::Restored { aside, copy } => t_with(
                "library_restored",
                &[
                    ("path", &aside.display().to_string()),
                    ("when", &when(copy)),
                ],
            ),
            Self::Replaced { copy } => t_with("library_replaced", &[("when", &when(copy))]),
            Self::SetAside(path) => t_with(
                "library_set_aside",
                &[("path", &path.display().to_string())],
            ),
            Self::Busy => t("library_busy").to_string(),
            Self::Unavailable(reason) => t_with("library_unavailable", &[("reason", reason)]),
        }
    }
}

impl Store {
    /// Opens the database, and always gives one that works: when the file
    /// cannot be used, the problem says what became of it.
    pub fn open(path: &Path) -> (Self, Option<StoreProblem>) {
        let lock = Lock::new(path);
        // The first window looks after the file. The next ones find it as that
        // one left it.
        let (mut store, problem) = match lock.alone(|| Self::first(path)) {
            Some(opened) => opened,
            None => Self::next(path),
        };
        if store.path.is_some() {
            store.lock = Some(lock);
        }
        (store, problem)
    }

    /// Opens the database with no other window around.
    fn first(path: &Path) -> (Self, Option<StoreProblem>) {
        // Copies without a database: it was lost, this is not a first start.
        let can_be_new = daily(path).is_ok_and(|copies| copies.is_empty());
        let (mut store, problem) = match Self::at(path, can_be_new) {
            Ok(store) => (store, None),
            Err(OpenError::Newer) => return (Self::in_memory(), Some(StoreProblem::Newer)),
            Err(OpenError::Damaged) => match Self::repair(path) {
                Ok((store, problem)) => (store, Some(problem)),
                Err(error) => return Self::unavailable(path, error),
            },
            Err(error) => return Self::unavailable(path, error),
        };
        // Those of a session that did not end well.
        if let Err(error) = store.remove_forgotten(None) {
            tracing::warn!("the forgotten books are still there: {error}");
        }
        if let Err(error) = store.copy_of_the_day() {
            tracing::warn!("the database was not copied: {error:?}");
        }
        (store, problem)
    }

    /// Opens the database that another window uses: it cannot be changed under
    /// it.
    fn next(path: &Path) -> (Self, Option<StoreProblem>) {
        match Self::check(path).and_then(|(db, version)| {
            if version < MIGRATIONS.len() {
                return Err(OpenError::Damaged);
            }
            Self::start(db, path)
        }) {
            Ok(store) => (store, None),
            Err(OpenError::Newer) => (Self::in_memory(), Some(StoreProblem::Newer)),
            Err(OpenError::Damaged) => (Self::as_it_is(path), Some(StoreProblem::Busy)),
            Err(error) => Self::unavailable(path, error),
        }
    }

    /// A full or read-only disk keeps nothing from being read, so the places
    /// still show.
    fn unavailable(path: &Path, error: OpenError) -> (Self, Option<StoreProblem>) {
        let reason = match error {
            OpenError::Other(reason) => reason,
            error => format!("{error:?}"),
        };
        (
            Self::as_it_is(path),
            Some(StoreProblem::Unavailable(reason)),
        )
    }

    /// What can be read of the database, in memory.
    fn as_it_is(path: &Path) -> Self {
        Self::read_only(path).unwrap_or_else(|error| {
            tracing::warn!("the database cannot be read either: {error:?}");
            Self::in_memory()
        })
    }

    fn read_only(path: &Path) -> Result<Self, OpenError> {
        let mut store = Self::over(Connection::open_in_memory()?);
        let read_only = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let copied = Connection::open_with_flags(path, read_only)
            .and_then(|file| copy_all(&file, &mut store.db));
        if copied.is_err() {
            // Reading the log of the last changes takes room on the disk. The
            // file alone is complete up to the last time Levoire was closed.
            copy_all(&read_as_is(path)?, &mut store.db)?;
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
        for copy in daily(path)?.into_iter().rev() {
            if copies::open_copy(&copy).is_err() {
                continue;
            }
            put_in_place(&copy, path)?;
            if let Ok(store) = Self::at(path, false) {
                let copy = moment_of(&copy);
                let problem = match aside {
                    Some(aside) => StoreProblem::Restored { aside, copy },
                    None => StoreProblem::Replaced { copy },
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

    /// Opens this file and brings it to this version. Only a new database can be
    /// empty.
    pub(super) fn at(path: &Path, can_be_new: bool) -> Result<Self, OpenError> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
            protect(folder);
        }
        let (db, version) = Self::check(path)?;
        if version == 0 && !can_be_new {
            return Err(OpenError::Damaged);
        }
        if version > 0 && version < MIGRATIONS.len() {
            let store = Self::over(db);
            store.copy_before_update(path)?;
            return Self::start(store.db, path);
        }
        Self::start(db, path)
    }

    /// Opens this file if it is a healthy database, with its version.
    fn check(path: &Path) -> Result<(Connection, usize), OpenError> {
        let store = Self::over(Connection::open(path)?);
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
        Ok((store.db, version))
    }

    fn start(db: Connection, path: &Path) -> Result<Self, OpenError> {
        // Before the log exists, which takes the same permissions.
        protect(path);
        let mut store = Self {
            path: Some(path.to_path_buf()),
            ..Self::over(db)
        };
        // With the write-ahead log, a power cut can lose the last seconds but
        // not damage the file, and saving a position does not wait for the
        // disk.
        store.db.pragma_update(None, "journal_mode", "WAL")?;
        store.db.pragma_update(None, "synchronous", "NORMAL")?;
        // What is forgotten is not left in the free parts of the file.
        store.db.pragma_update(None, "secure_delete", true)?;
        store.migrate(MIGRATIONS)?;
        Ok(store)
    }

    /// A database that is lost when the program ends.
    pub fn in_memory() -> Self {
        let db = Connection::open_in_memory().expect("SQLite opens a database in memory");
        let mut store = Self::over(db);
        store
            .migrate(MIGRATIONS)
            .expect("the migrations apply to an empty database");
        store
    }

    fn over(db: Connection) -> Self {
        Self {
            db,
            path: None,
            lock: None,
        }
    }

    pub(super) fn version(&self) -> rusqlite::Result<usize> {
        self.db
            .pragma_query_value(None, "user_version", |row| row.get(0))
    }

    /// Applies the migrations that this database does not have yet, all of
    /// them or none.
    pub(super) fn migrate(&mut self, migrations: &[&str]) -> rusqlite::Result<()> {
        self.db.pragma_update(None, "foreign_keys", true)?;
        let version = self.version()?;
        if version >= migrations.len() {
            return Ok(());
        }
        let change = self.db.transaction()?;
        for migration in &migrations[version..] {
            change.execute_batch(migration)?;
        }
        change.pragma_update(None, "user_version", migrations.len())?;
        change.commit()
    }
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
