//! Reading a book: which pages it holds, in which order, and their bytes.
//!
//! A book is an archive (CBZ, CBR, CB7 or CBT), a PDF or a folder of pictures. An
//! archive comes from anywhere, so nothing in it is trusted. Its names are
//! compared and shown, never used as paths. Every size is limited on the bytes
//! that come out, not on what the file claims.

mod comic_info;
mod container;
mod drawing;
pub mod folder;
mod shared_file;
mod stored;
pub mod unpack;

pub use comic_info::ComicInfo;

use crate::epub::{self, CONTAINER, Novel};
use crate::i18n::{t, t_with};
use crate::library::natural;
use crate::pdf::Pdf;
use crate::picture::PageError;
use crate::wording;
use container::Container;
use shared_file::SharedFile;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use zip::read::{ZipArchiveMetadata, read_zipfile_from_stream};
use zip::result::ZipError;
use zip::{ZipArchive, ZipReadOptions};

/// The formats Levoire opens, as file extensions.
#[cfg(target_os = "linux")]
pub const EXTENSIONS: &[&str] = &["cbz", "cbr", "cb7", "cbt", "epub", PDF_EXTENSION];
#[cfg(not(target_os = "linux"))]
pub const EXTENSIONS: &[&str] = &["cbz", "cbr", "cb7", "cbt", "epub"];
/// Read on Linux only: see [`crate::pdf`].
pub const PDF_EXTENSION: &str = "pdf";
/// The one of a novel, which can also be a comic.
const NOVEL_EXTENSION: &str = "epub";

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
    /// The file is protected by a password.
    Locked,
    /// The password that was typed does not open it.
    WrongPassword,
    /// A PDF that ends the process that reads it, again and again.
    Dangerous,
    /// A PDF, on a system where Levoire cannot read it safely.
    #[cfg_attr(target_os = "linux", expect(dead_code))]
    LinuxOnly,
    /// Only the program of the shop that sold it can open it.
    Protected,
    /// A novel without a word.
    NoText,
    /// bsdtar, which unpacks this kind of archive, is not on this computer.
    NoTool,
    /// The disk has no room to unpack the archive.
    NoRoom,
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
            Self::Locked => t("book_locked").to_string(),
            Self::WrongPassword => t("book_wrong_password").to_string(),
            Self::Dangerous => t("book_dangerous").to_string(),
            Self::LinuxOnly => t("book_linux_only").to_string(),
            Self::Protected => t("book_protected").to_string(),
            Self::NoText => t("book_no_text").to_string(),
            Self::NoTool => t("book_no_tool").to_string(),
            Self::NoRoom => t("book_no_room").to_string(),
            Self::NotSupported => t("book_not_supported").to_string(),
        }
    }
}

impl From<io::Error> for BookError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            io::ErrorKind::StorageFull => Self::NoRoom,
            // A folder without enough pictures.
            io::ErrorKind::IsADirectory => Self::NotSupported,
            _ => Self::Unreadable(wording::reason(&error)),
        }
    }
}

/// What a file turns out to be, once open.
#[derive(Debug)]
pub enum Opened {
    Pictures(Archive),
    Text(Box<Novel>),
}

/// An open book. Cloning it is cheap, and each clone can be read on its own
/// thread.
#[derive(Debug, Clone)]
pub struct Archive {
    id: u64,
    /// How many times its file was opened again since.
    version: u32,
    /// `None` for a folder and for a PDF.
    file: Option<SharedFile>,
    pdf: Option<Pdf>,
    contents: Arc<Contents>,
}

#[derive(Debug, Default)]
struct Contents {
    pages: Vec<Page>,
    info: Option<Entry>,
    /// What the EPUB says of a comic, in place of `info`.
    description: Option<ComicInfo>,
    /// Every file of an EPUB, by its name.
    files: HashMap<String, Named>,
    /// The archive's own list of files. A cut archive has none.
    index: Option<Arc<ZipArchiveMetadata>>,
    /// The archive is damaged or was cut, and only these pages came out of it.
    is_partial: bool,
}

#[derive(Debug)]
struct Page {
    name: String,
    entry: Entry,
    /// The checksum of its bytes. A CBZ says it, and the reading of a PDF too. In
    /// the others it is made the first time the page is read, and a page of a
    /// folder has none.
    checksum: OnceLock<u32>,
    size: u64,
}

/// A file of an EPUB.
#[derive(Debug, Clone)]
struct Named {
    entry: Entry,
    checksum: u32,
    size: u64,
}

/// What tells a page from the others, in any version of its book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageKey {
    pub name: String,
    /// `None` in a folder, where the name and the size stand for it.
    pub checksum: Option<u32>,
    pub size: u64,
}

/// Where a file of the book is.
#[derive(Debug, Clone)]
enum Entry {
    /// Its number in the index.
    Listed(usize),
    /// Found by reading the archive from its start, when the index is lost:
    /// the place of its header.
    Recovered(u64),
    /// As it is, from this byte of the archive on.
    Stored { start: u64, size: u64 },
    /// A file of its own, in a folder.
    Alone(PathBuf),
    /// A page of a PDF, which has no bytes of its own.
    Drawn,
}

/// Whether Levoire opens this file, by its extension.
pub fn is_book(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| is_one_of(extension, EXTENSIONS))
}

/// Whether a file is a novel, as far as its name can tell.
pub fn is_novel(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(NOVEL_EXTENSION))
}

/// Whether a file is a document in pages, by its name.
pub fn is_document(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(PDF_EXTENSION))
}

fn is_one_of(extension: &str, list: &[&str]) -> bool {
    list.iter()
        .any(|known| known.eq_ignore_ascii_case(extension))
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self, BookError> {
        Self::open_while(path, &|| true)
    }

    /// A comic. A novel has no pages of its own.
    fn open_while(path: &Path, is_wanted: &dyn Fn() -> bool) -> Result<Self, BookError> {
        match open(path, "", is_wanted)? {
            Opened::Pictures(archive) => Ok(archive),
            Opened::Text(_) => Err(BookError::NoPages),
        }
    }

    /// The file as it is, whatever is in it.
    fn open_file(
        path: &Path,
        password: &str,
        is_wanted: &dyn Fn() -> bool,
    ) -> Result<Self, BookError> {
        // Asked before opening: opening a named pipe would wait forever.
        let metadata = fs::metadata(path)?;
        if metadata.is_dir() {
            return Self::new(None, folder::list(path)?);
        }
        if !metadata.is_file() {
            return Err(BookError::Damaged);
        }
        if metadata.len() > MAX_FILE {
            return Err(BookError::TooLarge);
        }
        let opened = File::open(path)?;
        let file = SharedFile::new(opened.try_clone()?)?;
        match Container::of(&file)? {
            Container::Zip => {
                let contents = match listed(&file) {
                    Err(BookError::Damaged) => recovered(&file),
                    contents => contents,
                }?;
                Self::new(Some(file), contents)
            }
            Container::Tar => {
                let contents = stored::list(&file)?;
                Self::new(Some(file), contents)
            }
            Container::Packed => {
                let unpacked = unpack::unpack(&opened, is_wanted)?;
                let file = SharedFile::new(unpacked.file)?;
                let mut contents = stored::list(&file)?;
                if let Some(problem) = unpacked.problem {
                    if contents.pages.is_empty() {
                        return Err(problem);
                    }
                    // What came out before the damage can still be read.
                    contents.is_partial = true;
                }
                Self::new(Some(file), contents)
            }
            Container::Pdf => {
                let pdf = Pdf::open(opened, password)?;
                let pages = (0..pdf.page_count()).map(|page| {
                    let (checksum, size) = pdf.mark(page);
                    Page {
                        name: (page + 1).to_string(),
                        entry: Entry::Drawn,
                        checksum: OnceLock::from(checksum),
                        size,
                    }
                });
                let contents = Contents {
                    pages: pages.collect(),
                    ..Contents::default()
                };
                Ok(Self {
                    pdf: Some(pdf),
                    ..Self::new(None, contents)?
                })
            }
        }
    }

    fn new(file: Option<SharedFile>, mut contents: Contents) -> Result<Self, BookError> {
        if contents.pages.is_empty() && contents.files.is_empty() {
            return Err(BookError::NoPages);
        }
        contents
            .pages
            .sort_by_cached_key(|page| natural::path_key(&page.name));

        static OPENED: AtomicU64 = AtomicU64::new(0);
        Ok(Self {
            id: OPENED.fetch_add(1, Ordering::Relaxed),
            version: 0,
            file,
            pdf: None,
            contents: Arc::new(contents),
        })
    }

    /// The same file with these pages, in this order.
    pub fn with_pages(&self, names: &[String], info: ComicInfo) -> Result<Self, BookError> {
        let files = &self.contents.files;
        let pages = names.iter().filter_map(|name| {
            let file = files.get(name)?;
            Some(Page {
                name: name.clone(),
                entry: file.entry.clone(),
                checksum: OnceLock::from(file.checksum),
                size: file.size,
            })
        });
        let pages: Vec<Page> = pages.collect();
        if pages.is_empty() {
            return Err(BookError::NoPages);
        }
        Ok(Self {
            contents: Arc::new(Contents {
                pages,
                description: Some(info),
                files: files.clone(),
                index: self.contents.index.clone(),
                is_partial: self.contents.is_partial,
                info: None,
            }),
            ..self.clone()
        })
    }

    pub fn has_file(&self, name: &str) -> bool {
        self.contents.files.contains_key(name)
    }

    /// A file of an EPUB, refused when it has more than `most` bytes.
    pub fn file(&self, name: &str, most: u64) -> Result<Vec<u8>, PageError> {
        let files = &self.contents.files;
        let file = files.get(name).or_else(|| {
            // Made on a system that does not tell capitals from small letters.
            let mut files = files.iter();
            let same = files.find(|(known, _)| known.eq_ignore_ascii_case(name));
            same.map(|(_, file)| file)
        });
        self.read(&file.ok_or(PageError::Damaged)?.entry, most)
    }

    /// The whole file of a picture of an EPUB, still encoded.
    pub fn picture(&self, name: &str) -> Result<Vec<u8>, PageError> {
        self.file(name, MAX_PAGE)
    }

    /// The start of it, enough for its dimensions in most files.
    pub fn picture_head(&self, name: &str) -> Result<Vec<u8>, PageError> {
        let file = self.contents.files.get(name).ok_or(PageError::Damaged)?;
        self.read_some(&file.entry, HEAD)
    }

    /// What tells a file of an EPUB from the others, in any version of the book.
    pub fn file_key(&self, name: &str) -> PageKey {
        let file = self.contents.files.get(name);
        PageKey {
            name: name.to_string(),
            checksum: file.map(|file| file.checksum),
            size: file.map_or(0, |file| file.size),
        }
    }

    /// A number made from what there is to read, which finds the book again when
    /// its description was changed. In an EPUB the words and the pictures are
    /// known without opening them.
    pub fn contents_key(&self) -> u64 {
        if self.contents.files.is_empty() {
            return pages_key(&self.page_keys());
        }
        let names = self.contents.files.keys();
        let read = names.filter(|name| is_page(name) || is_web_page(name));
        pages_key(&read.map(|name| self.file_key(name)).collect::<Vec<_>>())
    }

    /// Tells this book from the others opened since the program started. Its
    /// clones have the same.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The same book as `old`, whose file was written again.
    pub fn in_place_of(self, old: &Self) -> Self {
        Self {
            id: old.id,
            version: old.version + 1,
            ..self
        }
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    /// The document, when the book is a PDF.
    pub fn pdf(&self) -> Option<&Pdf> {
        self.pdf.as_ref()
    }

    pub fn page_count(&self) -> usize {
        self.contents.pages.len()
    }

    /// Whether the file is damaged and lost pages, besides those that are here.
    pub fn is_partial(&self) -> bool {
        self.contents.is_partial
    }

    /// The name of a page inside the archive, for a message or the log.
    pub fn page_name(&self, page: usize) -> &str {
        &self.contents.pages[page].name
    }

    /// The checksum of a page, when it is known, and its size in bytes: what
    /// finds it again in another version of the file.
    pub fn page_mark(&self, page: usize) -> (Option<u32>, u64) {
        let page = &self.contents.pages[page];
        (page.checksum.get().copied(), page.size)
    }

    /// The page with this mark: the one with this number if it has it, or the
    /// nearest one that does.
    pub fn find_page(&self, checksum: u32, size: Option<u64>, near: usize) -> Option<usize> {
        let pages = self.contents.pages.iter().enumerate();
        pages
            .filter(|(_, page)| {
                page.checksum.get() == Some(&checksum) && size.is_none_or(|size| size == page.size)
            })
            .map(|(number, _)| number)
            .min_by_key(|number| number.abs_diff(near))
    }

    /// The table of the pages. What the archive does not say is read, which
    /// takes a moment.
    pub fn page_keys(&self) -> Vec<PageKey> {
        self.contents
            .pages
            .iter()
            .enumerate()
            .map(|(number, page)| {
                if page.checksum.get().is_none()
                    && matches!(page.entry, Entry::Stored { .. })
                    && let Err(error) = self.page(number)
                {
                    tracing::info!("no checksum for {}: {error:?}", page.name);
                }
                PageKey {
                    name: page.name.clone(),
                    checksum: page.checksum.get().copied(),
                    size: page.size,
                }
            })
            .collect()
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
        if let Some(info) = &self.contents.description {
            return info.clone();
        }
        let Some(entry) = &self.contents.info else {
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
        let page = &self.contents.pages[page];
        let bytes = self.read(&page.entry, MAX_PAGE)?;
        if let Entry::Stored { .. } = page.entry {
            // Nothing else says that the archive was cut in this page.
            if bytes.len() as u64 != page.size {
                return Err(PageError::Damaged);
            }
            page.checksum.get_or_init(|| crc32fast::hash(&bytes));
        }
        Ok(bytes)
    }

    /// The start of a page, enough for its dimensions in most files.
    pub fn page_head(&self, page: usize) -> Result<Vec<u8>, PageError> {
        self.read_some(&self.contents.pages[page].entry, HEAD)
    }

    /// A file of the book, refused as soon as more than `most` bytes come out.
    /// Reading one of a CBZ to its end also checks its checksum.
    fn read(&self, entry: &Entry, most: u64) -> Result<Vec<u8>, PageError> {
        let bytes = self.read_some(entry, most + 1)?;
        if bytes.len() as u64 > most {
            return Err(PageError::TooLarge);
        }
        Ok(bytes)
    }

    /// At most the first `most` bytes of a file of the book.
    fn read_some(&self, entry: &Entry, most: u64) -> Result<Vec<u8>, PageError> {
        let mut bytes = Vec::new();
        if let Entry::Alone(path) = entry {
            let file = folder::open(path).map_err(ZipError::Io)?;
            file.take(most)
                .read_to_end(&mut bytes)
                .map_err(ZipError::Io)?;
            return Ok(bytes);
        }

        let file = self.file.as_ref().ok_or(PageError::Damaged)?;
        let mut reader = BufReader::new(file.clone());
        if let Entry::Recovered(start) | Entry::Stored { start, .. } = entry {
            reader.seek(SeekFrom::Start(*start)).map_err(ZipError::Io)?;
        }
        match entry {
            Entry::Listed(number) => {
                let index = self.contents.index.as_ref().ok_or(PageError::Damaged)?;
                index
                    .entry(*number)?
                    .with_reader(&mut reader, ZipReadOptions::new())?
                    .take(most)
                    .read_to_end(&mut bytes)
            }
            Entry::Recovered(_) => read_zipfile_from_stream(&mut reader)?
                .ok_or(PageError::Damaged)?
                .take(most)
                .read_to_end(&mut bytes),
            Entry::Stored { size, .. } => reader.take(most.min(*size)).read_to_end(&mut bytes),
            Entry::Alone(_) | Entry::Drawn => Ok(0),
        }
        .map_err(ZipError::Io)?;
        Ok(bytes)
    }
}

/// A number made from the pages alone. It stays the same when a tool adds a
/// description to the file, compresses it again or turns it into another kind
/// of archive.
pub fn pages_key(pages: &[PageKey]) -> u64 {
    let mut pages: Vec<(u32, u64)> = pages
        .iter()
        .map(|page| {
            let name = || crc32fast::hash(page.name.as_bytes());
            (page.checksum.unwrap_or_else(name), page.size)
        })
        .collect();
    pages.sort_unstable();
    let mut hash = crc32fast::Hasher::new();
    for (checksum, size) in &pages {
        hash.update(&checksum.to_le_bytes());
        hash.update(&size.to_le_bytes());
    }
    // The limit on the number of files keeps this in the positive half of the
    // integers of SQLite.
    ((pages.len() as u64) << 32) | u64::from(hash.finalize())
}

/// What a search needs to know of a file, without unpacking or reading it
/// whole: whether it is a CBZ, and then the key of its pages.
pub fn glance(path: &Path) -> io::Result<(bool, Option<u64>)> {
    let file = SharedFile::new(File::open(path)?)?;
    let is_zip = Container::of(&file)? == Container::Zip;
    let archive = is_zip.then(|| Archive::open_file(path, "", &|| true).ok());
    Ok((
        is_zip,
        archive.flatten().map(|archive| archive.contents_key()),
    ))
}

/// Opens a book of any kind. Only a PDF can be opened with a password, which is
/// empty until it is asked for. Unpacking a large archive takes a while: it stops
/// once `is_wanted` says no.
pub fn open(
    path: &Path,
    password: &str,
    is_wanted: &dyn Fn() -> bool,
) -> Result<Opened, BookError> {
    let archive = Archive::open_file(path, password, is_wanted)?;
    if archive.has_file(CONTAINER) {
        epub::open(archive, is_wanted)
    } else {
        Ok(Opened::Pictures(archive))
    }
}

/// Whether bsdtar has to unpack this file before it can be read.
pub fn is_packed(path: &Path) -> bool {
    let container = || Container::of(&SharedFile::new(File::open(path)?)?);
    path.is_file() && container().is_ok_and(|container| container == Container::Packed)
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
    let mut files = Vec::with_capacity(index.len());
    for number in 0..index.len() {
        let entry = index.entry(number).map_err(book_error)?;
        if !entry.is_dir() {
            let name = listed_name(&entry.name(), entry.name_raw());
            let file = Named {
                entry: Entry::Listed(number),
                checksum: entry.crc32(),
                size: entry.size(),
            };
            files.push((name, file));
        }
    }
    contents.add_all(files);
    contents.index = Some(index);
    Ok(contents)
}

/// Walks the archive from its start. This finds the pages of a download that
/// stopped before the end, where the index is, or of a file whose index is
/// broken.
fn recovered(file: &SharedFile) -> Result<Contents, BookError> {
    let mut contents = Contents::default();
    let mut files = Vec::new();
    let mut reader = BufReader::new(file.clone());
    let mut searched = 0;

    for _ in 0..MAX_ENTRIES {
        let start = reader.stream_position()?;
        let is_readable = match read_zipfile_from_stream(&mut reader) {
            Ok(Some(entry)) => {
                if !entry.is_dir() {
                    let name = listed_name(&entry.name(), entry.name_raw());
                    let file = Named {
                        entry: Entry::Recovered(start),
                        checksum: entry.crc32(),
                        size: entry.size(),
                    };
                    files.push((name, file));
                }
                // Dropping the entry moves the reader past its data.
                true
            }
            // The index: there are no pages after it.
            Ok(None) => break,
            Err(_) => false,
        };
        if !is_readable {
            contents.is_partial = true;
            reader.seek(SeekFrom::Start(start + 1))?;
            if !find_header(&mut reader, MAX_SEARCH.saturating_sub(searched))? {
                break;
            }
            searched += reader.stream_position()? - start;
        }
    }

    let count = files.len();
    contents.add_all(files);
    if contents.pages.is_empty() && contents.files.is_empty() {
        return Err(BookError::Damaged);
    }
    tracing::warn!("the archive has no index: {count} files found");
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
    /// The files of a ZIP: the pages of a comic, or all of them for an EPUB,
    /// whose own list says what they are.
    fn add_all(&mut self, files: Vec<(String, Named)>) {
        if files.iter().any(|(name, _)| name == CONTAINER) {
            let files = files.into_iter();
            self.files = files
                .map(|(name, file)| (name.replace('\\', "/"), file))
                .collect();
            return;
        }
        for (name, file) in files {
            self.add(name, file.entry, Some(file.checksum), file.size);
        }
    }

    fn add(&mut self, name: String, entry: Entry, checksum: Option<u32>, size: u64) {
        if is_page(&name) {
            self.pages.push(Page {
                name,
                entry,
                checksum: checksum.map(OnceLock::from).unwrap_or_default(),
                size,
            });
        } else if self.info.is_none() && is_comic_info(&name) {
            self.info = Some(entry);
        }
    }
}

fn listed_name(name: &zip::result::ZipResult<std::borrow::Cow<'_, str>>, raw: &[u8]) -> String {
    match name {
        Ok(name) => name.to_string(),
        Err(_) => String::from_utf8_lossy(raw).into_owned(),
    }
}

fn is_comic_info(name: &str) -> bool {
    file_name(name).eq_ignore_ascii_case("ComicInfo.xml")
}

fn file_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// Whether a file of the book is a page: an image, outside the folders and the
/// `._` files that macOS adds.
pub fn is_page(name: &str) -> bool {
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

/// Whether a file of an EPUB is one of its web pages.
fn is_web_page(name: &str) -> bool {
    file_name(name)
        .rsplit_once('.')
        .is_some_and(|(_, extension)| is_one_of(extension, &["xhtml", "html", "htm", "xml"]))
        && !name.starts_with("META-INF/")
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
