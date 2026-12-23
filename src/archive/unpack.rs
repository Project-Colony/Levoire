//! Unpacking a RAR or 7-Zip archive with bsdtar, the program of libarchive.
//!
//! It turns the archive into a TAR one on its output, without writing any file.
//! That goes to a file without a name in the cache folder, where the pages are
//! read like those of a CBT, and which disappears with the book.

use super::BookError;
use crate::NAME;
use crate::platform;
use colony_ui::paths;
use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// How much is read from bsdtar at once.
const CHUNK: usize = 1 << 20;
/// How much of what it says is kept.
const COMPLAINT: u64 = 8 << 10;
/// How often it is asked whether someone still waits for the book.
const STILL_WANTED: Duration = Duration::from_millis(100);

struct Limits {
    /// The largest unpacked archive.
    most: u64,
    /// What has to stay free on the disk.
    left: u64,
    /// How long bsdtar can go without giving anything.
    patience: Duration,
}

const LIMITS: Limits = Limits {
    most: 4 << 30,
    left: 1 << 30,
    patience: Duration::from_secs(60),
};

/// What bsdtar made of an archive.
pub struct Unpacked {
    pub file: File,
    /// What it complained about. The file has what came before that.
    pub problem: Option<BookError>,
}

/// Waits for its turn: the covers of a library are made one archive at a time,
/// and leave the rest of the disk to the book being read.
pub fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Unpacks an archive whose first bytes are those of a RAR or a 7-Zip one. That
/// very file is given to bsdtar, and not its name: another file could have
/// taken the name since. It is stopped once `is_wanted` says no.
pub fn unpack(packed: &File, is_wanted: &dyn Fn() -> bool) -> Result<Unpacked, BookError> {
    let tool = tool().ok_or(BookError::NoTool)?;
    unpack_with(&tool, packed, &room()?, &LIMITS, is_wanted)
}

fn unpack_with(
    tool: &Path,
    packed: &File,
    room: &Path,
    limits: &Limits,
    is_wanted: &dyn Fn() -> bool,
) -> Result<Unpacked, BookError> {
    let input = || {
        let mut packed = packed.try_clone()?;
        packed.rewind()?;
        Ok::<File, io::Error>(packed)
    };
    // Without a password, it would ask for one in the terminal and wait. Some
    // versions, that of Windows among them, fail on the option itself.
    let run = |options: &[&str]| run(tool, options, input()?, room, limits, is_wanted);
    let (unpacked, refuses_option) = run(&["--passphrase", "levoire"])?;
    if refuses_option {
        return Ok(run(&[])?.0);
    }
    Ok(unpacked)
}

/// Where the unpacked archives go.
fn room() -> io::Result<PathBuf> {
    if cfg!(test) {
        Ok(env::temp_dir())
    } else {
        paths::cache_dir(NAME)
    }
}

/// Whether the program that unpacks is there.
pub fn is_possible() -> bool {
    tool().is_some()
}

/// Finds bsdtar, which Windows and macOS have under one of their own names.
/// Another program with that name does not count.
fn tool() -> Option<PathBuf> {
    static FOUND: Mutex<Option<PathBuf>> = Mutex::new(None);

    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    // Looked for again each time while it is missing: it can be installed
    // while Levoire is open.
    if found.as_ref().is_none_or(|tool| !tool.exists()) {
        *found = candidates().into_iter().find(|tool| is_bsdtar(tool));
    }
    found.clone()
}

fn candidates() -> Vec<PathBuf> {
    if cfg!(windows) {
        let system = env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        return vec![Path::new(&system).join("System32").join("tar.exe")];
    }
    let folders = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&folders)
        // A name without a folder would be looked for in the current one.
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join("bsdtar"))
        .chain([PathBuf::from("/usr/bin/bsdtar")])
        .filter(|tool| tool.is_file())
        .collect()
}

fn is_bsdtar(tool: &Path) -> bool {
    let answer = command(tool)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    answer.is_ok_and(|answer| answer.stdout.starts_with(b"bsdtar"))
}

fn command(tool: &Path) -> Command {
    let mut command = Command::new(tool);
    // Names that are not in the encoding of the system are kept, and errors
    // come in English.
    command.env("LC_ALL", "C.UTF-8");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Ends bsdtar whatever happens to the reading of what it gives.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs bsdtar once. Also tells whether it stopped on the option for the
/// password, and not on the archive.
fn run(
    tool: &Path,
    options: &[&str],
    packed: File,
    room: &Path,
    limits: &Limits,
    is_wanted: &dyn Fn() -> bool,
) -> Result<(Unpacked, bool), BookError> {
    fs::create_dir_all(room)?;
    if platform::free_space(room)? < limits.left {
        return Err(BookError::NoRoom);
    }
    let mut file = tempfile::tempfile_in(room)?;

    let mut child = command(tool)
        .args(options)
        .args(["-cf", "-", "@-"])
        .stdin(packed)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let output = child.stdout.take();
    let complaint = child.stderr.take().map(|errors| {
        thread::spawn(move || {
            let mut said = Vec::new();
            let mut errors = errors.take(COMPLAINT);
            let _ = errors.read_to_end(&mut said);
            // The rest is thrown away, but bsdtar must be able to write it.
            let _ = io::copy(&mut errors.into_inner(), &mut io::sink());
            String::from_utf8_lossy(&said).to_lowercase()
        })
    });
    let mut running = Running(child);

    let chunks = output.map(read).ok_or(BookError::Damaged)?;
    let mut size = 0;
    let mut last_chunk = Instant::now();
    loop {
        if !is_wanted() {
            return Err(io::Error::from(io::ErrorKind::Interrupted).into());
        }
        match chunks.recv_timeout(STILL_WANTED.min(limits.patience)) {
            Ok(chunk) => {
                last_chunk = Instant::now();
                size += chunk.len() as u64;
                if size > limits.most {
                    return Err(BookError::TooLarge);
                }
                if platform::free_space(room)? < limits.left {
                    return Err(BookError::NoRoom);
                }
                file.write_all(&chunk)?;
            }
            Err(RecvTimeoutError::Timeout) if last_chunk.elapsed() < limits.patience => {}
            Err(RecvTimeoutError::Timeout) => {
                tracing::warn!("bsdtar gives nothing any more, so it was stopped");
                return Err(BookError::Damaged);
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    let is_whole = running.0.wait()?.success();
    let complaint = complaint.and_then(|complaint| complaint.join().ok());
    let complaint = complaint.unwrap_or_default();
    let refuses_option = !is_whole
        && ["add_passphrase", "option --passphrase"]
            .iter()
            .any(|words| complaint.contains(words));
    let problem = (!is_whole).then(|| {
        tracing::warn!("bsdtar: {}", complaint.trim());
        if complaint.contains("encrypt") || complaint.contains("passphrase") {
            BookError::Locked
        } else {
            BookError::Damaged
        }
    });
    Ok((Unpacked { file, problem }, refuses_option))
}

/// Reads on another thread, so that the wait for the next part can end.
fn read(mut output: ChildStdout) -> mpsc::Receiver<Vec<u8>> {
    let (sender, chunks) = mpsc::sync_channel(4);
    thread::spawn(move || {
        loop {
            let mut chunk = Vec::with_capacity(CHUNK);
            match output.by_ref().take(CHUNK as u64).read_to_end(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if sender.send(chunk).is_err() {
                return;
            }
        }
    });
    chunks
}

#[cfg(test)]
mod tests;
