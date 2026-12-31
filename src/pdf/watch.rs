//! Noticing that the open file was written again: LaTeX and Typst do it each
//! time.

use iced::futures::channel::mpsc::{self, UnboundedReceiver};
use iced::futures::{Stream, StreamExt, stream};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The file is whole once nothing changed for this long.
const QUIET: Duration = Duration::from_millis(500);
/// Where the system does not tell, the file is looked at this often.
const LOOK: Duration = Duration::from_secs(2);

struct Watched {
    path: PathBuf,
    known: Option<State>,
    /// `None` when the system does not tell.
    events: Option<(RecommendedWatcher, UnboundedReceiver<()>)>,
}

/// The size and the date of a file.
type State = (u64, Option<SystemTime>);

fn state(path: &Path) -> Option<State> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

/// Says each time that the file has other contents, once it is not being written
/// any more. Nothing is said when it is deleted.
pub fn changes(path: PathBuf) -> impl Stream<Item = ()> {
    let events = watch(&path)
        .inspect_err(|error| tracing::warn!("cannot watch {}: {error}", path.display()))
        .ok();
    let watched = Watched {
        known: state(&path),
        path,
        events,
    };
    stream::unfold(watched, |mut watched| async move {
        loop {
            match &mut watched.events {
                Some((_, events)) => events.next().await?,
                None => tokio::time::sleep(LOOK).await,
            }
            let mut last = state(&watched.path);
            if last == watched.known {
                continue;
            }
            loop {
                tokio::time::sleep(QUIET).await;
                let now = state(&watched.path);
                if now == last {
                    break;
                }
                last = now;
            }
            if last.is_some() {
                watched.known = last;
                return Some(((), watched));
            }
        }
    })
}

/// The folder is watched, and not the file: most programs put another file in its
/// place.
fn watch(path: &Path) -> notify::Result<(RecommendedWatcher, UnboundedReceiver<()>)> {
    let (sender, events) = mpsc::unbounded();
    let real = fs::canonicalize(path)?;
    let names = [path.file_name(), real.file_name()].map(|name| name.map(ToOwned::to_owned));
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let is_other = event.is_ok_and(|event| {
            let is_ours = |path: &PathBuf| {
                let name = path.file_name();
                names.iter().any(|known| known.as_deref() == name)
            };
            matches!(event.kind, EventKind::Access(_))
                || (!event.paths.is_empty() && !event.paths.iter().any(is_ours))
        });
        if !is_other {
            let _ = sender.unbounded_send(());
        }
    })?;
    let mut folders = vec![path.parent(), real.parent()];
    folders.dedup();
    for folder in folders.into_iter().flatten() {
        watcher.watch(folder, RecursiveMode::NonRecursive)?;
    }
    Ok((watcher, events))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_file_is_told_once_it_is_whole() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pdf");
        fs::write(&path, "one").unwrap();
        let mut said = Box::pin(changes(path.clone()));
        let wait = |limit: u64, said: &mut std::pin::Pin<Box<_>>| {
            let next = StreamExt::next(said);
            runtime
                .block_on(async { tokio::time::timeout(Duration::from_millis(limit), next).await })
                .is_ok()
        };

        // Another file of the folder, then nothing.
        fs::write(folder.path().join("b.pdf"), "other").unwrap();
        assert!(!wait(700, &mut said));

        // Written little by little, with pauses.
        let slow = path.clone();
        let writer = std::thread::spawn(move || {
            let mut file = fs::File::create(slow).unwrap();
            for _ in 0..4 {
                file.write_all(b"some of it").unwrap();
                std::thread::sleep(Duration::from_millis(250));
            }
        });
        assert!(wait(10_000, &mut said));
        assert!(writer.is_finished(), "it waited for the end");
        assert_eq!(fs::metadata(&path).unwrap().len(), 40);

        // Another one in its place.
        let other = folder.path().join("new");
        fs::write(&other, "a longer file, put in its place at once").unwrap();
        fs::rename(&other, &path).unwrap();
        assert!(wait(10_000, &mut said));

        fs::remove_file(&path).unwrap();
        assert!(
            !wait(1_500, &mut said),
            "a deleted file has nothing to show"
        );
    }
}
