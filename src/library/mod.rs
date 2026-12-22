//! The library: the books of the chosen folders, arranged in series.

mod colour;
mod examine;
mod librarian;
pub mod natural;
mod numbering;
mod scan;
mod store;
mod watch;

pub use librarian::{Command, Event, Librarian, Places};
pub use numbering::{Kind, Number};

use crate::archive::BookError;
use crate::reader::{Direction, Fit, Mode, Position};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use store::StoredBook;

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

/// The books of one folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub folder: PathBuf,
    pub name: String,
    /// In reading order. There is always at least one.
    pub books: Vec<Book>,
    pub choice: SeriesChoice,
}

/// What the user chose for a series, over what the files suggest.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SeriesChoice {
    pub mode: Option<Mode>,
    pub direction: Option<Direction>,
    pub fit: Option<Fit>,
    /// The zoom of a strip. The one of a page is not kept.
    pub strip_zoom: Option<f64>,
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
    /// From `ComicInfo.xml`, or the name of the file.
    pub title: String,
    pub number: Option<Number>,
    /// `None` until the book has been examined, or when it has a problem.
    pub pages: Option<usize>,
    /// Why it cannot be read, when it cannot.
    pub problem: Option<BookError>,
    /// A book that is not here stays on its shelf, with all that is known of
    /// it, until its file is back or the user forgets it.
    pub presence: Presence,
    pub cover: Option<PathBuf>,
    /// The colour of its spine, dark enough for white text. `None` when the
    /// cover has no colours, or was not read yet.
    pub colour: Option<[u8; 3]>,
    pub progress: Progress,
    /// When it was first seen, in milliseconds since 1970.
    pub added: i64,
}

/// What the reader did with a book. The default is a book never opened.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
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
}

/// A saved position, with what finds it again in another version of the file.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub position: Position,
    /// [`crate::archive::Archive::page_checksum`] of the page.
    pub checksum: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub id: BookmarkId,
    pub place: Place,
    /// Can be empty.
    pub note: String,
    pub created: i64,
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
            self.place
        }
    }
}

impl Series {
    pub fn is_alone(&self) -> bool {
        self.books.len() == 1
    }
}

impl Library {
    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// A book with its series and its place in it.
    pub fn find(&self, id: BookId) -> Option<(&Series, usize)> {
        self.series.iter().find_map(|series| {
            let index = series.books.iter().position(|book| book.id == id)?;
            Some((series, index))
        })
    }

    /// The next book of the series that can be read, or the previous one. The
    /// second is the first one that had to be stepped over because it cannot.
    pub fn around(&self, id: BookId, forward: bool) -> (Option<&Book>, Option<&Book>) {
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
            let can_be_read = book.presence == Presence::Here && book.problem.is_none();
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
        reading.into_iter().map(|(_, book)| book).collect()
    }

    /// The books whose title, or the name of their series, holds every word of
    /// `query`, whatever the accents and capitals.
    pub fn search(&self, query: &str) -> Vec<&Book> {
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
                series.books.iter().filter(move |book| {
                    let title = natural::fold(&book.title);
                    let file = natural::fold(&file_stem(&book.path));
                    words.iter().all(|word| {
                        name.contains(word) || title.contains(word) || file.contains(word)
                    })
                })
            })
            .collect()
    }
}

/// Arranges the books of the database for the shelves. Books outside of the
/// chosen folders are left out.
fn arrange(
    books: Vec<StoredBook>,
    folders: &[Folder],
    choice: impl Fn(&Path) -> SeriesChoice,
    cover: impl Fn(&StoredBook) -> PathBuf,
) -> Vec<Series> {
    let mut by_folder = HashMap::<PathBuf, Vec<StoredBook>>::new();
    for book in books {
        let in_library = folders
            .iter()
            .any(|folder| book.path.starts_with(&folder.path));
        if in_library && let Some(folder) = book.path.parent() {
            by_folder
                .entry(folder.to_path_buf())
                .or_default()
                .push(book);
        }
    }

    let mut series: Vec<Series> = by_folder
        .into_iter()
        .map(|(folder, books)| Series {
            name: folder
                .file_name()
                .unwrap_or(folder.as_os_str())
                .to_string_lossy()
                .into_owned(),
            books: arrange_books(books, folders, &cover),
            choice: choice(&folder),
            folder,
        })
        .collect();
    series.sort_by_cached_key(|series| (natural::key(&series.name), series.folder.clone()));
    series
}

fn arrange_books(
    mut books: Vec<StoredBook>,
    folders: &[Folder],
    cover: impl Fn(&StoredBook) -> PathBuf,
) -> Vec<Book> {
    books.sort_by_cached_key(|book| natural::key(&file_stem(&book.path)));

    let stems: Vec<String> = books.iter().map(|book| file_stem(&book.path)).collect();
    let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
    let numbers = numbering::numbers(&stems);

    let mut books: Vec<Book> = books
        .into_iter()
        .zip(numbers)
        .zip(stems)
        .map(|((stored, number), stem)| {
            let cover = cover(&stored);
            let is_away = !folders
                .iter()
                .any(|folder| folder.available && stored.path.starts_with(&folder.path));
            let presence = match (is_away, stored.missing) {
                (true, _) => Presence::Away,
                (false, true) => Presence::Missing,
                (false, false) => Presence::Here,
            };
            book(stored, number, stem, presence, cover)
        })
        .collect();

    // The order of the names is the right one, unless every book has a number
    // of its own that says otherwise: some names start with the translator.
    let numbers: Option<Vec<natural::Key>> = books
        .iter()
        .map(|book| {
            let number = book.number.as_ref()?;
            (number.declared || number.kind != Kind::Unknown).then(|| natural::key(&number.value))
        })
        .collect();
    if let Some(mut numbers) = numbers {
        numbers.sort();
        if numbers.windows(2).all(|pair| pair[0] != pair[1]) {
            books.sort_by_cached_key(|book| {
                book.number
                    .as_ref()
                    .map(|number| natural::key(&number.value))
            });
        }
    }
    books
}

fn book(
    stored: StoredBook,
    number: Option<Number>,
    stem: &str,
    presence: Presence,
    cover: PathBuf,
) -> Book {
    let (facts, problem) = match stored.facts {
        Some(Ok(facts)) => (Some(facts), None),
        Some(Err(problem)) => (None, Some(problem)),
        None => (None, None),
    };
    let declared = facts.as_ref().and_then(|facts| {
        let (kind, value) = match (&facts.number, &facts.volume) {
            (Some(number), _) => (Kind::Chapter, number),
            (None, volume) => (Kind::Volume, volume.as_ref()?),
        };
        Some(Number {
            // An album without chapters often has its number there.
            kind: match &number {
                Some(from_name) if from_name.kind != Kind::Unknown => from_name.kind,
                _ => kind,
            },
            value: numbering::tidy(value),
            declared: true,
        })
    });
    let has_cover = facts.as_ref().is_some_and(|facts| facts.cover);

    Book {
        id: stored.id,
        title: facts
            .as_ref()
            .and_then(|facts| facts.title.clone())
            .unwrap_or_else(|| stem.to_string()),
        path: stored.path,
        number: declared.or(number),
        colour: facts.as_ref().and_then(|facts| facts.colour),
        pages: facts.map(|facts| facts.pages),
        problem,
        presence,
        cover: has_cover.then_some(cover),
        progress: stored.progress,
        added: stored.added,
    }
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::examine::Facts;
    use super::*;

    fn stored(id: i64, path: &str) -> StoredBook {
        StoredBook {
            id: BookId(id),
            path: path.into(),
            size: 1,
            fingerprint: 1,
            missing: false,
            added: 0,
            facts: None,
            progress: Progress::default(),
        }
    }

    fn with_info(id: i64, path: &str, title: Option<&str>, number: &str) -> StoredBook {
        StoredBook {
            facts: Some(Ok(Facts {
                pages: 10,
                title: title.map(String::from),
                number: Some(number.into()),
                volume: None,
                cover: true,
                colour: Some([1, 2, 3]),
            })),
            ..stored(id, path)
        }
    }

    fn library(books: Vec<StoredBook>) -> Library {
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
            series: arrange(
                books,
                &folders,
                |_| SeriesChoice::default(),
                |book| format!("/covers/{}.jpg", book.id.0).into(),
            ),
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
                ("B 2", vec![5]),
                ("B 10", vec![6]),
                ("l", vec![4]),
                ("Série A", vec![2, 3, 1]),
            ]
        );
        let values: Vec<_> = library.series[3]
            .books
            .iter()
            .map(|book| book.number.as_ref().unwrap().value.as_str())
            .collect();
        assert_eq!(values, ["9", "9.5", "10"]);
        assert_eq!(library.series[0].books[0].presence, Presence::Away);
        assert_eq!(library.series[2].books[0].presence, Presence::Here);
        assert_eq!(library.series[2].books[0].title, "Akira");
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
            let (book, left_out) = library.around(BookId(id), forward);
            (book.map(|book| book.id.0), left_out.map(|book| book.id.0))
        };
        assert_eq!(around(1, true), (Some(3), Some(2)));
        assert_eq!(around(3, false), (Some(1), Some(2)));
        assert_eq!(around(3, true), (None, None));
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
            library.search(query).iter().map(|book| book.id.0).collect()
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
        };
        let mut progress = Progress {
            place,
            share: 0.8,
            finished: true,
            opened: Some(1),
            put_back: false,
        };
        assert_eq!(progress.start(), place);
        assert!(progress.is_under_way());
        progress.share = 1.0;
        assert_eq!(progress.start(), Place::default());
        assert!(!Progress::read().is_under_way());
    }
}
