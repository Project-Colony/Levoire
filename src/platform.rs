//! What the system does for the window: choosing a file, showing one, and the
//! end of the session.

use crate::archive::EXTENSIONS;
use crate::i18n::t;
use iced::futures::Stream;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub async fn pick_folder() -> Option<PathBuf> {
    let folder = rfd::AsyncFileDialog::new()
        .set_title(t("pick_folder_title"))
        .pick_folder()
        .await?;
    Some(folder.path().to_path_buf())
}

pub async fn pick_file() -> Option<PathBuf> {
    let file = rfd::AsyncFileDialog::new()
        .set_title(t("pick_file_title"))
        .add_filter(t("pick_file_filter"), EXTENSIONS)
        .pick_file()
        .await?;
    Some(file.path().to_path_buf())
}

/// Shows a file in the file manager. On Linux it opens the folder: there is no
/// way to point at a file that works everywhere.
pub fn show_file(path: &Path) -> io::Result<()> {
    let mut command = if cfg!(target_os = "windows") {
        let mut command = Command::new("explorer");
        command.arg("/select,").arg(path);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg("-R").arg(path);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
        command
    };
    let mut child = command.spawn()?;
    // Somebody has to wait for it, or it stays as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Gives one item when the system asks the program to end.
pub fn terminated() -> impl Stream<Item = ()> {
    iced::futures::stream::once(wait_for_the_end())
}

/// The session that ends, Ctrl+C in the terminal, or the terminal closed.
#[cfg(unix)]
async fn wait_for_the_end() {
    use tokio::signal::unix::{SignalKind, signal};

    let ends = [
        SignalKind::terminate(),
        SignalKind::interrupt(),
        SignalKind::hangup(),
    ];
    let ends = ends.map(|kind| {
        Box::pin(async move {
            match signal(kind) {
                Ok(mut signal) => {
                    signal.recv().await;
                }
                Err(error) => {
                    tracing::warn!("cannot wait for the end of the session: {error}");
                    std::future::pending::<()>().await;
                }
            }
        })
    });
    iced::futures::future::select_all(ends).await;
}

/// The window is closed first there, which saves everything.
#[cfg(not(unix))]
async fn wait_for_the_end() {
    std::future::pending::<()>().await;
}
