//! Noticing that books come and go in the library folders.

use crate::archive;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Watches folders and everything inside.
pub struct Watch {
    watcher: Option<RecommendedWatcher>,
    folders: HashSet<PathBuf>,
}

impl Watch {
    /// `changed` is called from another thread, often many times in a row.
    pub fn new(changed: impl Fn() + Send + 'static) -> Self {
        let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            // An error can mean that events were lost, so it counts as one.
            if event.is_ok_and(|event| !concerns_books(&event)) {
                return;
            }
            changed();
        });
        Self {
            watcher: watcher
                .inspect_err(|error| tracing::warn!("cannot watch the folders: {error}"))
                .ok(),
            folders: HashSet::new(),
        }
    }

    /// Watches these folders and no others.
    pub fn set<'a>(&mut self, folders: impl IntoIterator<Item = &'a Path>) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        let wanted: HashSet<PathBuf> = folders.into_iter().map(Path::to_path_buf).collect();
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
/// next to the books changes its own files all the time.
fn concerns_books(event: &Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event.need_rescan()
        || event.paths.is_empty()
        || event.paths.iter().any(|path| {
            // What is gone could have been a folder: its name does not tell.
            archive::is_book(path) || path.is_dir() || !path.exists()
        })
}
