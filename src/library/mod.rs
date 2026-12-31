//! The library: the books of the chosen folders, arranged in series.

mod arrange;
mod colour;
mod examine;
mod gaps;
mod librarian;
mod moment;
pub mod natural;
mod numbering;
mod scan;
mod store;
mod watch;

pub use examine::{SMALL_PAGES, write as write_to_cache};
pub use gaps::Gap;
pub use librarian::{Command, Event, KnownSizes, Librarian, Places};
pub use moment::Moment;
pub use numbering::{Kind, Number};
pub use store::{CopyFacts, CopyProblem, Repeat, Repeats, Skipped};

use crate::archive::{self, BookError};
use crate::reader::{Direction, Fit, Mode, Position};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BookId(i64);

#[cfg(test)]
impl BookId {
    /// The others come from the database.
    pub fn for_tests(id: i64) -> Self {
        Self(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BookmarkId(i64);

/// The share of a finished book from which it is being read again.
const READ_AGAIN: f64 = 0.25;

/// Everything the shelves show, at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    pub folders: Vec<Folder>,
    /// In natural order of their names. One with a single book is not really a
    /// series, but a book on its own.
    pub series: Vec<Series>,
    /// The folders are being searched.
    pub searching: bool,
    /// How many books still have to be opened for their title and cover.
    pub to_examine: usize,
    /// The folders and files inside the library that the system does not let
    /// Levoire read.
    pub unreadable: Vec<PathBuf>,
    /// How many files the folders have in other formats, such as "cbr".
    pub others: BTreeMap<&'static str, usize>,
    /// When the last copy of the library was made by itself.
    pub last_copy: Option<Moment>,
    pub outside: Option<Outside>,
}

/// The last book read outside of the chosen folders.
#[derive(Debug, Clone, PartialEq)]
pub struct Outside {
    pub book: Book,
    pub choice: SeriesChoice,
}

/// A folder chosen by the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    /// False when it cannot be read, as when its disk is not plugged in. Its
    /// books are still shown.
    pub available: bool,
    /// Whether a file added there shows up by itself. If not, it does at the
    /// next start or when the user asks.
    pub watched: bool,
}

/// The books of one folder. Right in a folder chosen by the user, where people
/// also put books that have nothing to do with each other, it is those whose
/// names say that they go together.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    /// Its folder. A series or a lone book right in a chosen folder has a path
    /// of its own instead, which is not always one on the disk.
    pub folder: PathBuf,
    pub name: String,
    /// In reading order. There is always at least one.
    pub books: Vec<Book>,
    /// The numbers that are absent between two of them.
    pub gaps: Vec<Gap>,
    pub choice: SeriesChoice,
    /// The pages left out of all its books.
    pub skipped: Vec<Skipped>,
    /// The reader chose a page as the cover of all its books.
    pub has_chosen_cover: bool,
}

/// What the user chose for a series, over what the files suggest.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SeriesChoice {
    pub mode: Option<Mode>,
    pub direction: Option<Direction>,
    pub fit: Option<Fit>,
    /// The zoom of a strip. The one of a page is not kept.
    pub strip_zoom: Option<f64>,
    /// Two pages side by side, page by page in a wide window.
    pub pairs: bool,
    /// The empty borders of the pages are cut, page by page.
    pub margins: bool,
}

/// Whether the file of a book can be read now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Here,
    /// The whole folder of the library is not available: its disk is not
    /// plugged in.
    Away,
    /// The folder is there, but not this file any more.
    Missing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Book {
    pub id: BookId,
    pub path: PathBuf,
    /// Another one means that the file has other contents.
    pub fingerprint: u32,
    /// From `ComicInfo.xml`, or the name of the file.
    pub title: String,
    pub number: Option<Number>,
    /// `None` until the book has been examined, or when it has a problem. The
    /// chapters of a novel.
    pub pages: Option<usize>,
    /// A novel, as far as is known.
    pub is_novel: bool,
    /// A document in pages, a PDF.
    pub is_document: bool,
    /// How many letters a novel has.
    pub letters: Option<u64>,
    pub author: Option<String>,
    /// Why it cannot be read, when it cannot.
    pub problem: Option<BookError>,
    /// Its file is damaged, and lost some of its pages.
    pub is_partial: bool,
    /// A book that is not here stays on its shelf, with all that is known of
    /// it, until its file is back or the user forgets it.
    pub presence: Presence,
    pub cover: Option<PathBuf>,
    /// Where small pictures of its pages are kept, once it was read.
    pub small_pages: PathBuf,
    /// The colour of its spine, dark enough for white text. `None` when the
    /// cover has no colours, or was not read yet.
    pub colour: Option<[u8; 3]>,
    pub progress: Progress,
    /// The day it was read to its end, as "2026-12-22".
    pub finished_on: Option<String>,
    /// It came after its series was last read, and was never opened.
    pub is_new: bool,
    /// It has bookmarks.
    pub is_marked: bool,
    /// Two by two, its first page goes with the second one.
    pub is_shifted: bool,
    /// The other places where the same file is. They share what the reader did.
    pub copies: Vec<Twin>,
}

/// Another place of a book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Twin {
    pub id: BookId,
    pub path: PathBuf,
    pub is_here: bool,
}

/// What the reader did with a book. The default is a book never opened.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub place: Place,
    /// The share of the book before the position, 1 at the end.
    pub share: f64,
    /// Read to its end once. Reading it again does not change that.
    pub finished: bool,
    /// When it was last read, in milliseconds since 1970.
    pub opened: Option<i64>,
    /// Taken off the shelf of the books being read, until it is opened again.
    pub put_back: bool,
    /// When its end was reached, in milliseconds since 1970. A book marked as
    /// read by hand has no such date.
    pub finished_at: Option<i64>,
    /// The number that the page of `place` had before its file changed, until
    /// the book is opened.
    pub moved_from: Option<usize>,
}

/// A saved position, with what finds it again in another version of the file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub position: Position,
    /// [`crate::archive::Archive::page_mark`] of the page.
    pub checksum: Option<u32>,
    pub size: Option<u64>,
    /// The letters that follow it, in a novel.
    pub around: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub id: BookmarkId,
    pub place: Place,
    /// Can be empty.
    pub note: String,
    pub created: i64,
    /// Its sentence, in a novel. Empty in a comic.
    pub sentence: String,
}

/// A bookmark to add.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewMark {
    pub place: Place,
    pub note: String,
    pub sentence: String,
}

impl From<Bookmark> for NewMark {
    fn from(mark: Bookmark) -> Self {
        Self {
            place: mark.place,
            note: mark.note,
            sentence: mark.sentence,
        }
    }
}

impl Book {
    /// Whether its file cannot be read, or not whole.
    pub fn is_damaged(&self) -> bool {
        (self.problem.is_some() && !self.is_locked()) || self.is_partial
    }

    /// Whether it only opens with a password, which is asked for each time.
    pub fn is_locked(&self) -> bool {
        self.is_document && self.problem == Some(BookError::Locked)
    }

    /// Whether its file can be opened, as far as is known.
    pub fn can_be_opened(&self) -> bool {
        self.presence == Presence::Here && (self.problem.is_none() || self.is_locked())
    }
}

impl Progress {
    /// A book marked as read by hand.
    pub fn read() -> Self {
        Self {
            share: 1.0,
            finished: true,
            ..Self::default()
        }
    }

    /// The same, and it stays the last book of its series that was opened: the
    /// next one is the one to go on with.
    pub fn marked_read(self) -> Self {
        Self {
            opened: self.opened,
            ..Self::read()
        }
    }

    /// Whether the reader is somewhere in the middle. A finished book opened
    /// again, maybe for a drawing, only counts after a while.
    pub fn is_under_way(&self) -> bool {
        self.opened.is_some() && self.share < 1.0 && (!self.finished || self.share >= READ_AGAIN)
    }

    /// Where to open the book: a finished one starts again.
    pub fn start(&self) -> Place {
        if self.share >= 1.0 {
            Place::default()
        } else {
            self.place.clone()
        }
    }
}

impl Series {
    pub fn is_alone(&self) -> bool {
        self.books.len() == 1
    }

    /// Whether all its files are gone.
    pub fn is_missing(&self) -> bool {
        let mut books = self.books.iter();
        books.all(|book| book.presence == Presence::Missing)
    }
}

impl Library {
    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// A book with its series and its place in it.
    pub fn find(&self, id: BookId) -> Option<(&Series, usize)> {
        let is_it = |book: &Book| book.id == id || book.copies.iter().any(|copy| copy.id == id);
        self.series.iter().find_map(|series| {
            let index = series.books.iter().position(is_it)?;
            Some((series, index))
        })
    }

    /// The next book of the series that can be read, or the previous one. The
    /// second is the first one that had to be stepped over because it cannot.
    /// `is_unreadable` tells those that failed and that the library does not know.
    pub fn around(
        &self,
        id: BookId,
        forward: bool,
        is_unreadable: impl Fn(&Book) -> bool,
    ) -> (Option<&Book>, Option<&Book>) {
        let Some((series, index)) = self.find(id) else {
            return (None, None);
        };
        let mut books: Box<dyn Iterator<Item = &Book>> = if forward {
            Box::new(series.books[index + 1..].iter())
        } else {
            Box::new(series.books[..index].iter().rev())
        };
        let mut left_out = None;
        let book = books.find(|book| {
            let can_be_read = book.can_be_opened() && !is_unreadable(book);
            if !can_be_read {
                left_out.get_or_insert(*book);
            }
            can_be_read
        });
        (book, left_out)
    }

    /// The books before this one in its series that are not read, for "all
    /// before this one is read".
    pub fn unread_before(&self, id: BookId) -> Vec<BookId> {
        let Some((series, index)) = self.find(id) else {
            return Vec::new();
        };
        series.books[..index]
            .iter()
            .filter(|book| !book.progress.finished)
            .map(|book| book.id)
            .collect()
    }

    /// The books to go on with, the last one read first. A series gives one:
    /// the last book opened, or the next one not read yet when that one is
    /// finished.
    pub fn reading(&self) -> Vec<&Book> {
        let reading = self.reading_since().into_iter();
        reading.map(|(_, book)| book).collect()
    }

    /// The first of these books that can be opened now.
    pub fn last_read(&self) -> Option<&Book> {
        self.last_read_since().map(|(_, book)| book)
    }

    /// The book to go on with when nothing else is asked for: this one, or the
    /// last one read outside of the folders when that was later.
    pub fn to_resume(&self) -> Option<(&Book, SeriesChoice)> {
        let inside = self.last_read_since();
        let since = inside.map(|(opened, _)| opened);
        let outside = self.outside.as_ref();
        if let Some(outside) = outside.filter(|outside| outside.book.progress.opened > since) {
            return Some((&outside.book, outside.choice));
        }
        let (_, book) = inside?;
        Some((book, self.find(book.id)?.0.choice))
    }

    fn last_read_since(&self) -> Option<(i64, &Book)> {
        let mut reading = self.reading_since().into_iter();
        reading.find(|(_, book)| book.can_be_opened())
    }

    /// The books to go on with, and when their series was last read.
    fn reading_since(&self) -> Vec<(i64, &Book)> {
        let mut reading: Vec<(i64, &Book)> = self
            .series
            .iter()
            .filter_map(|series| {
                let books = series.books.iter().enumerate();
                let (index, last) = books
                    .filter(|(_, book)| book.progress.opened.is_some())
                    .max_by_key(|(_, book)| book.progress.opened)?;
                let book = if last.progress.is_under_way() || last.progress.put_back {
                    last
                } else {
                    series.books[index + 1..].iter().find(|book| {
                        !book.progress.finished && book.presence != Presence::Missing
                    })?
                };
                (!book.progress.put_back).then_some((last.progress.opened?, book))
            })
            .collect();
        reading.sort_by_key(|(opened, _)| Reverse(*opened));
        reading
    }

    /// The books whose title, author or name of their series holds every word of
    /// `query`, whatever the accents and capitals. Each comes with its series.
    pub fn search(&self, query: &str) -> Vec<(&Series, &Book)> {
        let query = natural::fold(query);
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        self.series
            .iter()
            .flat_map(|series| {
                let name = natural::fold(&series.name);
                let words = &words;
                let found = series.books.iter().filter(move |book| {
                    let title = natural::fold(&book.title);
                    let file = natural::fold(&file_stem(&book.path));
                    let author = natural::fold(book.author.as_deref().unwrap_or_default());
                    let names = [&name, &title, &file, &author];
                    words
                        .iter()
                        .all(|word| names.iter().any(|name| name.contains(word)))
                });
                found.map(move |book| (series, book))
            })
            .collect()
    }
}

/// The name of a book: that of its file without the extension, or that of its
/// folder, where a point is only a point.
fn file_stem(path: &Path) -> String {
    let name = if archive::is_book(path) {
        path.file_stem()
    } else {
        path.file_name()
    };
    name.unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
pub mod tests {
    use super::arrange::{Extras, arrange};
    use super::examine::Facts;
    use super::store::StoredBook;
    use super::*;
    use std::collections::HashMap;

    pub fn stored(id: i64, path: &str) -> StoredBook {
        StoredBook {
            id: BookId(id),
            path: path.into(),
            size: 1,
            fingerprint: 1,
            pages_key: None,
            missing: false,
            added: 0,
            facts: None,
            is_listed: true,
            is_marked: false,
            finished_on: None,
            is_shifted: false,
            progress: Progress::default(),
        }
    }

    fn with_info(id: i64, path: &str, title: Option<&str>, number: &str) -> StoredBook {
        StoredBook {
            facts: Some(Ok(Facts {
                pages: 10,
                is_partial: false,
                title: title.map(String::from),
                number: Some(number.into()),
                volume: None,
                cover: true,
                colour: Some([1, 2, 3]),
                letters: None,
                author: None,
                series: None,
            })),
            ..stored(id, path)
        }
    }

    pub fn library(books: Vec<StoredBook>) -> Library {
        library_with(books, &HashMap::new())
    }

    fn library_with(books: Vec<StoredBook>, choices: &HashMap<PathBuf, SeriesChoice>) -> Library {
        let folders = vec![
            Folder {
                path: "/l".into(),
                available: true,
                watched: true,
            },
            Folder {
                path: "/disk".into(),
                available: false,
                watched: false,
            },
        ];
        Library {
            series: arrange(books, &folders, choices, &Extras::default(), |book| {
                format!("/covers/{}.jpg", book.id.0).into()
            }),
            folders,
            ..Library::default()
        }
    }

    fn ids(series: &Series) -> Vec<i64> {
        series.books.iter().map(|book| book.id.0).collect()
    }

    #[test]
    fn a_folder_is_a_series_in_natural_order() {
        let library = library(vec![
            stored(1, "/l/Série A/Ch 10.cbz"),
            stored(2, "/l/Série A/Ch 9.cbz"),
            stored(3, "/l/Série A/Ch 9.5.cbz"),
            stored(4, "/l/Akira.cbz"),
            stored(5, "/disk/B 2/1.cbz"),
            stored(6, "/disk/B 10/1.cbz"),
            stored(7, "/not in the library/1.cbz"),
        ]);

        let names: Vec<_> = library
            .series
            .iter()
            .map(|series| (series.name.as_str(), ids(series)))
            .collect();
        assert_eq!(
            names,
            [
                ("Akira", vec![4]),
                ("B 2", vec![5]),
                ("B 10", vec![6]),
                ("Série A", vec![2, 3, 1]),
            ]
        );
        let values: Vec<_> = library.series[3]
            .books
            .iter()
            .map(|book| book.number.as_ref().unwrap().value.as_str())
            .collect();
        assert_eq!(values, ["9", "9.5", "10"]);
        assert_eq!(library.series[1].books[0].presence, Presence::Away);
        assert_eq!(library.series[0].books[0].presence, Presence::Here);
        assert_eq!(library.series[0].books[0].title, "Akira");
    }

    #[test]
    fn the_files_can_give_the_order_when_they_all_do() {
        let named = |numbers: [&str; 3]| {
            let books = ["a", "b", "c"]
                .iter()
                .zip(numbers)
                .enumerate()
                .map(|(id, (name, number))| {
                    with_info(id as i64, &format!("/l/s/{name}.cbz"), None, number)
                })
                .collect();
            ids(&library(books).series[0])
        };
        assert_eq!(named(["3", "010", "1.5"]), [2, 0, 1]);
        assert_eq!(named(["1", "1", "0"]), [0, 1, 2], "twice the same number");
        assert_eq!(named(["2", "1", "1b"]), [1, 2, 0]);

        let library = library(vec![
            stored(1, "/l/s/[Équipe B] Ch 3.cbz"),
            stored(2, "/l/s/[Équipe A] Ch 12.cbz"),
            stored(3, "/l/s/[Équipe C] Ch 1.cbz"),
        ]);
        assert_eq!(ids(&library.series[0]), [3, 1, 2]);
    }

    #[test]
    fn a_book_shows_what_its_file_says() {
        let library = library(vec![with_info(1, "/l/s/x.cbz", Some("Le départ"), "04")]);
        let book = &library.series[0].books[0];
        assert_eq!(book.title, "Le départ");
        assert_eq!(book.number.as_ref().unwrap().value, "4");
        assert_eq!(book.pages, Some(10));
        assert_eq!(book.cover.as_deref(), Some(Path::new("/covers/1.jpg")));
    }

    fn read(mut book: StoredBook, share: f64, opened: i64) -> StoredBook {
        book.progress = Progress {
            share,
            finished: share >= 1.0,
            opened: Some(opened),
            ..Progress::default()
        };
        book
    }

    #[test]
    fn each_series_offers_the_book_to_go_on_with() {
        let library = library(vec![
            read(stored(1, "/l/a/1.cbz"), 1.0, 10),
            read(stored(2, "/l/a/2.cbz"), 0.4, 20),
            stored(3, "/l/a/3.cbz"),
            read(stored(4, "/l/b/1.cbz"), 1.0, 90),
            stored(5, "/l/b/2.cbz"),
            read(stored(6, "/l/c/1.cbz"), 1.0, 99),
            stored(7, "/l/d/1.cbz"),
        ]);
        let reading: Vec<_> = library.reading().iter().map(|book| book.id.0).collect();
        assert_eq!(reading, [5, 2], "c is over and d was never opened");
    }

    #[test]
    fn a_missing_file_is_stepped_over() {
        let mut missing = stored(2, "/l/a/2.cbz");
        missing.missing = true;
        let library = library(vec![
            read(stored(1, "/l/a/1.cbz"), 1.0, 10),
            missing,
            stored(3, "/l/a/3.cbz"),
        ]);
        assert_eq!(library.series[0].books[1].presence, Presence::Missing);
        let around = |id, forward| {
            let (book, left_out) = library.around(BookId(id), forward, |_| false);
            (book.map(|book| book.id.0), left_out.map(|book| book.id.0))
        };
        assert_eq!(around(1, true), (Some(3), Some(2)));
        assert_eq!(around(3, false), (Some(1), Some(2)));
        assert_eq!(around(3, true), (None, None));
        // The third one cannot be opened after all.
        let failed = library.around(BookId(1), true, |book| book.id == BookId(3));
        assert!(failed.0.is_none() && failed.1.unwrap().id == BookId(2));
        assert_eq!(library.reading()[0].id, BookId(3));
    }

    #[test]
    fn a_search_ignores_accents_and_looks_at_the_series_too() {
        let library = library(vec![
            stored(1, "/l/Les Élèves/Tome 1.cbz"),
            stored(2, "/l/Les Élèves/Tome 2.cbz"),
            stored(3, "/l/Eleven/Ch 1.cbz"),
        ]);
        let search = |query: &str| -> Vec<i64> {
            let found = library.search(query).into_iter();
            found.map(|(_, book)| book.id.0).collect()
        };
        assert_eq!(search("ELEVE"), [3, 1, 2]);
        assert_eq!(search("eleves 2"), [2]);
        assert_eq!(search("  "), [0; 0]);
        assert_eq!(search("rien"), [0; 0]);
    }

    #[test]
    fn a_book_opened_again_or_put_back_does_not_disturb_the_first_shelf() {
        let shelf = |change: &dyn Fn(&mut Vec<StoredBook>)| -> Vec<i64> {
            let mut books = vec![
                read(stored(1, "/l/a/1.cbz"), 1.0, 10),
                read(stored(2, "/l/a/2.cbz"), 1.0, 20),
                read(stored(3, "/l/a/3.cbz"), 0.4, 30),
                stored(4, "/l/a/4.cbz"),
            ];
            change(&mut books);
            let library = library(books);
            library.reading().iter().map(|book| book.id.0).collect()
        };
        assert_eq!(shelf(&|_| {}), [3]);
        let again = |share| {
            move |books: &mut Vec<StoredBook>| {
                books[0].progress.share = share;
                books[0].progress.opened = Some(99);
            }
        };
        assert_eq!(shelf(&again(0.1)), [3], "a look at the first chapter");
        assert_eq!(shelf(&again(0.6)), [1]);
        assert_eq!(shelf(&|books| books[2].progress.put_back = true), [0; 0]);
    }

    #[test]
    fn what_comes_before_a_book_can_be_marked_at_once() {
        let library = library(vec![
            read(stored(1, "/l/a/1.cbz"), 1.0, 10),
            stored(2, "/l/a/2.cbz"),
            stored(3, "/l/a/3.cbz"),
            stored(4, "/l/a/4.cbz"),
        ]);
        assert_eq!(library.unread_before(BookId(4)), [BookId(2), BookId(3)]);
        assert!(library.unread_before(BookId(99)).is_empty());
    }

    #[test]
    fn a_finished_book_starts_again_and_another_goes_on() {
        let place = Place {
            position: Position {
                page: 7,
                offset: 0.5,
            },
            checksum: Some(3),
            size: Some(9),
            around: Some("Le vent".into()),
        };
        let mut progress = Progress {
            place: place.clone(),
            share: 0.8,
            finished: true,
            opened: Some(1),
            ..Progress::default()
        };
        assert_eq!(progress.start(), place);
        assert!(progress.is_under_way());
        progress.share = 1.0;
        assert_eq!(progress.start(), Place::default());
        assert!(!Progress::read().is_under_way());
    }

    #[test]
    fn only_books_that_go_together_make_a_series_in_a_chosen_folder() {
        let library = library(vec![
            stored(1, "/l/Naruto 2.cbz"),
            stored(2, "/l/Naruto 10.cbz"),
            stored(3, "/l/NARUTO.cbr"),
            stored(4, "/l/Akira.cbz"),
            stored(5, "/l/[Équipe] Bleach T1.cbz"),
            stored(6, "/l/Bleach T2.cbz"),
            stored(7, "/l/2001 Nights.cbz"),
            stored(8, "/l/Série/Le départ.cbz"),
            stored(9, "/l/Série/Le retour.cbz"),
        ]);
        let names: Vec<_> = library
            .series
            .iter()
            .map(|series| (series.name.as_str(), ids(series)))
            .collect();
        assert_eq!(
            names,
            [
                ("2001 Nights", vec![7]),
                ("Akira", vec![4]),
                ("Bleach", vec![5, 6]),
                ("NARUTO", vec![3, 1, 2]),
                ("Série", vec![8, 9]),
            ]
        );
        let mut folders: Vec<_> = library.series.iter().map(|series| &series.folder).collect();
        folders.sort();
        folders.dedup();
        assert_eq!(
            folders.len(),
            5,
            "each has a name of its own for the choices"
        );
    }

    #[test]
    fn a_chosen_folder_of_numbers_is_one_series() {
        let library = library(vec![
            stored(1, "/l/01.cbz"),
            stored(2, "/l/02 - Le départ.cbz"),
            stored(3, "/l/Ch 3.cbz"),
        ]);
        assert_eq!(library.series.len(), 1);
        let series = &library.series[0];
        assert_eq!(
            (series.name.as_str(), series.folder.as_path()),
            ("l", Path::new("/l"))
        );
    }

    /// Version 0.1.0 had one choice for all that was right in a chosen folder.
    #[test]
    fn the_choices_made_for_a_whole_folder_go_to_what_it_became() {
        let strip = SeriesChoice {
            mode: Some(Mode::Strip),
            ..SeriesChoice::default()
        };
        let page = SeriesChoice {
            mode: Some(Mode::Page),
            ..SeriesChoice::default()
        };
        let choices = [("/l", strip), ("/l/Akira.cbz", page)];
        let choices = choices.map(|(folder, choice)| (PathBuf::from(folder), choice));
        let library = library_with(
            vec![
                stored(1, "/l/Akira.cbz"),
                stored(2, "/l/Naruto 1.cbz"),
                stored(3, "/l/Naruto 2.cbz"),
                stored(4, "/l/Série/1.cbz"),
            ],
            &choices.into(),
        );
        let modes: Vec<_> = library
            .series
            .iter()
            .map(|series| series.choice.mode)
            .collect();
        assert_eq!(modes, [Some(Mode::Page), Some(Mode::Strip), None]);
    }

    fn twin(id: i64, path: &str) -> StoredBook {
        StoredBook {
            pages_key: Some(7),
            ..stored(id, path)
        }
    }

    #[test]
    fn a_file_in_two_places_is_one_book_that_stands_with_its_series() {
        let mut gone = twin(2, "/l/a/2.cbz");
        gone.missing = true;
        gone.fingerprint = 2;
        let mut copy = twin(5, "/l/b/2.cbz");
        copy.fingerprint = 2;
        let library = library(vec![
            stored(1, "/l/a/1.cbz"),
            gone,
            stored(3, "/l/a/3.cbz"),
            twin(4, "/l/a/4.cbz"),
            copy,
            twin(6, "/l/b/4.cbz"),
        ]);
        assert_eq!(library.series.len(), 1);
        assert_eq!(ids(&library.series[0]), [1, 2, 3, 4]);
        let second = &library.series[0].books[1];
        assert_eq!(second.presence, Presence::Here);
        assert_eq!(second.path, Path::new("/l/b/2.cbz"), "what can be opened");
        assert_eq!(second.copies[0].path, Path::new("/l/a/2.cbz"));
        assert!(!second.copies[0].is_here);
        let fourth = &library.series[0].books[3];
        assert!(fourth.copies[0].is_here);
        // Both numbers of the database name it.
        assert_eq!(library.find(BookId(6)).unwrap().1, 3);
        assert_eq!(library.find(BookId(4)).unwrap().1, 3);
    }

    #[test]
    fn a_series_whose_folder_was_deleted_stands_where_its_copy_is() {
        let mut gone = twin(1, "/l/old/1.cbz");
        gone.missing = true;
        let library = library(vec![gone, twin(2, "/l/new/1.cbz")]);
        assert_eq!(library.series.len(), 1);
        assert_eq!(library.series[0].name, "new");
    }

    /// Version 0.1.0 gave each copy its own place.
    #[test]
    fn two_copies_show_what_was_read_last() {
        let one = read(twin(1, "/l/a/1.cbz"), 0.2, 10);
        let two = read(twin(2, "/l/b/1.cbz"), 0.7, 20);
        let library = library(vec![one, two]);
        assert_eq!(library.series[0].books[0].progress.share, 0.7);
    }

    #[test]
    fn a_book_that_comes_after_the_last_reading_is_new() {
        let at = |id, path, added| StoredBook {
            added,
            ..stored(id, path)
        };
        let library = library(vec![
            read(at(1, "/l/a/1.cbz", 5), 1.0, 100),
            at(2, "/l/a/2.cbz", 5),
            at(3, "/l/a/3.cbz", 200),
            read(at(4, "/l/a/4.cbz", 200), 0.1, 50),
            // Nobody has begun this one.
            at(5, "/l/b/1.cbz", 5),
            at(6, "/l/b/2.cbz", 900),
        ]);
        let new: Vec<i64> = library
            .series
            .iter()
            .flat_map(|series| &series.books)
            .filter(|book| book.is_new)
            .map(|book| book.id.0)
            .collect();
        assert_eq!(new, [3]);
    }

    #[test]
    fn series_with_a_number_in_their_name_stay_apart_in_a_chosen_folder() {
        let names = [
            "20th Century Boys 01",
            "20th Century Boys 02",
            "20th Century Boys 03",
            "7 Seeds - 01",
            "7 Seeds - 02",
            "Area 51 01",
            "Area 88 01",
            "Area 88 02",
            "Tower of God [S2] 001",
            "Tower of God [S2] 002",
            "001 - Solo Leveling",
            "002 - Solo Leveling",
            "001 - Autre",
        ];
        let books = names.iter().enumerate();
        let books = books.map(|(id, name)| stored(id as i64, &format!("/l/{name}.cbz")));
        let library = library(books.collect());
        let series: Vec<String> = library
            .series
            .iter()
            .map(|series| {
                let numbers = series.books.iter().filter_map(|book| book.number.as_ref());
                let numbers: Vec<&str> = numbers.map(|number| number.value.as_str()).collect();
                format!("{} {}", series.name, numbers.join(","))
            })
            .collect();
        assert_eq!(
            series,
            [
                "001 - Autre ",
                "7 Seeds 1,2",
                "20th Century Boys 1,2,3",
                "Area 51 01 ",
                "Area 88 1,2",
                "Solo Leveling 1,2",
                "Tower of God [S2] 1,2",
            ]
        );
    }

    #[test]
    fn a_folder_of_pictures_keeps_the_point_of_its_name() {
        let library = library(vec![stored(1, "/l/s/Ch 9.5"), stored(2, "/l/s/Ch 9.cbz")]);
        let books = &library.series[0].books;
        assert_eq!(books[1].title, "Ch 9.5");
        assert_eq!(books[1].number.as_ref().unwrap().value, "9.5");
    }
}
