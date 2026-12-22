//! Finding the books in the chosen folders, and recognising the ones that
//! moved.

use super::BookId;
use crate::archive::{self, Archive};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::slice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

/// How much of the end of a file makes its fingerprint. That is where a CBZ
/// lists the name, size and checksum of each page.
const FINGERPRINT: u64 = 64 << 10;
/// Folders deeper than this are not looked into.
const DEEPEST: usize = 32;

/// What people also keep with their comics. It is counted, to say why these
/// files are not on the shelves.
const OTHER_FORMATS: &[&str] = &["cb7", "cbr", "cbt", "epub", "pdf"];

/// A book on the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub size: u64,
    /// The date of the last change, in nanoseconds since 1970.
    pub modified: i64,
    pub fingerprint: u32,
    /// See [`Archive::pages_key`]. `None` for a file that is not readable.
    pub pages_key: Option<u64>,
}

/// A book in the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub id: BookId,
    /// `None` once another book has taken its place on the disk.
    pub path: Option<PathBuf>,
    pub size: u64,
    pub modified: i64,
    pub fingerprint: u32,
    pub pages_key: Option<u64>,
    pub missing: bool,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub found: Vec<Found>,
    /// The folders and files that could not be read, a disk that is not
    /// plugged in included. Nothing is concluded about the books inside.
    pub unreadable: Vec<PathBuf>,
    /// How many files there are of each other format.
    pub others: BTreeMap<&'static str, usize>,
}

/// What to write in the database after a scan.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Books that moved, came back or whose file changed.
    pub updated: Vec<Update>,
    pub new: Vec<Found>,
    pub missing: Vec<BookId>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub id: BookId,
    /// Where the file was.
    pub from: Option<PathBuf>,
    pub found: Found,
    /// The contents are different: its title, pages and cover are to be read
    /// again.
    pub other_contents: bool,
}

/// Looks for books in `folders`. A file with the size and date it had before
/// is not opened. `None` when cancelled.
pub fn scan(folders: &[PathBuf], known: &[Known], cancelled: &AtomicBool) -> Option<Scan> {
    let known: HashMap<&Path, &Known> = known
        .iter()
        .filter_map(|book| Some((book.path.as_deref()?, book)))
        .collect();
    let mut walk = Walk {
        known: &known,
        cancelled,
        // One folder can be inside another, or reached through a link.
        visited: HashSet::new(),
        links: Vec::new(),
        scan: Scan::default(),
    };

    for folder in folders {
        // The place where a disk is plugged in can stay there, empty, without
        // the disk.
        let was_full = known.keys().any(|path| path.starts_with(folder));
        match fs::read_dir(folder).map(|mut entries| entries.next().is_none()) {
            Ok(true) if was_full => walk.scan.unreadable.push(folder.clone()),
            Ok(_) => walk.folder(folder, 0)?,
            Err(error) => {
                tracing::warn!("cannot read {}: {error}", folder.display());
                walk.scan.unreadable.push(folder.clone());
            }
        }
    }
    // Links come last, so that a book is known by its real place when that is
    // in the library too.
    while let Some((link, depth)) = walk.links.pop() {
        walk.folder(&link, depth)?;
    }
    Some(walk.scan)
}

struct Walk<'a> {
    known: &'a HashMap<&'a Path, &'a Known>,
    cancelled: &'a AtomicBool,
    visited: HashSet<PathBuf>,
    links: Vec<(PathBuf, usize)>,
    scan: Scan,
}

impl Walk<'_> {
    fn folder(&mut self, folder: &Path, depth: usize) -> Option<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let real = match fs::canonicalize(folder) {
            Ok(real) => real,
            Err(error) => {
                self.unreadable(folder, &error);
                return Some(());
            }
        };
        if depth > DEEPEST || !self.visited.insert(real) {
            return Some(());
        }
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                self.unreadable(folder, &error);
                return Some(());
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    self.unreadable(folder, &error);
                    break;
                }
            };
            // The bin of a disk, a sync tool's copies: hidden for a reason.
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let path = entry.path();
            let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            // Follows links. A link to nothing is as good as no file.
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if metadata.is_dir() {
                if is_link {
                    self.links.push((path, depth + 1));
                } else {
                    self.folder(&path, depth + 1)?;
                }
            } else if metadata.is_file() {
                if archive::is_book(&path) {
                    self.book(path, &metadata);
                } else if let Some(format) = other_format(&path) {
                    *self.scan.others.entry(format).or_default() += 1;
                }
            }
        }
        Some(())
    }

    fn book(&mut self, path: PathBuf, metadata: &fs::Metadata) {
        let size = metadata.len();
        let modified = modified(metadata);
        let known = self
            .known
            .get(path.as_path())
            .filter(|known| (known.size, known.modified) == (size, modified));
        let found = match known {
            Some(known) => Found {
                path,
                size,
                modified,
                fingerprint: known.fingerprint,
                pages_key: known.pages_key,
            },
            None => match describe(&path) {
                Ok(found) => found,
                Err(error) => {
                    self.unreadable(&path, &error);
                    return;
                }
            },
        };
        self.scan.found.push(found);
    }

    /// Something deleted during the scan is not unreadable, only gone.
    fn unreadable(&mut self, path: &Path, error: &io::Error) {
        if error.kind() == io::ErrorKind::NotFound {
            return;
        }
        tracing::warn!("cannot read {}: {error}", path.display());
        self.scan.unreadable.push(path.to_path_buf());
    }
}

fn other_format(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?;
    OTHER_FORMATS
        .iter()
        .find(|format| format.eq_ignore_ascii_case(extension))
        .copied()
}

/// Describes one file by reading the end of it, where its index is.
pub fn describe(path: &Path) -> io::Result<Found> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    Ok(Found {
        path: path.to_path_buf(),
        size: metadata.len(),
        modified: modified(&metadata),
        fingerprint: fingerprint(path)?,
        pages_key: Archive::open(path).ok().map(|archive| archive.pages_key()),
    })
}

/// The path under which this file is already known, when it was given another
/// way: through a link, or with "..". Otherwise its real path.
pub fn usual_path(known: &[Known], found: &Found) -> PathBuf {
    let is_known = |path: &Path| known.iter().any(|book| book.path.as_deref() == Some(path));
    if is_known(&found.path) {
        return found.path.clone();
    }
    let Ok(real) = fs::canonicalize(&found.path) else {
        return found.path.clone();
    };
    // Only the books that could be this one are looked for on the disk.
    let could_be = |book: &&Known| {
        (book.size, book.fingerprint) == (found.size, found.fingerprint)
            || book.path.as_deref().and_then(Path::file_name) == real.file_name()
    };
    known
        .iter()
        .filter(could_be)
        .filter_map(|book| book.path.as_ref())
        .find(|path| fs::canonicalize(path).is_ok_and(|path| path == real))
        .cloned()
        // Windows writes a real path in a form that nobody types.
        .unwrap_or(if cfg!(windows) {
            found.path.clone()
        } else {
            real
        })
}

fn modified(metadata: &fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|date| date.duration_since(UNIX_EPOCH).ok())
        .and_then(|age| i64::try_from(age.as_nanos()).ok())
        .unwrap_or(0)
}

fn fingerprint(path: &Path) -> io::Result<u32> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(FINGERPRINT)))?;
    let mut end = Vec::new();
    file.take(FINGERPRINT).read_to_end(&mut end)?;
    Ok(crc32fast::hash(&end))
}

/// What tells that a file is a known book, the surest first.
#[derive(Clone, Copy)]
enum Sign {
    Contents,
    Pages,
    Place,
}

/// Compares the disk with the database.
///
/// A book is first the file at the same place with the same contents, or at
/// least the same pages. Then a known book whose file is gone is recognised
/// somewhere else, by its contents and then by its pages: tools add a
/// description to a file or compress it again. Last, another file at the same
/// place is still the same book, as a better scan of it. `exists` tells
/// whether a file outside of the scanned folders is still there: then the new
/// one is a copy, not a move.
pub fn reconcile(
    known: &[Known],
    folders: &[PathBuf],
    scan: Scan,
    exists: impl Fn(&Path) -> bool,
) -> Changes {
    let by_path: HashMap<&Path, usize> = known
        .iter()
        .enumerate()
        .filter_map(|(index, book)| Some((book.path.as_deref()?, index)))
        .collect();
    let same_contents = |book: &Known, found: &Found| {
        (book.size, book.fingerprint) == (found.size, found.fingerprint)
    };
    let same_pages = |book: &Known, found: &Found| {
        found.pages_key.is_some() && book.pages_key == found.pages_key
    };
    let mut matched = vec![false; known.len()];
    let mut changes = Changes::default();
    let update = |book: &Known, found: Found| Update {
        id: book.id,
        from: book.path.clone(),
        other_contents: !same_contents(book, &found),
        found,
    };

    let mut left = Vec::new();
    for found in scan.found {
        match by_path.get(found.path.as_path()) {
            Some(&index)
                if same_contents(&known[index], &found) || same_pages(&known[index], &found) =>
            {
                let book = &known[index];
                matched[index] = true;
                let as_before = same_contents(book, &found) && book.modified == found.modified;
                if book.missing || !as_before {
                    changes.updated.push(update(book, found));
                }
            }
            _ => left.push(found),
        }
    }

    let scanned = |path: &Path| {
        folders.iter().any(|folder| path.starts_with(folder))
            && !scan
                .unreadable
                .iter()
                .any(|folder| path.starts_with(folder))
    };
    let gone: Vec<usize> = known
        .iter()
        .enumerate()
        .filter(|(index, book)| {
            let path = book.path.as_deref();
            !matched[*index] && path.is_none_or(|path| scanned(path) || !exists(path))
        })
        .map(|(index, _)| index)
        .collect();
    let mut by_contents: HashMap<(u64, u32), Vec<usize>> = HashMap::new();
    let mut by_pages: HashMap<Option<u64>, Vec<usize>> = HashMap::new();
    for index in gone {
        let book = &known[index];
        let contents = (book.size, book.fingerprint);
        by_contents.entry(contents).or_default().push(index);
        if book.pages_key.is_some() {
            by_pages.entry(book.pages_key).or_default().push(index);
        }
    }
    for sign in [Sign::Contents, Sign::Pages, Sign::Place] {
        for found in std::mem::take(&mut left) {
            let contents = (found.size, found.fingerprint);
            let candidates = match sign {
                Sign::Contents => by_contents.get(&contents).map(Vec::as_slice),
                Sign::Pages => by_pages.get(&found.pages_key).map(Vec::as_slice),
                Sign::Place => by_path.get(found.path.as_path()).map(slice::from_ref),
            };
            let candidates = candidates.unwrap_or_default();
            match candidates.iter().find(|index| !matched[**index]) {
                Some(&index) => {
                    matched[index] = true;
                    changes.updated.push(update(&known[index], found));
                }
                None => left.push(found),
            }
        }
    }
    changes.new = left;

    changes.missing = known
        .iter()
        .zip(matched)
        .filter(|(book, matched)| {
            !matched && !book.missing && book.path.as_deref().is_some_and(scanned)
        })
        .map(|(book, _)| book.id)
        .collect();
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::Cbz;

    const LIBRARY: &str = "/library";

    fn known(id: i64, path: &str, contents: u32) -> Known {
        Known {
            id: BookId(id),
            path: Some(path.into()),
            size: 1,
            modified: 1,
            fingerprint: contents,
            pages_key: Some(contents.into()),
            missing: false,
        }
    }

    fn found(path: &str, contents: u32) -> Found {
        Found {
            path: path.into(),
            size: 1,
            modified: 1,
            fingerprint: contents,
            pages_key: Some(contents.into()),
        }
    }

    fn update(
        id: i64,
        from: Option<&str>,
        path: &str,
        contents: u32,
        other_contents: bool,
    ) -> Update {
        Update {
            id: BookId(id),
            from: from.map(PathBuf::from),
            found: found(path, contents),
            other_contents,
        }
    }

    fn compare(known: &[Known], found: Vec<Found>, unreadable: &[&str]) -> Changes {
        let scan = Scan {
            found,
            unreadable: unreadable.iter().map(PathBuf::from).collect(),
            ..Scan::default()
        };
        reconcile(known, &[LIBRARY.into()], scan, |path| {
            path.starts_with("/elsewhere")
        })
    }

    #[test]
    fn nothing_changed_is_nothing_to_write() {
        let changes = compare(
            &[known(1, "/library/a.cbz", 10)],
            vec![found("/library/a.cbz", 10)],
            &[],
        );
        assert_eq!(changes, Changes::default());
    }

    #[test]
    fn a_book_follows_its_file() {
        let changes = compare(
            &[known(1, "/library/a.cbz", 10)],
            vec![found("/library/series/b.cbz", 10)],
            &[],
        );
        assert_eq!(
            changes,
            Changes {
                updated: vec![update(
                    1,
                    Some("/library/a.cbz"),
                    "/library/series/b.cbz",
                    10,
                    false
                )],
                ..Changes::default()
            }
        );
    }

    /// "1" is deleted, "2" becomes "1" and "3" becomes "2".
    #[test]
    fn renamed_chapters_keep_their_own_position() {
        let mut changes = compare(
            &[
                known(1, "/library/1.cbz", 10),
                known(2, "/library/2.cbz", 20),
                known(3, "/library/3.cbz", 30),
            ],
            vec![found("/library/1.cbz", 20), found("/library/2.cbz", 30)],
            &[],
        );
        changes.updated.sort_by_key(|update| update.id.0);
        assert_eq!(
            changes,
            Changes {
                updated: vec![
                    update(2, Some("/library/2.cbz"), "/library/1.cbz", 20, false),
                    update(3, Some("/library/3.cbz"), "/library/2.cbz", 30, false)
                ],
                missing: vec![BookId(1)],
                new: vec![],
            }
        );
    }

    #[test]
    fn a_file_edited_in_place_is_the_same_book() {
        let changes = compare(
            &[known(1, "/library/a.cbz", 10)],
            vec![found("/library/a.cbz", 11)],
            &[],
        );
        assert_eq!(
            changes.updated,
            [update(
                1,
                Some("/library/a.cbz"),
                "/library/a.cbz",
                11,
                true
            )]
        );
    }

    /// A tool added a description, and renamed the file while at it.
    #[test]
    fn a_book_is_recognised_by_its_pages() {
        let mut tagged = found("/library/b.cbz", 99);
        tagged.pages_key = Some(10);
        let books = [
            known(1, "/library/a.cbz", 10),
            known(2, "/library/c.cbz", 20),
        ];
        let changes = compare(&books, vec![tagged.clone()], &[]);
        assert_eq!(changes.updated.len(), 1);
        assert_eq!(changes.updated[0].id, BookId(1));
        assert!(changes.updated[0].other_contents);
        assert_eq!(changes.missing, [BookId(2)]);

        // Two unreadable files have nothing in common.
        let mut broken = [known(1, "/library/a.cbz", 10)];
        broken[0].pages_key = None;
        tagged.pages_key = None;
        assert_eq!(compare(&broken, vec![tagged], &[]).new.len(), 1);
    }

    #[test]
    fn a_book_replaced_by_another_moves_and_leaves_its_place() {
        let changes = compare(
            &[known(1, "/library/a.cbz", 10)],
            vec![found("/library/a.cbz", 11), found("/library/b.cbz", 10)],
            &[],
        );
        assert_eq!(
            changes.updated,
            [update(
                1,
                Some("/library/a.cbz"),
                "/library/b.cbz",
                10,
                false
            )]
        );
        assert_eq!(changes.new, [found("/library/a.cbz", 11)]);
        assert!(changes.missing.is_empty());
    }

    #[test]
    fn a_copy_is_another_book() {
        let changes = compare(
            &[
                known(1, "/library/a.cbz", 10),
                known(2, "/elsewhere/c.cbz", 30),
            ],
            vec![
                found("/library/a.cbz", 10),
                found("/library/b.cbz", 10),
                found("/library/c.cbz", 30),
            ],
            &[],
        );
        assert_eq!(
            changes.new,
            [found("/library/b.cbz", 10), found("/library/c.cbz", 30)]
        );
        assert!(changes.updated.is_empty() && changes.missing.is_empty());
    }

    #[test]
    fn nothing_is_missing_in_a_folder_that_cannot_be_read() {
        let books = [
            known(1, "/library/disk/a.cbz", 10),
            known(2, "/library/b.cbz", 20),
            known(3, "/removed from the library/c.cbz", 30),
        ];
        let changes = compare(&books, vec![], &["/library/disk"]);
        assert_eq!(changes.missing, [BookId(2)]);
        let changes = compare(&books, vec![], &[LIBRARY]);
        assert_eq!(changes, Changes::default());
    }

    #[test]
    fn a_missing_book_comes_back_with_its_file() {
        let mut lost = known(1, "/library/a.cbz", 10);
        lost.missing = true;
        lost.path = None;
        let changes = compare(&[lost], vec![found("/library/b.cbz", 10)], &[]);
        assert_eq!(
            changes.updated,
            [update(1, None, "/library/b.cbz", 10, false)]
        );
    }

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn paths(scan: &Scan) -> Vec<&Path> {
        let mut paths: Vec<_> = scan
            .found
            .iter()
            .map(|found| found.path.as_path())
            .collect();
        paths.sort();
        paths
    }

    #[test]
    fn only_books_are_found_once_each_and_not_in_hidden_folders() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::create_dir_all(root.join(".Trash-1000")).unwrap();
        fs::create_dir_all(root.join("folder.cbz")).unwrap();
        for name in [
            "a/b/1.cbz",
            "2.CBZ",
            ".Trash-1000/3.cbz",
            ".4.cbz",
            "5.pdf",
            "6.epub",
            "folder.cbz/7.cbz",
        ] {
            fs::write(root.join(name), name).unwrap();
        }

        let scan = scan(&[root.into(), root.join("a")], &[], &never()).unwrap();

        assert_eq!(
            paths(&scan),
            [
                root.join("2.CBZ"),
                root.join("a/b/1.cbz"),
                root.join("folder.cbz/7.cbz")
            ]
        );
        assert!(scan.unreadable.is_empty());
        assert_eq!(scan.others, BTreeMap::from([("epub", 1), ("pdf", 1)]));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_without_going_round_in_circles() {
        use std::os::unix::fs::symlink;
        let folder = tempfile::tempdir().unwrap();
        let (root, other) = (folder.path().join("root"), folder.path().join("other"));
        fs::create_dir_all(root.join("real")).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(root.join("real/1.cbz"), "1").unwrap();
        fs::write(other.join("2.cbz"), "2").unwrap();
        symlink(&root, root.join("real/loop")).unwrap();
        symlink(root.join("real"), root.join("again")).unwrap();
        symlink(&other, root.join("far")).unwrap();
        symlink("nowhere", root.join("broken.cbz")).unwrap();

        let scan = scan(std::slice::from_ref(&root), &[], &never()).unwrap();
        assert_eq!(
            paths(&scan),
            [root.join("far/2.cbz"), root.join("real/1.cbz")]
        );
    }

    #[test]
    fn an_unplugged_disk_is_not_an_empty_one() {
        let folder = tempfile::tempdir().unwrap();
        let (gone, empty, new) = (
            folder.path().join("gone"),
            folder.path().join("empty"),
            folder.path().join("new"),
        );
        fs::create_dir(&empty).unwrap();
        fs::create_dir(&new).unwrap();
        let known = [known(1, empty.join("a.cbz").to_str().unwrap(), 1)];

        let scan = scan(&[gone.clone(), empty.clone(), new], &known, &never()).unwrap();
        assert_eq!(scan.unreadable, [gone, empty]);
    }

    #[test]
    fn a_file_is_only_read_again_when_its_size_or_date_changes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.cbz");
        fs::write(&path, "one").unwrap();
        let first = describe(&path).unwrap();
        let mut book = Known {
            id: BookId(1),
            path: Some(path),
            size: first.size,
            modified: first.modified,
            // Not the real one: it comes back if the file is not opened.
            fingerprint: 42,
            pages_key: None,
            missing: false,
        };
        let fingerprint = |book: &Known| {
            scan(
                &[folder.path().into()],
                std::slice::from_ref(book),
                &never(),
            )
            .unwrap()
            .found[0]
                .fingerprint
        };
        assert_eq!(fingerprint(&book), 42);
        book.modified += 1;
        assert_eq!(fingerprint(&book), first.fingerprint);
    }

    #[test]
    fn two_books_of_the_same_size_have_their_own_fingerprint() {
        let folder = tempfile::tempdir().unwrap();
        let book = |name: &str, contents: [u8; 100_000]| {
            let path = Cbz::new()
                .file("1.png", contents)
                .save(&folder.path().join(name));
            describe(&path).unwrap()
        };
        let (left, right) = (book("a.cbz", [1; 100_000]), book("b.cbz", [2; 100_000]));
        assert_eq!(left.size, right.size);
        assert_ne!(left.fingerprint, right.fingerprint);
    }

    #[test]
    fn a_cancelled_scan_gives_nothing() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("a.cbz"), "").unwrap();
        assert!(scan(&[folder.path().into()], &[], &AtomicBool::new(true)).is_none());
    }
}
