//! Placing the books of the database in series, for the shelves.

use super::gaps::gaps;
use super::numbering::{self, Family, Kind, Number};
use super::store::StoredBook;
use super::{
    Book, Folder, Presence, Series, SeriesChoice, Skipped, Twin, examine, file_stem, natural,
};
use crate::archive;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A book of the database with its copies.
struct Entry {
    stored: StoredBook,
    /// The file to open. One of the copies, when the one that gives the book its
    /// place on the shelves is not there.
    file: PathBuf,
    presence: Presence,
    copies: Vec<Twin>,
}

/// The books of one series, before they are in order.
struct Group {
    folder: PathBuf,
    name: String,
    entries: Vec<Entry>,
    /// Where version 0.1.0 kept the choices for these books, when it was not
    /// `folder`.
    before: Option<PathBuf>,
}

/// What the reader chose for some series, besides how to show their pages.
#[derive(Debug, Default)]
pub struct Extras {
    /// The file of the chosen cover, with the colour of the spines.
    pub covers: HashMap<PathBuf, (PathBuf, Option<[u8; 3]>)>,
    pub skipped: HashMap<PathBuf, Vec<Skipped>>,
}

/// Arranges the books of the database for the shelves. Books outside of the
/// chosen folders are left out.
pub fn arrange(
    books: Vec<StoredBook>,
    folders: &[Folder],
    choices: &HashMap<PathBuf, SeriesChoice>,
    extras: &Extras,
    cover: impl Fn(&StoredBook) -> PathBuf,
) -> Vec<Series> {
    let in_library = |book: &StoredBook| {
        folders
            .iter()
            .any(|folder| book.path.starts_with(&folder.path))
    };
    let books: Vec<StoredBook> = books.into_iter().filter(in_library).collect();

    let mut series: Vec<Series> = groups(join_copies(books, folders), folders)
        .into_iter()
        .map(|group| {
            let before = group.before.as_ref();
            let choice = choices
                .get(&group.folder)
                .or_else(|| choices.get(before?))
                .copied();
            let mut books = arrange_books(group.entries, &cover);
            let chosen = extras.covers.get(&group.folder);
            if let Some((cover, colour)) = chosen {
                for book in &mut books {
                    book.cover = Some(cover.clone());
                    book.colour = *colour;
                }
            }
            Series {
                name: group.name,
                gaps: gaps(&books),
                books,
                choice: choice.unwrap_or_default(),
                skipped: extras
                    .skipped
                    .get(&group.folder)
                    .cloned()
                    .unwrap_or_default(),
                has_chosen_cover: chosen.is_some(),
                folder: group.folder,
            }
        })
        .collect();
    series.sort_by_cached_key(|series| (natural::key(&series.name), series.folder.clone()));
    series
}

/// One book apart from the library, with its number if its name has one.
pub fn alone(stored: StoredBook, cover: PathBuf) -> Book {
    let entry = Entry {
        file: stored.path.clone(),
        stored,
        presence: Presence::Here,
        copies: Vec::new(),
    };
    arrange_books(vec![entry], |_| cover.clone()).remove(0)
}

/// Files with the same contents are one book in several places. It stands where
/// its series still is.
fn join_copies(books: Vec<StoredBook>, folders: &[Folder]) -> Vec<Entry> {
    let presence = |book: &StoredBook| {
        let is_reachable = folders
            .iter()
            .any(|folder| folder.available && book.path.starts_with(&folder.path));
        match (is_reachable, book.missing) {
            (false, _) => Presence::Away,
            (true, true) => Presence::Missing,
            (true, false) => Presence::Here,
        }
    };
    let alive: HashSet<PathBuf> = books
        .iter()
        .filter(|book| !book.missing)
        .filter_map(|book| Some(book.path.parent()?.to_path_buf()))
        .collect();

    let mut entries = Vec::new();
    let mut copies: HashMap<(u64, u32, u64), Vec<StoredBook>> = HashMap::new();
    for book in books {
        if let Some(pages) = book.pages_key {
            let contents = (book.size, book.fingerprint, pages);
            copies.entry(contents).or_default().push(book);
        } else {
            entries.push(Entry {
                presence: presence(&book),
                file: book.path.clone(),
                stored: book,
                copies: Vec::new(),
            });
        }
    }
    for mut same in copies.into_values() {
        same.sort_by_key(|book| {
            let is_alive = book
                .path
                .parent()
                .is_some_and(|folder| alive.contains(folder));
            (!is_alive, book.id.0)
        });
        // Version 0.1.0 gave each copy a progress of its own.
        let progress = same.iter().map(|book| &book.progress);
        let progress = progress.max_by_key(|progress| progress.opened).cloned();
        let is_marked = same.iter().any(|book| book.is_marked);
        let finished_on = same.iter().find_map(|book| book.finished_on.clone());
        // What can be opened, or else where it was.
        let shown = same.iter().map(|book| (presence(book), book.path.clone()));
        let shown = shown.min_by_key(|(presence, _)| match presence {
            Presence::Here => 0,
            Presence::Away => 1,
            Presence::Missing => 2,
        });
        let twins = same.iter().map(|book| Twin {
            id: book.id,
            path: book.path.clone(),
            is_here: presence(book) == Presence::Here,
        });
        let twins: Vec<Twin> = twins.collect();
        let mut home = same.swap_remove(0);
        let (presence, file) = shown.unwrap_or((Presence::Missing, home.path.clone()));
        home.progress = progress.unwrap_or_default();
        home.is_marked = is_marked;
        home.finished_on = finished_on;
        entries.push(Entry {
            copies: twins.into_iter().filter(|twin| twin.path != file).collect(),
            stored: home,
            file,
            presence,
        });
    }
    entries
}

/// Whether it is a novel. Its file says it once it was read, and its name before.
fn is_novel(stored: &StoredBook) -> bool {
    match &stored.facts {
        Some(Ok(facts)) => facts.letters.is_some(),
        _ => archive::is_novel(&stored.path),
    }
}

/// Puts the books of a folder together. Right in a chosen folder, only the names
/// can say which ones go together.
fn groups(entries: Vec<Entry>, folders: &[Folder]) -> Vec<Group> {
    let (novels, comics): (Vec<Entry>, Vec<Entry>) = entries
        .into_iter()
        .partition(|entry| is_novel(&entry.stored) || archive::is_document(&entry.stored.path));
    let mut groups = novel_series(novels, folders);
    for (folder, entries) in by_folder(comics) {
        if folders.iter().any(|chosen| chosen.path == folder) {
            groups.extend(families(&folder, entries));
        } else {
            groups.push(Group {
                name: name_of(&folder),
                folder,
                entries,
                before: None,
            });
        }
    }
    groups
}

fn by_folder(entries: Vec<Entry>) -> HashMap<PathBuf, Vec<Entry>> {
    let mut by_folder = HashMap::<PathBuf, Vec<Entry>>::new();
    for entry in entries {
        if let Some(folder) = entry.stored.path.parent() {
            by_folder
                .entry(folder.to_path_buf())
                .or_default()
                .push(entry);
        }
    }
    by_folder
}

/// The novels and the documents of a folder are not chapters: each is a book on its own, unless
/// several name the same series, or have the same name with another number.
fn novel_series(novels: Vec<Entry>, folders: &[Folder]) -> Vec<Group> {
    // A series can be in several folders, one for each book.
    let mut named: HashMap<(PathBuf, String), Vec<Entry>> = HashMap::new();
    let mut others = Vec::new();
    for entry in novels {
        let facts = entry
            .stored
            .facts
            .as_ref()
            .and_then(|facts| facts.as_ref().ok());
        let series = facts.filter(|facts| facts.volume.is_some());
        let series = series.and_then(|facts| facts.series.as_deref());
        let chosen = folders.iter().map(|folder| &folder.path);
        let chosen = chosen.filter(|folder| entry.stored.path.starts_with(folder));
        match (series, chosen.min_by_key(|folder| folder.as_os_str().len())) {
            (Some(series), Some(folder)) => named
                .entry((folder.clone(), natural::fold(series)))
                .or_default()
                .push(entry),
            _ => others.push(entry),
        }
    }

    let mut groups = Vec::new();
    for ((folder, key), entries) in named {
        if entries.len() < 2 {
            others.extend(entries);
            continue;
        }
        let names = entries.iter().filter_map(|entry| {
            let facts = entry.stored.facts.as_ref()?.as_ref().ok()?;
            facts.series.clone()
        });
        groups.push(Group {
            folder: family_folder(&folder, &format!("{key}\u{1}")),
            name: names.min().unwrap_or_default(),
            entries,
            before: None,
        });
    }
    for (folder, entries) in by_folder(others) {
        for group in families(&folder, entries) {
            // Names that are only numbers are titles: "1984", "2001".
            let is_series = group.folder != folder && has_numbers_of_its_own(&group.entries);
            if is_series || group.entries.len() == 1 {
                groups.push(group);
            } else {
                groups.extend(
                    group
                        .entries
                        .into_iter()
                        .map(|entry| on_its_own(entry, None)),
                );
            }
        }
    }
    groups
}

/// Whether each of these books has another number than the others.
fn has_numbers_of_its_own(entries: &[Entry]) -> bool {
    let stems = entries.iter().map(|entry| file_stem(&entry.stored.path));
    let stems: Vec<String> = stems.collect();
    let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
    let mut known = HashSet::new();
    let mut numbers = numbering::numbers(&stems).into_iter();
    numbers.all(|number| number.is_some_and(|number| known.insert(number.value)))
}

fn on_its_own(entry: Entry, before: Option<PathBuf>) -> Group {
    Group {
        folder: entry.stored.path.clone(),
        name: file_stem(&entry.stored.path),
        entries: vec![entry],
        before,
    }
}

fn name_of(folder: &Path) -> String {
    folder
        .file_name()
        .unwrap_or(folder.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// What stands for the folder of a series right in a chosen folder. No file can
/// have this name, so it is never that of a real one.
pub fn family_folder(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{key}\0"))
}

/// The series that the names of the books right in a chosen folder make, and
/// the books that are on their own.
fn families(folder: &Path, entries: Vec<Entry>) -> Vec<Group> {
    let mut families: HashMap<String, (Vec<Family>, Vec<Entry>)> = HashMap::new();
    let stems = entries.iter().map(|entry| file_stem(&entry.stored.path));
    let stems: Vec<String> = stems.collect();
    let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
    for (entry, family) in entries.into_iter().zip(numbering::families(&stems)) {
        let (names, entries) = families.entry(family.key.clone()).or_default();
        names.push(family);
        entries.push(entry);
    }
    let mut groups = Vec::new();
    for (key, (names, entries)) in families {
        let is_series = entries.len() > 1 && names.iter().any(|family| family.is_numbered);
        if !is_series {
            let before = Some(folder.to_path_buf());
            let alone = entries.into_iter();
            groups.extend(alone.map(|entry| on_its_own(entry, before.clone())));
        } else if key.is_empty() {
            // Names that are only numbers: the folder is the series.
            groups.push(Group {
                folder: folder.to_path_buf(),
                name: name_of(folder),
                entries,
                before: None,
            });
        } else {
            let words = names.into_iter().map(|family| family.words).min();
            groups.push(Group {
                folder: family_folder(folder, &key),
                name: words.unwrap_or_default(),
                entries,
                before: Some(folder.to_path_buf()),
            });
        }
    }
    groups
}

fn arrange_books(mut entries: Vec<Entry>, cover: impl Fn(&StoredBook) -> PathBuf) -> Vec<Book> {
    entries.sort_by_cached_key(|entry| {
        let name = natural::key(&file_stem(&entry.stored.path));
        (name, entry.stored.id.0)
    });

    let stems = entries.iter().map(|entry| file_stem(&entry.stored.path));
    let stems: Vec<String> = stems.collect();
    let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
    let numbers = numbering::numbers(&stems);
    let opened = entries.iter().map(|entry| entry.stored.progress.opened);
    let last_opened = opened.max().flatten();

    let mut books: Vec<Book> = entries
        .into_iter()
        .zip(numbers)
        .zip(stems)
        .map(|((entry, number), stem)| {
            let cover = cover(&entry.stored);
            let progress = &entry.stored.progress;
            let is_untouched = progress.opened.is_none() && !progress.finished;
            let is_new = is_untouched && last_opened.is_some_and(|last| entry.stored.added > last);
            Book {
                is_new,
                ..book(entry, number, stem, cover)
            }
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

fn book(entry: Entry, number: Option<Number>, stem: &str, cover: PathBuf) -> Book {
    let is_novel = is_novel(&entry.stored);
    let Entry {
        stored,
        file,
        presence,
        copies,
    } = entry;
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
            volume: facts.number.as_ref().and(facts.volume.clone()),
            declared: true,
        })
    });
    let has_cover = facts.as_ref().is_some_and(|facts| facts.cover);

    Book {
        id: stored.id,
        is_novel,
        is_document: archive::is_document(&stored.path),
        letters: facts.as_ref().and_then(|facts| facts.letters),
        author: facts.as_ref().and_then(|facts| facts.author.clone()),
        fingerprint: stored.fingerprint,
        title: facts
            .as_ref()
            .and_then(|facts| facts.title.clone())
            .unwrap_or_else(|| stem.to_string()),
        path: file,
        number: declared.or(number),
        colour: facts.as_ref().and_then(|facts| facts.colour),
        is_partial: facts.as_ref().is_some_and(|facts| facts.is_partial),
        pages: facts.map(|facts| facts.pages),
        problem,
        presence,
        small_pages: examine::small_pages_path(&cover),
        cover: has_cover.then_some(cover),
        progress: stored.progress,
        finished_on: stored.finished_on,
        is_new: false,
        is_marked: stored.is_marked,
        is_shifted: stored.is_shifted,
        copies,
    }
}
