//! Several windows can use one library, but not while one of them repairs,
//! updates or replaces it.

use std::fs::{self, File, TryLockError};
use std::path::Path;

/// Held for as long as the library is open. The system releases it even when
/// the program crashes.
pub struct Lock {
    /// `None` when the disk has no locks, as some network ones. Then nothing
    /// protects two windows from one another, as in version 0.1.0.
    file: Option<File>,
}

impl Lock {
    /// Next to the database, and shared with the other windows from now on.
    pub fn new(database: &Path) -> Self {
        let path = database.with_file_name("library.lock");
        let opened = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| {
                File::options()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(&path)
            });
        let file = opened
            .inspect_err(|error| tracing::warn!("no lock for the library: {error}"))
            .ok();
        let lock = Self { file };
        lock.share();
        lock
    }

    fn share(&self) {
        // It waits for a window that starts, which is a matter of moments.
        if let Some(file) = &self.file
            && let Err(error) = file.lock_shared()
        {
            tracing::warn!("the library is not locked: {error}");
        }
    }

    /// Does something that no other window can be there for. `None` when there
    /// is one.
    pub fn alone<T>(&self, act: impl FnOnce() -> T) -> Option<T> {
        let Some(file) = &self.file else {
            return Some(act());
        };
        // What a second lock on one file does depends on the system.
        let _ = file.unlock();
        let is_alone = match file.try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(error)) => {
                tracing::warn!("the library cannot be locked: {error}");
                true
            }
        };
        let done = is_alone.then(act);
        let _ = file.unlock();
        self.share();
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_window_can_be_alone() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("data").join("library.db");
        let first = Lock::new(&database);
        assert_eq!(first.alone(|| 1), Some(1));

        let second = Lock::new(&database);
        assert_eq!(first.alone(|| 2), None);
        assert_eq!(second.alone(|| 3), None);
        drop(second);
        assert_eq!(first.alone(|| 4), Some(4));
        // It is shared again after that.
        let _third = Lock::new(&database);
        assert_eq!(first.alone(|| 5), None);
    }
}
