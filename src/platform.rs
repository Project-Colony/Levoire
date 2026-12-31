//! What the system does for the window: choosing a file, showing one, and the
//! end of the session.

use crate::archive::EXTENSIONS;
use crate::i18n::t;
use crate::library::Moment;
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

/// Where to save a copy of the library.
pub async fn pick_copy_to_save() -> Option<PathBuf> {
    let day = Moment::now().map(|now| now.day).unwrap_or_default();
    let file = rfd::AsyncFileDialog::new()
        .set_title(t("pick_copy_save"))
        .set_file_name(format!("levoire-{day}.db"))
        .add_filter(t("pick_copy_filter"), &["db"])
        .save_file()
        .await?;
    Some(file.path().to_path_buf())
}

pub async fn pick_copy() -> Option<PathBuf> {
    let file = rfd::AsyncFileDialog::new()
        .set_title(t("pick_copy_title"))
        .add_filter(t("pick_copy_filter"), &["db"])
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

/// How many bytes can still be written on the disk of a folder.
#[cfg(unix)]
pub fn free_space(folder: &Path) -> io::Result<u64> {
    let disk = rustix::fs::statvfs(folder)?;
    Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
}

#[cfg(windows)]
pub fn free_space(folder: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            folder: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: the name ends with a zero, `available` outlives the call, and the
    // two others can be null.
    let done = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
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
