//! A folder of pictures, read as a book.

use super::{BookError, Contents, Entry, MAX_ENTRIES, MAX_PAGE, is_comic_info, is_page};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// How many pages make a folder a book.
const FEWEST_PAGES: usize = 3;
/// Pictures that programs put next to the books, by their name without the
/// extension.
const COMPANIONS: &[&str] = &["cover", "folder"];

/// A file of the folder that counts for the book.
#[derive(Debug)]
pub struct Part {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Whether a picture of a folder can be a page of it.
pub fn is_part(name: &OsStr) -> bool {
    name.to_str()
        .is_some_and(|name| is_page(name) || is_comic_info(name))
}

/// Whether these files, all those that lie directly in a folder, make it a
/// book. With a book among them, the pictures are only there to go with it.
pub fn is_book<'a>(names: impl Iterator<Item = &'a OsStr>) -> bool {
    let mut pages = 0;
    for name in names {
        if super::is_book(Path::new(name)) {
            return false;
        }
        let is_companion = Path::new(name)
            .file_stem()
            .and_then(OsStr::to_str)
            .is_some_and(|stem| {
                COMPANIONS
                    .iter()
                    .any(|companion| companion.eq_ignore_ascii_case(stem))
            });
        if !is_companion && name.to_str().is_some_and(is_page) {
            pages += 1;
        }
    }
    pages >= FEWEST_PAGES
}

/// The pages of the folder and its description, in the order of their names.
/// `None` when the folder is not a book.
pub fn parts(folder: &Path) -> io::Result<Option<Vec<Part>>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)?.take(MAX_ENTRIES) {
        let entry = entry?;
        // Follows links, as the search does.
        let Ok(metadata) = fs::metadata(entry.path()) else {
            continue;
        };
        if metadata.is_file() {
            names.push((entry.file_name(), entry.path(), metadata));
        }
    }
    if !is_book(names.iter().map(|(name, ..)| name.as_os_str())) {
        return Ok(None);
    }
    let mut parts: Vec<Part> = names
        .into_iter()
        .filter(|(name, ..)| is_part(name))
        .map(|(name, path, metadata)| Part {
            name: name.to_string_lossy().into_owned(),
            path,
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
        .collect();
    parts.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(Some(parts))
}

pub(super) fn list(folder: &Path) -> Result<Contents, BookError> {
    let mut contents = Contents::default();
    for part in parts(folder)?.ok_or(BookError::NotSupported)? {
        contents.add(part.name, Entry::Alone(part.path), None, part.size);
    }
    Ok(contents)
}

/// Opens one page. Opening a named pipe would wait for ever, and a file can
/// have been replaced by one since the folder was read.
pub fn open(path: &Path) -> io::Result<impl Read> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(File::open(path)?.take(MAX_PAGE + 1))
}
