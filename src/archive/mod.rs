//! Reading a CBZ: which pages it holds, in which order, and their bytes.
//!
//! A CBZ comes from anywhere, so nothing in it is trusted. Names are compared
//! and shown, never used as paths, and nothing is written to the disk. Every
//! size is limited on the bytes that come out, not on what the file claims.

mod comic_info;
mod shared_file;

pub use comic_info::ComicInfo;

use crate::i18n::{t, t_with};
use crate::library::natural;
use crate::picture::PageError;
use crate::wording;
use shared_file::SharedFile;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use zip::read::{ZipArchiveMetadata, ZipFile, read_zipfile_from_stream};
use zip::result::ZipError;
use zip::{ZipArchive, ZipReadOptions};

/// The formats Levoire opens, as file extensions.
pub const EXTENSIONS: &[&str] = &["cbz"];

/// The largest archive. The biggest scanned volumes are around 2 GB.
const MAX_FILE: u64 = 8 << 30;
/// The most files an archive can hold, pages or not.
const MAX_ENTRIES: usize = 20_000;
/// The most that is read to list these files.
const MAX_INDEX: u64 = 16 << 20;
/// The largest page, once out of the archive and before it is decoded.
const MAX_PAGE: u64 = 200 << 20;
/// The largest `ComicInfo.xml`.
const MAX_INFO: u64 = 1 << 20;
/// How much is searched for the next page of an archive whose index is lost.
/// It is more than the largest page.
const MAX_SEARCH: u64 = 256 << 20;
/// How much of a page is read to learn its dimensions.
const HEAD: u64 = 64 << 10;

/// What a page can be, by its extension. The formats of the second list get
/// their place in the book and a message instead of being skipped in silence.
const PAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];
const UNSUPPORTED_EXTENSIONS: &[&str] =
    &["avif", "jxl", "heic", "heif", "jp2", "bmp", "tif", "tiff"];

/// Why a book cannot be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookError {
    /// There is no file at this place any more.
    Missing,
    /// The system refuses to read the file, with its reason.
    Unreadable(String),
    /// Not an archive, or one so broken that no page can be found.
    Damaged,
    /// Above one of the limits.
    TooLarge,
    /// An archive without a single page.
    NoPages,
    /// Another kind of archive that was given the name of a CBZ.
    Disguised,
    /// Not one of the formats of [`EXTENSIONS`].
    NotSupported,
}

impl BookError {
    /// What to tell the user, in the active language.
    pub fn message(&self) -> String {
        match self {
            Self::Missing => t("book_missing").to_string(),
            Self::Unreadable(reason) => t_with("book_unreadable", &[("reason", reason)]),
            Self::Damaged => t("book_damaged").to_string(),
            Self::TooLarge => t("book_too_large").to_string(),
            Self::NoPages => t("book_no_pages").to_string(),
            Self::Disguised => t("book_disguised").to_string(),
            Self::NotSupported => t("book_not_supported").to_string(),
        }
    }
}

impl From<io::Error> for BookError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            _ => Self::Unreadable(wording::reason(&error)),
        }
    }
}

/// An open book. Cloning it is cheap, and each clone can be read on its own
/// thread.
#[derive(Debug, Clone)]
pub struct Archive {
    id: u64,
    file: SharedFile,
    contents: Arc<Contents>,
}

#[derive(Debug, Default)]
struct Contents {
    pages: Vec<Page>,
    info: Option<Entry>,
    /// The archive's own list of files. A cut archive has none.
    index: Option<Arc<ZipArchiveMetadata>>,
}

#[derive(Debug)]
struct Page {
    name: String,
    entry: Entry,
    /// The checksum and size of its bytes, as the archive gives them.
    checksum: u32,
    size: u64,
}

/// Where a file of the archive is.
#[derive(Debug, Clone, Copy)]
enum Entry {
    /// Its number in the index.
    Listed(usize),
    /// Found by reading the archive from its start, when the index is lost:
    /// the place of its header.
    Recovered(u64),
}

/// Whether Levoire opens this file, by its extension.
pub fn is_book(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| is_one_of(extension, EXTENSIONS))
}

fn is_one_of(extension: &str, list: &[&str]) -> bool {
    list.iter()
        .any(|known| known.eq_ignore_ascii_case(extension))
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self, BookError> {
        // Asked before opening: opening a named pipe would wait forever.
        let metadata = fs::metadata(path)?;
        if !metadata.is_file() {
            return Err(BookError::Damaged);
        }
        if metadata.len() > MAX_FILE {
            return Err(BookError::TooLarge);
        }
        let file = SharedFile::new(File::open(path)?)?;

        let mut contents = match listed(&file) {
            Err(BookError::Damaged) if is_disguised(&file) => return Err(BookError::Disguised),
            Err(BookError::Damaged) => recovered(&file)?,
            contents => contents?,
        };
        if contents.pages.is_empty() {
            return Err(BookError::NoPages);
        }
        contents
            .pages
            .sort_by_cached_key(|page| natural::path_key(&page.name));

        static OPENED: AtomicU64 = AtomicU64::new(0);
        Ok(Self {
            id: OPENED.fetch_add(1, Ordering::Relaxed),
            file,
            contents: Arc::new(contents),
        })
    }

    /// Tells this book from the others opened since the program started. Its
    /// clones have the same.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn page_count(&self) -> usize {
        self.contents.pages.len()
    }

    /// The name of a page inside the archive, for a message or the log.
    pub fn page_name(&self, page: usize) -> &str {
        &self.contents.pages[page].name
    }

    /// The checksum of a page, to find it again in another version of the file.
    pub fn page_checksum(&self, page: usize) -> u32 {
        self.contents.pages[page].checksum
    }

    /// The page with this checksum: the one with this number if it has it, or
    /// the nearest one that does.
    pub fn find_page(&self, checksum: u32, near: usize) -> Option<usize> {
        let pages = self.contents.pages.iter().enumerate();
        pages
            .filter(|(_, page)| page.checksum == checksum)
            .map(|(number, _)| number)
            .min_by_key(|number| number.abs_diff(near))
    }

    /// A number made from the pages alone. It stays the same when a tool adds
    /// a description to the file or compresses it again.
    pub fn pages_key(&self) -> u64 {
        let mut pages: Vec<(u32, u64)> = self
            .contents
            .pages
            .iter()
            .map(|page| (page.checksum, page.size))
            .collect();
        pages.sort_unstable();
        let mut hash = crc32fast::Hasher::new();
        for (checksum, size) in &pages {
            hash.update(&checksum.to_le_bytes());
            hash.update(&size.to_le_bytes());
        }
        // The limit on the number of files keeps this in the positive half of
        // the integers of SQLite.
        ((pages.len() as u64) << 32) | u64::from(hash.finalize())
    }

    /// The parts of a volume, with the page each starts at: those named in the
    /// description, or its folders when there are several.
    pub fn parts(&self, info: &ComicInfo) -> Vec<(usize, String)> {
        let named: Vec<_> = info
            .parts
            .iter()
            .filter(|(page, _)| *page < self.page_count())
            .cloned()
            .collect();
        if !named.is_empty() {
            return named;
        }
        let mut folders: Vec<(usize, String)> = Vec::new();
        for (page, Page { name, .. }) in self.contents.pages.iter().enumerate() {
            let mut names = name.rsplit(['/', '\\']);
            let folder = names.nth(1).unwrap_or_default();
            if folders.last().is_none_or(|(_, last)| last != folder) {
                folders.push((page, folder.to_string()));
            }
        }
        folders.retain(|(_, folder)| !folder.is_empty());
        if folders.len() > 1 {
            folders
        } else {
            Vec::new()
        }
    }

    pub fn info(&self) -> ComicInfo {
        let Some(entry) = self.contents.info else {
            return ComicInfo::default();
        };
        match self.read(entry, MAX_INFO) {
            Ok(bytes) => comic_info::parse(&bytes),
            Err(error) => {
                tracing::info!("ComicInfo.xml ignored: {error:?}");
                ComicInfo::default()
            }
        }
    }

    /// The whole file of a page, still encoded.
    pub fn page(&self, page: usize) -> Result<Vec<u8>, PageError> {
        self.read(self.contents.pages[page].entry, MAX_PAGE)
    }

    /// The start of a page, enough for its dimensions in most files.
    pub fn page_head(&self, page: usize) -> Result<Vec<u8>, PageError> {
        let mut bytes = Vec::new();
        self.with(self.contents.pages[page].entry, |file| {
            file.take(HEAD).read_to_end(&mut bytes)
        })?;
        Ok(bytes)
    }

    /// A file of the archive, refused as soon as more than `most` bytes come
    /// out. Reading to its end also checks its checksum.
    fn read(&self, entry: Entry, most: u64) -> Result<Vec<u8>, PageError> {
        let mut bytes = Vec::new();
        self.with(entry, |file| file.take(most + 1).read_to_end(&mut bytes))?;
        if bytes.len() as u64 > most {
            return Err(PageError::TooLarge);
        }
        Ok(bytes)
    }

    fn with(
        &self,
        entry: Entry,
        read: impl FnOnce(&mut ZipFile<'_, BufReader<SharedFile>>) -> io::Result<usize>,
    ) -> Result<(), PageError> {
        let mut reader = BufReader::new(self.file.clone());
        let mut file = match entry {
            Entry::Listed(number) => {
                let index = self.contents.index.as_ref().ok_or(PageError::Damaged)?;
                index
                    .entry(number)?
                    .with_reader(&mut reader, ZipReadOptions::new())?
            }
            Entry::Recovered(start) => {
                reader.seek(SeekFrom::Start(start)).map_err(ZipError::Io)?;
                read_zipfile_from_stream(&mut reader)?.ok_or(PageError::Damaged)?
            }
        };
        read(&mut file).map_err(ZipError::Io)?;
        Ok(())
    }
}

/// Whether the file is a RAR or 7-Zip archive, by its first bytes. Many comics
/// go around with the wrong extension.
fn is_disguised(file: &SharedFile) -> bool {
    let mut start = [0; 6];
    file.clone().read_exact(&mut start).is_ok()
        && (start.starts_with(b"Rar!") || start == *b"7z\xbc\xaf\x27\x1c")
}

/// Reads the index at the end of the archive.
fn listed(file: &SharedFile) -> Result<Contents, BookError> {
    // The number of files is announced by the archive, so it proves nothing.
    // How much is read to list them does.
    let reader = BufReader::new(file.limited(MAX_INDEX));
    let index = ZipArchive::new(reader).map_err(book_error)?.metadata();
    if index.len() > MAX_ENTRIES {
        return Err(BookError::TooLarge);
    }

    let mut contents = Contents::default();
    for number in 0..index.len() {
        let entry = index.entry(number).map_err(book_error)?;
        if !entry.is_dir() {
            let name = entry_name(&entry.name(), entry.name_raw());
            contents.add(name, Entry::Listed(number), entry.crc32(), entry.size());
        }
    }
    contents.index = Some(index);
    Ok(contents)
}

/// Walks the archive from its start. This finds the pages of a download that
/// stopped before the end, where the index is, or of a file whose index is
/// broken.
fn recovered(file: &SharedFile) -> Result<Contents, BookError> {
    let mut contents = Contents::default();
    let mut reader = BufReader::new(file.clone());
    let mut searched = 0;

    for _ in 0..MAX_ENTRIES {
        let start = reader.stream_position()?;
        let is_readable = match read_zipfile_from_stream(&mut reader) {
            Ok(Some(entry)) => {
                if !entry.is_dir() {
                    let name = entry_name(&entry.name(), entry.name_raw());
                    let place = Entry::Recovered(start);
                    contents.add(name, place, entry.crc32(), entry.size());
                }
                // Dropping the entry moves the reader past its data.
                true
            }
            // The index: there are no pages after it.
            Ok(None) => break,
            Err(_) => false,
        };
        if !is_readable {
            reader.seek(SeekFrom::Start(start + 1))?;
            if !find_header(&mut reader, MAX_SEARCH.saturating_sub(searched))? {
                break;
            }
            searched += reader.stream_position()? - start;
        }
    }

    if contents.pages.is_empty() {
        return Err(BookError::Damaged);
    }
    tracing::warn!(
        "the archive has no index: {} pages found",
        contents.pages.len()
    );
    Ok(contents)
}

/// Moves to the next place that looks like the start of a file in the archive,
/// not further than `most`.
fn find_header(reader: &mut BufReader<SharedFile>, most: u64) -> io::Result<bool> {
    const HEADER: u32 = u32::from_be_bytes(*b"PK\x03\x04");
    let mut last = 0;
    let mut byte = [0];
    for _ in 0..most {
        if reader.read(&mut byte)? == 0 {
            return Ok(false);
        }
        last = last << 8 | u32::from(byte[0]);
        if last == HEADER {
            reader.seek_relative(-4)?;
            return Ok(true);
        }
    }
    Ok(false)
}

impl Contents {
    fn add(&mut self, name: String, entry: Entry, checksum: u32, size: u64) {
        if is_page(&name) {
            self.pages.push(Page {
                name,
                entry,
                checksum,
                size,
            });
        } else if self.info.is_none() && file_name(&name).eq_ignore_ascii_case("ComicInfo.xml") {
            self.info = Some(entry);
        }
    }
}

fn entry_name(name: &zip::result::ZipResult<std::borrow::Cow<'_, str>>, raw: &[u8]) -> String {
    match name {
        Ok(name) => name.to_string(),
        Err(_) => String::from_utf8_lossy(raw).into_owned(),
    }
}

fn file_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// Whether a file of the archive is a page: an image, outside the folders and
/// the `._` files that macOS adds.
fn is_page(name: &str) -> bool {
    let hidden = name
        .split(['/', '\\'])
        .any(|part| part == "__MACOSX" || (part.starts_with('.') && part != "." && part != ".."));
    let image = file_name(name)
        .rsplit_once('.')
        .is_some_and(|(_, extension)| {
            is_one_of(extension, PAGE_EXTENSIONS) || is_one_of(extension, UNSUPPORTED_EXTENSIONS)
        });
    image && !hidden
}

fn book_error(error: ZipError) -> BookError {
    match error {
        ZipError::Io(error) if error.kind() == io::ErrorKind::FileTooLarge => BookError::TooLarge,
        // Cut or garbled data, not a disk that fails.
        ZipError::Io(error)
            if !matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::InvalidData
                    | io::ErrorKind::InvalidInput
            ) =>
        {
            error.into()
        }
        _ => BookError::Damaged,
    }
}

impl From<ZipError> for PageError {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Self::Locked,
            ZipError::CompressionMethodNotSupported(_) | ZipError::UnsupportedArchive(_) => {
                Self::Unsupported
            }
            ZipError::Io(error) if error.kind() == io::ErrorKind::Unsupported => Self::Unsupported,
            error => match book_error(error) {
                BookError::Unreadable(reason) => Self::Unreadable(reason),
                _ => Self::Damaged,
            },
        }
    }
}

#[cfg(test)]
pub mod tests;
