use super::*;
use crate::archive::tests::Cbz;
use crate::library::Presence;
use crate::picture::tests::page;
use crate::reader::Position;
use iced::futures::StreamExt;
use iced::futures::executor::block_on_stream;
use image::ImageFormat;
use tempfile::TempDir;

const TOO_LONG: Duration = Duration::from_secs(30);

/// A librarian over temporary folders, with its events.
struct Desk {
    librarian: Librarian,
    events: Receiver<Event>,
    folder: TempDir,
}

impl Desk {
    fn new() -> Self {
        Self::reopened(tempfile::tempdir().unwrap())
    }

    /// The program started again over the same files.
    fn reopened(folder: TempDir) -> Self {
        let (librarian, stream) = Librarian::start(Places {
            database: folder.path().join("data").join("library.db"),
            covers: folder.path().join("covers"),
        });
        let (sender, events) = mpsc::channel();
        thread::spawn(move || {
            block_on_stream(stream.boxed()).for_each(|event| {
                let _ = sender.send(event);
            });
        });
        fs::create_dir_all(folder.path().join("books")).unwrap();
        Self {
            librarian,
            events,
            folder,
        }
    }

    fn restart(self) -> Self {
        self.librarian.close();
        Self::reopened(self.folder)
    }

    fn books(&self) -> PathBuf {
        self.folder.path().join("books")
    }

    fn add(&self, name: &str, pages: u32) -> PathBuf {
        let path = self.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut book = Cbz::new().file("name.txt", name);
        for number in 0..pages {
            book = book.file(
                &format!("{number}.png"),
                page(20, 30 + number, ImageFormat::Png),
            );
        }
        book.save(&path)
    }

    fn use_books(&self) {
        self.librarian.send(Command::SetFolders(vec![self.books()]));
    }

    fn wait<T>(&self, mut wanted: impl FnMut(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + TOO_LONG;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left).expect("no such event came");
            if let Some(found) = wanted(event) {
                return found;
            }
        }
    }

    fn library(&self, wanted: impl Fn(&Library) -> bool) -> Arc<Library> {
        self.wait(|event| match event {
            Event::Library(library) if wanted(&library) => Some(library),
            _ => None,
        })
    }

    /// Waits until everything is found and examined.
    fn settled(&self) -> Arc<Library> {
        self.library(|library| !library.searching && library.to_examine == 0)
    }

    fn open(&self, path: PathBuf) -> Result<Book, BookError> {
        self.librarian.send(Command::Open(path));
        self.wait(|event| match event {
            Event::Opened { book, .. } => Some(Ok(*book)),
            Event::NotOpened { error, .. } => Some(Err(error)),
            _ => None,
        })
    }
}

fn paths(library: &Library) -> Vec<String> {
    library
        .series
        .iter()
        .flat_map(|series| &series.books)
        .map(|book| {
            let folder = book.path.parent().unwrap().file_name().unwrap();
            let name = book.path.file_name().unwrap();
            format!("{}/{}", folder.display(), name.display())
        })
        .collect()
}

fn at(page: usize) -> Place {
    Place {
        position: Position { page, offset: 0.5 },
        ..Place::default()
    }
}

#[test]
fn the_books_of_a_folder_appear_then_their_covers() {
    let desk = Desk::new();
    desk.add("a/10.cbz", 2);
    desk.add("a/9.cbz", 1);
    fs::write(desk.books().join("broken.cbz"), "not an archive").unwrap();
    fs::write(desk.books().join("other.pdf"), "").unwrap();
    desk.use_books();

    let library = desk.settled();
    assert_eq!(library.others, BTreeMap::from([("pdf", 1)]));
    assert_eq!(paths(&library), ["a/9.cbz", "a/10.cbz", "books/broken.cbz"]);
    let folder = &library.folders[0];
    assert!(folder.available && folder.watched);

    let tenth = &library.series[0].books[1];
    assert_eq!(tenth.pages, Some(2));
    assert!(tenth.cover.as_ref().unwrap().is_file());
    let broken = &library.series[1].books[0];
    assert_eq!(broken.problem, Some(BookError::Damaged));
    assert_eq!(broken.cover, None);
}

#[test]
fn a_place_in_a_book_survives_a_restart_and_a_move_made_meanwhile() {
    let desk = Desk::new();
    let path = desk.add("a/1.cbz", 5);
    desk.add("a/2.cbz", 5);
    desk.use_books();
    let library = desk.settled();
    let id = library.series[0].books[0].id;
    desk.librarian.send(Command::SetChoice {
        folder: desk.books().join("a"),
        choice: SeriesChoice {
            mode: Some(crate::reader::Mode::Strip),
            ..SeriesChoice::default()
        },
    });
    // Closed right after, as when the window is.
    desk.librarian.send(Command::SavePlace {
        book: id,
        place: at(3),
        share: 0.7,
        is_read: false,
        around: None,
    });

    let folder = desk.books();
    let desk = desk.restart();
    fs::create_dir(folder.join("b")).unwrap();
    fs::rename(path, folder.join("b").join("moved.cbz")).unwrap();
    desk.use_books();
    let library = desk.settled();

    assert_eq!(paths(&library), ["a/2.cbz", "b/moved.cbz"]);
    let (series, index) = library.find(id).unwrap();
    assert_eq!(series.name, "b");
    assert_eq!(series.books[index].progress.place, at(3));
    assert_eq!(series.choice.mode, Some(crate::reader::Mode::Strip));
    assert_eq!(library.reading()[0].id, id);
}

/// A tool that writes `ComicInfo.xml` rewrites the whole file.
#[test]
fn an_edited_book_keeps_its_place_and_shows_its_new_title() {
    let desk = Desk::new();
    let path = desk.add("a/1.cbz", 3);
    desk.use_books();
    let id = desk.settled().series[0].books[0].id;
    desk.librarian.send(Command::SavePlace {
        book: id,
        place: at(2),
        share: 0.9,
        is_read: false,
        around: None,
    });

    let mut book = Cbz::new().file(
        "ComicInfo.xml",
        "<ComicInfo><Title>Neuf</Title></ComicInfo>",
    );
    for number in 0..3 {
        let page = page(20, 30 + number, ImageFormat::Png);
        book = book.file(&format!("{number}.png"), page);
    }
    fs::remove_file(&path).unwrap();
    book.save(&path.with_file_name("neuf.cbz"));

    let library = desk.library(|library| library.series[0].books[0].title == "Neuf");
    assert_eq!(library.series[0].books.len(), 1);
    let book = &library.series[0].books[0];
    assert_eq!((book.id, book.progress.place), (id, at(2)));
}

#[test]
fn files_that_come_and_go_are_noticed() {
    let desk = Desk::new();
    let first = desk.add("a/1.cbz", 1);
    desk.use_books();
    let id = desk.settled().series[0].books[0].id;
    desk.librarian.send(Command::SavePlace {
        book: id,
        place: at(0),
        share: 0.5,
        is_read: false,
        around: None,
    });

    desk.add("new/b/2.cbz", 1);
    let library = desk.library(|library| library.series.len() == 2);
    assert_eq!(paths(&library), ["a/1.cbz", "b/2.cbz"]);

    let bytes = fs::read(&first).unwrap();
    fs::remove_file(&first).unwrap();
    let presence = |library: &Library| library.series[0].books[0].presence;
    let library = desk.library(|library| presence(library) == Presence::Missing);
    assert_eq!(library.series.len(), 2, "it stays on its shelf");

    let forget = |forgotten| {
        desk.librarian.send(Command::SetForgotten {
            books: vec![id],
            forgotten,
        });
    };
    forget(true);
    desk.library(|library| library.find(id).is_none());
    forget(false);
    desk.library(|library| library.find(id).is_some());

    forget(true);
    fs::write(&first, bytes).unwrap();
    desk.library(|library| library.find(id).is_some() && presence(library) == Presence::Here);
}

#[test]
fn an_unplugged_disk_keeps_its_books_until_it_is_back() {
    let desk = Desk::new();
    desk.add("a/1.cbz", 1);
    desk.use_books();
    desk.settled();

    let away = desk.folder.path().join("away");
    fs::rename(desk.books(), &away).unwrap();
    desk.librarian.send(Command::Refresh);
    let library = desk.library(|library| !library.searching && !library.folders[0].available);
    assert_eq!(paths(&library), ["a/1.cbz"]);
    assert_eq!(library.series[0].books[0].presence, Presence::Away);
    assert!(library.unreadable.is_empty(), "said by the folder already");

    fs::rename(&away, desk.books()).unwrap();
    let library = desk.library(|library| library.folders[0].available && !library.searching);
    assert_eq!(library.series[0].books[0].presence, Presence::Here);
    assert!(library.folders[0].watched);
}

#[test]
fn a_folder_taken_out_of_the_library_takes_its_books_but_not_the_places() {
    let desk = Desk::new();
    desk.add("a/1.cbz", 5);
    desk.use_books();
    let id = desk.settled().series[0].books[0].id;
    desk.librarian.send(Command::SavePlace {
        book: id,
        place: at(2),
        share: 0.5,
        is_read: false,
        around: None,
    });

    desk.librarian.send(Command::SetFolders(vec![]));
    desk.library(Library::is_empty);
    desk.use_books();
    let library = desk.library(|library| !library.is_empty());
    assert_eq!(library.series[0].books[0].progress.place, at(2));
}

#[test]
fn a_file_outside_the_library_keeps_its_place_too() {
    let desk = Desk::new();
    let path = desk.add("elsewhere/1.cbz", 5);

    let book = desk.open(path.clone()).unwrap();
    assert_eq!(book.title, "1");
    desk.librarian.send(Command::SavePlace {
        book: book.id,
        place: at(4),
        share: 0.9,
        is_read: false,
        around: None,
    });
    let moved = path.with_file_name("renamed.cbz");
    fs::rename(path, &moved).unwrap();
    let again = desk.open(moved.clone()).unwrap();
    assert_eq!((again.id, again.progress.place), (book.id, at(4)));

    let copy = moved.with_file_name("copy.cbz");
    fs::copy(&moved, &copy).unwrap();
    let copy = desk.open(copy).unwrap();
    assert_ne!(copy.id, book.id);
    assert_eq!(copy.progress.place, at(4), "the same book in another place");

    assert_eq!(
        desk.open(moved.with_file_name("none.cbz")),
        Err(BookError::Missing)
    );
    assert_eq!(
        desk.open(PathBuf::from("a.pdf")),
        Err(BookError::NotSupported)
    );
}

#[test]
fn bookmarks_are_answered_after_each_change() {
    let desk = Desk::new();
    let book = desk.open(desk.add("a/1.cbz", 5)).unwrap().id;
    let answer = |command| {
        desk.librarian.send(command);
        desk.wait(|event| match event {
            Event::Bookmarks { bookmarks, .. } => Some(bookmarks),
            _ => None,
        })
    };

    assert!(answer(Command::ListBookmarks(book)).is_empty());
    let marks = answer(Command::AddBookmark(
        book,
        crate::library::NewMark {
            place: at(1),
            note: "ici".into(),
            ..Default::default()
        },
    ));
    assert_eq!((marks.len(), marks[0].note.as_str()), (1, "ici"));
    let marks = answer(Command::SetNote {
        book,
        bookmark: marks[0].id,
        note: "là".into(),
    });
    assert_eq!(marks[0].note, "là");
    let marks = answer(Command::RemoveBookmark {
        book,
        bookmark: marks[0].id,
    });
    assert!(marks.is_empty());
}

#[test]
fn marking_as_read_can_be_undone() {
    let desk = Desk::new();
    desk.add("a/1.cbz", 5);
    desk.use_books();
    let id = desk.settled().series[0].books[0].id;
    desk.librarian.send(Command::SavePlace {
        book: id,
        place: at(2),
        share: 0.5,
        is_read: false,
        around: None,
    });
    let progress = |library: &Library| library.series[0].books[0].progress;
    let before = progress(&desk.library(|library| progress(library).share == 0.5));

    desk.librarian
        .send(Command::SetProgress(vec![(id, Progress::read())]));
    desk.library(|library| progress(library).finished);
    desk.librarian
        .send(Command::SetProgress(vec![(id, before)]));
    let library = desk.library(|library| !progress(library).finished);
    assert_eq!(progress(&library), before);
}

#[test]
fn deleted_covers_are_made_again() {
    let desk = Desk::new();
    desk.add("a/1.cbz", 1);
    desk.use_books();
    let cover = desk.settled().series[0].books[0].cover.clone().unwrap();
    let kept = cover.with_file_name("not a cover.txt");
    fs::write(&kept, "").unwrap();
    fs::write(&cover, "old").unwrap();

    desk.librarian.send(Command::ClearCovers);
    let is_new = || fs::read(&cover).is_ok_and(|cover| cover != b"old");
    desk.library(|library| library.to_examine == 0 && is_new());
    assert!(kept.exists());

    // The whole cache deleted between two starts.
    fs::remove_dir_all(cover.parent().unwrap()).unwrap();
    let desk = desk.restart();
    desk.use_books();
    desk.library(|library| !library.searching && library.to_examine == 0 && cover.exists());
}

/// Changing the folders during a search must not judge the new ones with what
/// was found in the old ones.
#[test]
fn quick_changes_of_folders_end_with_the_right_books() {
    let desk = Desk::new();
    for number in 0..200 {
        desk.add(&format!("a/{number}.cbz"), 1);
    }
    desk.add("b/1.cbz", 1);
    let (left, right) = (desk.books().join("a"), desk.books().join("b"));
    for _ in 0..10 {
        for folders in [vec![left.clone()], vec![right.clone()], vec![]] {
            desk.librarian.send(Command::SetFolders(folders));
        }
    }
    desk.librarian.send(Command::SetFolders(vec![left, right]));
    let library = desk.library(|library| {
        library.folders.len() == 2 && !library.searching && library.to_examine == 0
    });
    // Right in a chosen folder, a lone book has its own name.
    let counts = library.series.iter().map(|series| series.books.len());
    assert_eq!(counts.collect::<Vec<_>>(), [1, 200]);
}

#[test]
fn a_forgotten_book_comes_back_when_it_is_opened() {
    let desk = Desk::new();
    let path = desk.add("a/1.cbz", 2);
    desk.use_books();
    let id = desk.settled().series[0].books[0].id;
    let away = desk.folder.path().join("away");
    fs::rename(desk.books(), &away).unwrap();
    desk.librarian.send(Command::Refresh);
    desk.library(|library| !library.searching && !library.folders[0].available);
    desk.librarian.send(Command::SetForgotten {
        books: vec![id],
        forgotten: true,
    });
    desk.library(Library::is_empty);
    fs::rename(&away, desk.books()).unwrap();

    assert_eq!(desk.open(path).unwrap().id, id);
    desk.library(|library| library.find(id).is_some());
}

#[cfg(unix)]
#[test]
fn a_file_given_another_way_is_the_same_book() {
    let desk = Desk::new();
    let path = desk.add("a/1.cbz", 5);
    desk.use_books();
    let id = desk.settled().series[0].books[0].id;
    desk.librarian.send(Command::SavePlace {
        book: id,
        place: at(3),
        share: 0.6,
        is_read: false,
        around: None,
    });
    let link = desk.folder.path().join("link");
    std::os::unix::fs::symlink(desk.books(), &link).unwrap();
    for other in [desk.books().join("a/../a/1.cbz"), link.join("a/1.cbz")] {
        let book = desk.open(other).unwrap();
        assert_eq!((book.id, book.progress.place), (id, at(3)));
        assert_eq!(book.path, path);
    }
}

/// The file was opened by its real place, then its folder was added through a
/// link.
#[cfg(unix)]
#[test]
fn a_folder_reached_through_a_link_finds_the_places_of_its_books() {
    let desk = Desk::new();
    let book = desk.open(desk.add("a/1.cbz", 5)).unwrap().id;
    desk.librarian.send(Command::SavePlace {
        book,
        place: at(3),
        share: 0.6,
        is_read: false,
        around: None,
    });
    let link = desk.folder.path().join("link");
    std::os::unix::fs::symlink(desk.books(), &link).unwrap();
    desk.librarian.send(Command::SetFolders(vec![link]));
    let library = desk.library(|library| !library.is_empty() && !library.searching);
    let found = &library.series[0].books[0];
    assert_eq!((found.id, found.progress.place), (book, at(3)));
}

#[test]
fn a_search_asked_for_says_how_many_books_came_and_went() {
    let desk = Desk::new();
    let old = [desk.add("a/1.cbz", 1), desk.add("a/2.cbz", 2)];
    desk.use_books();
    desk.settled();
    desk.add("a/3.cbz", 3);
    for path in old {
        fs::remove_file(path).unwrap();
    }
    desk.librarian.send(Command::Refresh);
    let found = desk.wait(|event| match event {
        Event::Refreshed { new, gone } => Some((new, gone)),
        _ => None,
    });
    assert_eq!(found, (1, 2));
}
