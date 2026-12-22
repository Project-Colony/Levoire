//! The covers in memory: decoded off the window's thread, and only those that
//! show.

use super::Message;
use iced::Task;
use iced::advanced::image::Handle;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A cover takes about 1 MB.
const KEPT: usize = 48;

#[derive(Debug, Default)]
pub struct Covers {
    /// `None` for a file that cannot be read.
    loaded: HashMap<PathBuf, (Option<Handle>, u64)>,
    loading: HashSet<PathBuf>,
    clock: u64,
}

impl Covers {
    pub fn get(&self, path: &Path) -> Option<&Handle> {
        self.loaded.get(path)?.0.as_ref()
    }

    /// Starts loading what is missing. Those not wanted for the longest time
    /// are forgotten.
    pub fn load(&mut self, wanted: Vec<PathBuf>) -> Task<Message> {
        self.clock += 1;
        let mut tasks = Vec::new();
        for path in wanted {
            if let Some((_, used)) = self.loaded.get_mut(&path) {
                *used = self.clock;
            } else if self.loading.insert(path.clone()) {
                tasks.push(Task::perform(decode(path.clone()), move |cover| {
                    Message::CoverLoaded(path.clone(), cover)
                }));
            }
        }
        while self.loaded.len() > KEPT
            && let Some(oldest) = self
                .loaded
                .iter()
                .filter(|(_, (_, used))| *used < self.clock)
                .min_by_key(|(_, (_, used))| *used)
                .map(|(path, _)| path.clone())
        {
            self.loaded.remove(&oldest);
        }
        Task::batch(tasks)
    }

    pub fn finish(&mut self, path: PathBuf, cover: Option<Handle>) {
        self.loading.remove(&path);
        self.loaded.insert(path, (cover, self.clock));
    }
}

async fn decode(path: PathBuf) -> Option<Handle> {
    tokio::task::spawn_blocking(move || {
        let cover = image::open(&path)
            .inspect_err(|error| tracing::warn!("cover {}: {error}", path.display()))
            .ok()?
            .into_rgba8();
        let (width, height) = cover.dimensions();
        Some(Handle::from_rgba(width, height, cover.into_raw()))
    })
    .await
    .ok()?
}
