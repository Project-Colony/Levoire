//! Noticing that books come and go in the library folders.

use crate::archive;
use notify::event::{CreateKind, RemoveKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// Watches folders and everything inside.
pub struct Watch {
    watcher: Option<RecommendedWatcher>,
    folders: HashSet<PathBuf>,
    /// The same, for the thread that receives the events.
    shared: Arc<Mutex<Vec<PathBuf>>>,
}

impl Watch {
    /// `changed` is called from another thread, often many times in a row.
    pub fn new(changed: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::<Mutex<Vec<PathBuf>>>::default();
        let folders = shared.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            // An error can mean that events were lost, so it counts as one.
            let concerns_nothing = event.is_ok_and(|event| {
                let folders = folders.lock().unwrap_or_else(PoisonError::into_inner);
                !concerns_books(&event, &folders)
            });
            if !concerns_nothing {
                changed();
            }
        });
        Self {
            watcher: watcher
                .inspect_err(|error| tracing::warn!("cannot watch the folders: {error}"))
                .ok(),
            folders: HashSet::new(),
            shared,
        }
    }

    /// Watches these folders and no others.
    pub fn set<'a>(&mut self, folders: impl IntoIterator<Item = &'a Path>) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        let wanted: HashSet<PathBuf> = folders.into_iter().map(Path::to_path_buf).collect();
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) =
            wanted.iter().cloned().collect();
        for folder in self.folders.difference(&wanted) {
            // It fails when the folder is gone, which stops the watch as well.
            let _ = watcher.unwatch(folder);
        }
        self.folders = wanted
            .into_iter()
            .filter(|folder| {
                self.folders.contains(folder)
                    || watcher
                        .watch(folder, RecursiveMode::Recursive)
                        .inspect_err(|error| {
                            // On Linux, most often fs.inotify.max_user_watches.
                            tracing::warn!("cannot watch {}: {error}", folder.display());
                        })
                        .is_ok()
            })
            .collect();
    }

    pub fn watches(&self, folder: &Path) -> bool {
        self.folders.contains(folder)
    }
}

/// Whether something happened to a book or a folder. A browser that downloads
/// next to the books changes its own files all the time, and hidden folders
/// are not searched.
fn concerns_books(event: &Event, folders: &[PathBuf]) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    if event.need_rescan() || event.paths.is_empty() {
        return true;
    }
    let is_surely_a_file = matches!(
        event.kind,
        EventKind::Create(CreateKind::File) | EventKind::Remove(RemoveKind::File)
    );
    event
        .paths
        .iter()
        .filter(|path| !is_hidden(path, folders))
        .any(|path| {
            archive::is_book(path)
                || path.file_name().is_some_and(archive::folder::is_part)
                // What is gone could have been a folder: its name does not tell.
                || (!is_surely_a_file && (path.is_dir() || !path.exists()))
        })
}

/// Whether a path has a hidden part inside the folder that is watched. That
/// folder itself can be a hidden one: the user chose it.
fn is_hidden(path: &Path, folders: &[PathBuf]) -> bool {
    let inside = folders
        .iter()
        .filter_map(|folder| path.strip_prefix(folder).ok())
        .min_by_key(|inside| inside.components().count());
    inside.is_some_and(|inside| {
        inside
            .iter()
            .any(|part| part.as_encoded_bytes().starts_with(b"."))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_books_and_folders_that_are_not_hidden_count() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join(".comics");
        std::fs::create_dir_all(root.join("a/.cache")).unwrap();
        let concerns = |kind, path: &str| {
            let event = Event::new(kind).add_path(root.join(path));
            concerns_books(&event, std::slice::from_ref(&root))
        };
        let (created, removed) = (
            EventKind::Create(CreateKind::File),
            EventKind::Remove(RemoveKind::File),
        );

        assert!(concerns(created, "a/1.cbz"));
        assert!(concerns(removed, "a/1.cbz"));
        assert!(concerns(EventKind::Create(CreateKind::Folder), "a"));
        assert!(concerns(EventKind::Remove(RemoveKind::Folder), "gone"));
        assert!(concerns(created, "a/Ch 1/001.jpg"));
        assert!(!concerns(created, "a/x.tmp"));
        assert!(!concerns(removed, "a/x.tmp"));
        assert!(!concerns(removed, "a/.cache/1.cbz"));
        assert!(!concerns(EventKind::Any, "a/.cache"));
    }
}
