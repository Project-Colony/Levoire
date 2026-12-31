//! What the library remembers, seen from the window: volumes, files that change
//! or go, copies, and what is read without a trace.

use super::*;
use crate::archive::tests::containers::{Cbt, rar};
use crate::archive::unpack;
use crate::i18n::t_with;
use crate::reader::{Mode, Position};

impl Bench {
    /// Whether these words are in the window.
    fn says(&self, words: &str) -> bool {
        self.ui().find(words).is_ok()
    }

    fn read(&mut self, name: &str, share: f64, page: usize) {
        let progress = Progress {
            place: super::page(page),
            share,
            finished: share >= 1.0,
            opened: Some(1_000),
            ..Progress::default()
        };
        let id = self.book(name).id;
        self.app.send(Command::SetProgress(vec![(id, progress)]));
        self.settle();
    }

    fn sizes(&self, name: &str) -> crate::library::KnownSizes {
        let (to, sizes) = mpsc::channel();
        let book = self.book(name).id;
        self.app.send(Command::TellSizes { book, to });
        sizes.recv().unwrap()
    }
}

/// A series of 60 chapters, the first 40 of them read.
fn long_series() -> Bench {
    let mut bench = Bench::new(Size::new(700.0, 560.0), true);
    for chapter in 1..=60 {
        bench.add(&format!("A/Ch {chapter}.cbz"), 1, (80, 200));
    }
    bench.send(Message::Refresh);
    bench.settle();
    let series = &bench.app.library().series[0];
    let read = series.books[..40].iter();
    let read: Vec<_> = read.map(|book| (book.id, Progress::read())).collect();
    bench.app.send(Command::SetProgress(read));
    bench.settle();
    bench
}

#[test]
fn a_volume_opens_with_enter_and_closes_with_escape() {
    let mut bench = long_series();
    bench.key(Named::ArrowRight);
    bench.key(Named::Home);
    let focus = bench.app.shelves.focus().cloned().unwrap();
    assert!(bench.app.shelves.volume_at(&focus).is_some());
    // The arrows pass over it at once, and come back.
    bench.key(Named::ArrowRight);
    let next = bench.app.shelves.focus().cloned().unwrap();
    assert!(bench.app.shelves.volume_at(&next).is_none());
    bench.key(Named::ArrowLeft);
    assert_eq!(bench.app.shelves.focus(), Some(&focus));

    bench.key(Named::Enter);
    bench.settle();
    assert!(!bench.app.is_reading() && bench.app.shelves.is_unbound());
    let books = &bench.app.library().series[0].books;
    let is_bound = |book: &Book| {
        let spot = Spot {
            shelf: focus.shelf.clone(),
            book: book.id,
        };
        bench.app.shelves.volume_at(&spot).is_some()
    };
    assert!(!books[..40].iter().any(is_bound), "each one shows");
    let first = bench.book("Ch 1.cbz").id;
    let opened = bench.app.shelves.focus().cloned().unwrap();
    assert_eq!(opened.book, first);
    assert!(bench.app.shelves.volume_at(&opened).is_none());

    bench.key(Named::Enter);
    bench.settle();
    assert_eq!(bench.reading(), "Ch 1");
    bench.key(Named::Escape);
    bench.settle();
    assert!(bench.app.shelves.is_unbound());
    bench.key(Named::Escape);
    assert!(!bench.app.shelves.is_unbound());
    // It was read last, so it is the one that shows now.
    assert!(bench.app.shelves.volume_at(&opened).is_none());
}

#[test]
fn a_search_finds_a_chapter_inside_a_volume() {
    let mut bench = long_series();
    bench.type_text("ch 3");
    bench.settle();
    let focus = bench.app.shelves.focus().cloned().unwrap();
    assert_eq!(focus.book, bench.book("Ch 3.cbz").id);
    assert!(bench.app.shelves.volume_at(&focus).is_none(), "it shows");
    bench.key(Named::Enter);
    bench.settle();
    assert_eq!(bench.reading(), "Ch 3");
}

#[test]
fn going_on_opens_the_last_book_at_its_page() {
    let mut bench = volumes();
    bench.read("Tome 2.cbz", 0.6, 5);
    let mut bench = bench.restart();
    bench.app.resume = true;
    bench.settle();
    assert_eq!(bench.reading(), "Tome 2");
    assert_eq!(bench.page_shown(), 5);

    // From a second launch, with the shelves in front.
    bench.key(Named::Escape);
    bench.settle();
    bench.send(Message::Request(Request::Resume));
    bench.settle();
    assert_eq!(bench.reading(), "Tome 2");
}

/// "Open with" and `levoire FILE` open books that are in none of the folders.
#[test]
fn going_on_opens_a_book_from_outside_of_the_folders_when_it_was_the_last_one() {
    let mut bench = volumes();
    bench.read("Tome 1.cbz", 0.2, 1);
    let outside = bench.folder.path().join("Dehors.cbz");
    pages(&[1, 2, 3, 4, 5, 6]).save(&outside);
    bench.send(Message::Request(Request::Open(outside.clone())));
    bench.settle();
    for _ in 0..3 {
        bench.key(Named::ArrowRight);
        bench.settle();
    }
    let page = bench.page_shown();
    assert!(page > 0);
    let resumed = |bench: &mut Bench| {
        bench.app.resume = true;
        bench.settle();
        (bench.reading().to_string(), bench.page_shown())
    };
    let mut bench = bench.restart();
    assert_eq!(resumed(&mut bench), ("Dehors".into(), page));
    // The shelves are for the books of the folders.
    bench.key(Named::Escape);
    bench.settle();
    assert_eq!(bench.app.library().last_read().unwrap().title, "Tome 1");

    // Without its file, the one before is the last.
    fs::remove_file(&outside).unwrap();
    let mut bench = bench.restart();
    assert_eq!(resumed(&mut bench), ("Tome 1".into(), 1));
}

#[test]
fn going_on_opens_a_book_from_outside_when_the_folders_have_none() {
    let mut bench = volumes();
    let outside = bench.folder.path().join("Dehors.cbz");
    pages(&[1, 2, 3, 4, 5, 6]).save(&outside);
    bench.send(Message::Request(Request::Open(outside)));
    bench.settle();
    let mut bench = bench.restart();
    bench.app.resume = true;
    bench.settle();
    assert_eq!(bench.reading(), "Dehors");
}

#[test]
fn going_on_without_a_book_says_so() {
    let mut bench = volumes();
    bench.send(Message::Request(Request::Resume));
    bench.settle();
    assert!(!bench.app.is_reading() && !bench.app.resume);
    assert!(bench.says(t("resume_nothing")));
}

#[test]
fn a_book_read_without_a_trace_leaves_none() {
    let mut bench = volumes();
    bench.read("Tome 1.cbz", 0.2, 1);
    let before = bench.book("Tome 1.cbz");
    let choice = bench.app.library().series[0].choice;
    bench.act_on("Tome 1.cbz", SheetAction::Secretly);
    assert_eq!((bench.reading(), bench.page_shown()), ("Tome 1", 1));
    for _ in 0..3 {
        bench.key(Named::ArrowRight);
        bench.settle();
    }
    assert_eq!(bench.page_shown(), 4);
    bench.press(Key::Character("d".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    assert!(bench.says(t("secret_no_bookmark")));
    bench.type_text("l");
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
    // Into the next book, which is read in the same way.
    bench.press(Key::Named(Named::PageDown), keyboard::Modifiers::COMMAND);
    bench.settle();
    assert_eq!(bench.reading(), "Tome 2");
    assert!(bench.app.reader.as_ref().unwrap().is_secret());
    bench.key(Named::Escape);
    bench.settle();

    let mut bench = bench.restart();
    bench.settle();
    assert_eq!(bench.book("Tome 1.cbz").progress, before.progress);
    assert_eq!(bench.book("Tome 2.cbz").progress, Progress::default());
    assert_eq!(bench.app.library().series[0].choice, choice);
    assert!(bench.bookmarks("Tome 1.cbz").is_empty());
    assert!(
        bench
            .sizes("Tome 2.cbz")
            .iter()
            .all(|(_, size)| size.is_none())
    );
    let beside = bench.app.reader.as_ref().unwrap();
    assert_eq!(
        beside.book().title,
        "Tome 1",
        "read before, and not secretly"
    );
    assert!(!beside.is_secret());
}

/// Pages of one book, each with a size that no other has.
fn pages(numbers: &[u32]) -> Cbz {
    let mut book = Cbz::new();
    for (index, number) in numbers.iter().enumerate() {
        let page = picture(300, 400 + number, ImageFormat::Png);
        book = book.file(&format!("{index:03}.png"), page);
    }
    book
}

#[test]
fn a_file_that_changed_opens_at_the_same_page_and_says_its_new_number() {
    let mut bench = volumes();
    let path = bench.books().join("B/Tome 1.cbz");
    pages(&[1, 2, 3, 4, 5, 6]).save(&path);
    bench.send(Message::Refresh);
    bench.settle();
    bench.act_on("Tome 1.cbz", SheetAction::Open);
    for _ in 0..3 {
        bench.key(Named::ArrowRight);
        bench.settle();
    }
    bench.key(Named::Escape);
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 3);

    pages(&[90, 91, 1, 2, 3, 4, 5, 6]).save(&path);
    let words = t_with("reading_moved", &[("was", "4"), ("is", "6")]);
    let mut bench = bench.restart();
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 5, "known before it is opened");
    bench.act_on("Tome 1.cbz", SheetAction::Open);
    assert_eq!(bench.page_shown(), 5);
    assert!(bench.says(&words));
    // Said once.
    bench.key(Named::ArrowRight);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    bench.act_on("Tome 1.cbz", SheetAction::Open);
    assert!(!bench.says(&words));
}

/// A folder of nine pages, read up to the seventh, where there is a bookmark. It
/// is extracted again, or copied slowly over itself: it lacks pages for a
/// moment, and nothing tells that they will come back.
fn half_a_folder() -> Bench {
    let mut bench = volumes();
    bench.write_pages(1..=9);
    bench.send(Message::Refresh);
    bench.settle();
    bench.act_on("Tome 3", SheetAction::Open);
    for _ in 0..6 {
        bench.key(Named::ArrowRight);
        bench.settle();
    }
    bench.press(Key::Character("d".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    for _ in 0..2 {
        bench.key(Named::Escape);
        bench.settle();
    }
    assert_eq!(bench.place_and_mark(), (6, 6));

    for number in 5..=9 {
        fs::remove_file(bench.page_file(number)).unwrap();
    }
    let mut bench = bench.restart();
    bench.settle();
    assert_eq!(bench.book("Tome 3").pages, Some(4));
    bench
}

impl Bench {
    fn page_file(&self, number: u32) -> PathBuf {
        self.books().join(format!("B/Tome 3/{number:03}.png"))
    }

    fn write_pages(&self, numbers: impl IntoIterator<Item = u32>) {
        fs::create_dir_all(self.books().join("B/Tome 3")).unwrap();
        for number in numbers {
            let page = picture(300, 400 + number, ImageFormat::Png);
            fs::write(self.page_file(number), page).unwrap();
        }
    }

    fn place_and_mark(&mut self) -> (usize, usize) {
        let mark = self.bookmarks("Tome 3")[0].place.position.page;
        (self.place("Tome 3"), mark)
    }

    /// Long enough for the place to be saved, and for a chapter that fits in the
    /// window to count as read.
    fn wait_a_while(&mut self) {
        self.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
        self.settle();
    }
}

#[test]
fn a_place_waits_for_the_pages_of_a_folder_to_be_back() {
    let bench = half_a_folder();
    // The book beside the shelves shows what there is.
    let beside = bench.app.reader.as_ref().unwrap();
    assert_eq!(beside.position().unwrap().page, 3);

    bench.write_pages(5..=9);
    let mut bench = bench.restart();
    bench.settle();
    assert_eq!(bench.place_and_mark(), (6, 6));
    bench.act_on("Tome 3", SheetAction::Open);
    assert_eq!(bench.page_shown(), 6);
    let words = t_with("reading_moved", &[("was", "7"), ("is", "7")]);
    assert!(!bench.says(&words));
}

/// It opens at the last page there is. That is no reason to call it read, nor to
/// forget the page where the reader was.
#[test]
fn looking_at_half_a_folder_loses_nothing() {
    let mut bench = half_a_folder();
    let before = bench.book("Tome 3").progress;
    bench.act_on("Tome 3", SheetAction::Open);
    assert_eq!(bench.page_shown(), 3);
    assert!(bench.says(&t_with("reading_beyond", &[("was", "7")])));
    bench.wait_a_while();
    bench.key(Named::Escape);
    bench.settle();
    let after = bench.book("Tome 3").progress;
    assert!(!after.finished && after.opened > before.opened);
    assert_eq!((after.place, after.share), (before.place, before.share));

    // The page keeps its name too: the others are not in the same place.
    fs::remove_file(bench.page_file(1)).unwrap();
    bench.write_pages(5..=9);
    let mut bench = bench.restart();
    bench.settle();
    assert_eq!(bench.place_and_mark(), (5, 5));

    // Someone who goes on reading has a new place.
    for number in 5..=9 {
        fs::remove_file(bench.page_file(number)).unwrap();
    }
    let mut bench = bench.restart();
    bench.settle();
    bench.act_on("Tome 3", SheetAction::Open);
    bench.key(Named::ArrowLeft);
    bench.settle();
    bench.wait_a_while();
    assert_eq!(bench.place("Tome 3"), 1);
}

#[test]
fn a_place_beyond_the_last_page_can_be_returned_to() {
    let mut bench = half_a_folder();
    bench.act_on("Tome 3", SheetAction::At(super::page(1)));
    assert_eq!(bench.page_shown(), 1);
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!(bench.page_shown(), 3);
}

#[test]
fn a_damaged_file_says_what_is_missing_and_is_never_finished_by_itself() {
    let mut bench = volumes();
    let whole = pages(&[1, 2, 3, 4, 5, 6, 7, 8]).bytes();
    let path = bench.books().join("B/Tome 1.cbz");
    fs::write(&path, &whole[..whole.len() / 2]).unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    let book = bench.book("Tome 1.cbz");
    let count = book.pages.unwrap();
    assert!(book.is_partial && count < 8, "{count}");

    bench.act_on("Tome 1.cbz", SheetAction::Open);
    assert!(bench.says(&wording::damage(count)));
    for _ in 0..count {
        bench.key(Named::ArrowRight);
        bench.settle();
    }
    assert_eq!(bench.reading(), "Tome 1");
    let name = wording::name(&book);
    let end = t_with("reading_chapter_damaged", &[("chapter", &name)]);
    assert!(bench.says(&end));
    assert!(!bench.says(&t_with("reading_chapter_read", &[("chapter", &name)])));
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();
    let progress = bench.book("Tome 1.cbz").progress;
    assert!(!progress.finished && progress.is_under_way());

    // The whole file takes its place, and the reading goes on.
    fs::write(&path, &whole).unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    let book = bench.book("Tome 1.cbz");
    assert_eq!((book.is_partial, book.pages), (false, Some(8)));
    bench.act_on("Tome 1.cbz", SheetAction::Open);
    assert_eq!(bench.page_shown(), count - 1);
    bench.key(Named::End);
    bench.settle();
    bench.key(Named::ArrowRight);
    bench.settle();
    assert!(bench.book("Tome 1.cbz").progress.finished);
}

#[test]
fn a_book_marked_as_read_gives_its_place_to_the_next_one() {
    let mut bench = volumes();
    bench.read("Tome 1.cbz", 0.9, 7);
    let reading = |bench: &Bench| -> Vec<String> {
        let reading = bench.app.library().reading().into_iter();
        reading.map(|book| book.title.clone()).collect()
    };
    bench.act_on("Tome 1.cbz", SheetAction::Read(true));
    assert_eq!(reading(&bench), ["Tome 2"]);

    bench.press(Key::Character("z".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    assert_eq!(
        (reading(&bench), bench.place("Tome 1.cbz")),
        (vec!["Tome 1".into()], 7)
    );
    // One that is under way can go back to the start at once.
    bench.act_on("Tome 1.cbz", SheetAction::Read(false));
    assert_eq!(bench.book("Tome 1.cbz").progress, Progress::default());
}

#[test]
fn the_pages_of_a_book_are_measured_once() {
    let mut bench = volumes();
    let count = |bench: &Bench| {
        let sizes = bench.sizes("Tome 1.cbz");
        sizes.iter().filter(|(_, size)| size.is_some()).count()
    };
    assert_eq!((bench.sizes("Tome 1.cbz").len(), count(&bench)), (9, 0));
    bench.act_on("Tome 1.cbz", SheetAction::Open);
    assert_eq!(count(&bench), 9);
    assert_eq!(bench.sizes("Tome 1.cbz")[3].1.unwrap().height, 423);
}

#[test]
fn a_series_that_is_gone_is_forgotten_at_once_and_comes_back_with_undo() {
    let mut bench = volumes();
    bench.read("Tome 1.cbz", 0.5, 2);
    bench.read("Tome 2.cbz", 1.0, 8);
    fs::remove_dir_all(bench.books().join("B")).unwrap();
    bench.add("Autre.cbz", 1, (80, 120));
    bench.send(Message::Refresh);
    bench.settle();
    let books = |bench: &Bench| {
        bench
            .app
            .library()
            .series
            .iter()
            .map(|s| s.books.len())
            .sum::<usize>()
    };
    assert_eq!(books(&bench), 3, "grey, and still there");

    bench.act_on("Tome 1.cbz", SheetAction::ForgetSeries);
    assert_eq!(books(&bench), 1);
    bench.press(Key::Character("z".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    assert_eq!((books(&bench), bench.place("Tome 1.cbz")), (3, 2));

    // Nothing can bring them back after the program closed.
    bench.act_on("Tome 1.cbz", SheetAction::ForgetSeries);
    let mut bench = bench.restart();
    bench.settle();
    assert_eq!(books(&bench), 1);
    for volume in 1..=2 {
        bench.add(&format!("B/Tome {volume}.cbz"), 9, (300, 420));
    }
    bench.send(Message::Refresh);
    bench.settle();
    assert_eq!(bench.book("Tome 1.cbz").progress, Progress::default());
}

#[test]
fn a_copy_is_shown_before_it_takes_the_place_of_the_library() {
    let mut bench = volumes();
    bench.read("Tome 1.cbz", 0.5, 4);
    // Closing makes the copy of the day.
    let mut bench = bench.restart();
    bench.settle();
    let copy = bench.folder.path().join("copy.db");
    bench.send(Message::Copies(CopiesMessage::SavePicked(Some(
        copy.clone(),
    ))));
    bench.settle();
    assert!(copy.exists());
    bench.act_on("Tome 1.cbz", SheetAction::Open);
    bench.key(Named::ArrowRight);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 5);

    bench.send(Message::TogglePreferences);
    bench.send(Message::Category(3));
    bench.send(Message::Copies(CopiesMessage::Choose));
    bench.settle();
    let Copies::Choosing(Some(copies)) = &bench.app.copies else {
        panic!("{:?}", bench.app.copies);
    };
    assert_eq!(copies.len(), 1, "the one of today");
    assert!(bench.app.library().last_copy.is_some());
    bench.send(Message::Copies(CopiesMessage::Picked(Some(copy))));
    bench.settle();
    let Copies::Chosen(facts) = &bench.app.copies else {
        panic!("{:?}", bench.app.copies);
    };
    assert_eq!((facts.books, facts.read), (2, 1));
    assert_eq!(bench.place("Tome 1.cbz"), 5, "nothing has changed yet");
    bench.key(Named::Escape);
    assert!(matches!(bench.app.copies, Copies::Closed) && bench.app.preferences_open);

    let facts = facts_of(&mut bench);
    bench.app.copies = Copies::Chosen(facts);
    bench.send(Message::Copies(CopiesMessage::Restore));
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 4);
    assert!(matches!(bench.app.copies, Copies::Closed));
    let beside = bench.app.reader.as_ref().unwrap();
    assert_eq!(
        beside.position().unwrap(),
        Position {
            page: 4,
            offset: 0.0
        }
    );
}

fn facts_of(bench: &mut Bench) -> crate::library::CopyFacts {
    let copy = bench.folder.path().join("copy.db");
    bench.send(Message::Copies(CopiesMessage::Look(copy)));
    bench.settle();
    match std::mem::take(&mut bench.app.copies) {
        Copies::Chosen(facts) => facts,
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_is_not_a_copy_is_said_and_changes_nothing() {
    let mut bench = volumes();
    bench.send(Message::Copies(CopiesMessage::Choose));
    let book = bench.books().join("B/Tome 1.cbz");
    bench.send(Message::Copies(CopiesMessage::Picked(Some(book))));
    bench.settle();
    assert!(bench.app.notice.as_ref().unwrap().is_bad);
    assert!(matches!(bench.app.copies, Copies::Choosing(Some(_))));
}

#[test]
fn every_kind_of_book_opens_and_is_read() {
    let mut bench = Bench::new(WINDOW, true);
    let page = |number: u32| picture(300, 420 + number, ImageFormat::Png);
    let folder = bench.books().join("Série/Ch 1");
    fs::create_dir_all(&folder).unwrap();
    let (mut tar, mut packed) = (Cbt::new(), Vec::new());
    for number in 0..3 {
        let name = format!("{number}.png");
        fs::write(folder.join(&name), page(number)).unwrap();
        tar = tar.file(&name, page(10 + number));
        packed.push((name, page(20 + number)));
    }
    let packed: Vec<(&str, &[u8])> = packed
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    fs::write(bench.books().join("Série/Ch 2.cbt"), tar.bytes()).unwrap();
    fs::write(bench.books().join("Série/Ch 3.cbr"), rar(&packed)).unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    let series = &bench.app.library().series[0];
    assert_eq!(series.books.len(), 3);

    let mut names = vec!["Ch 1", "Ch 2.cbt"];
    if unpack::is_possible() {
        names.push("Ch 3.cbr");
    } else {
        assert!(series.books[2].problem.is_some());
    }
    for name in names {
        assert_eq!(bench.book(name).pages, Some(3), "{name}");
        assert!(bench.book(name).cover.is_some(), "{name}");
        let task = bench.app.open(
            bench.book(name),
            SeriesChoice {
                mode: Some(Mode::Page),
                ..SeriesChoice::default()
            },
            None,
        );
        bench.begin(task);
        bench.settle();
        bench.key(Named::ArrowRight);
        bench.settle();
        assert_eq!(bench.page_shown(), 1, "{name}");
        bench.key(Named::Escape);
        bench.settle();
        assert_eq!(bench.place(name), 1, "{name}");
    }
}
