//! Documents in pages, from the shelves to the last page, with real files and the
//! real process that reads them.

use super::*;
use crate::archive::BookError;
use crate::pdf::{LOCKED, Paper, deadly};
use crate::reader::Position;
use crate::shelves::Shelf;
use iced::keyboard::Modifiers;

/// A page with so many lines, all different.
fn page_of(paper: Paper, number: usize, more: &str) -> Paper {
    let lines: Vec<String> = (0..40)
        .map(|line| format!("Page {number}, line {line}: the rain fell on the roofs."))
        .collect();
    let lines: Vec<(u32, u32, &str)> = (0..)
        .zip(&lines)
        .map(|(rank, words)| (60, 760 - rank * 17, words.as_str()))
        .collect();
    paper.text(&lines, more)
}

fn document(pages: usize) -> Paper {
    (1..=pages).fold(Paper::default(), |paper, number| page_of(paper, number, ""))
}

/// With contents and a link: from the first page to the middle of the fourth.
fn with_contents() -> Paper {
    let mut paper = Paper::default();
    // The pages are objects 7, 9, 11...
    let entry = |name: &str, page: usize, next: &str| {
        format!(
            "<< /Title ({name}) /Dest [{} 0 R /XYZ 0 842 0] {next} >>",
            5 + 2 * page
        )
    };
    paper.object(entry("Start", 1, "/Next 4 0 R"));
    paper.object(entry("Middle", 3, "/Next 5 0 R"));
    paper.object(entry("End", 5, ""));
    let link = "/Annots [<< /Subtype /Link /Rect [0 0 595 842] /Dest [13 0 R /XYZ 0 421 0] >>]";
    let paper = (1..=5).fold(paper, |paper, number| {
        page_of(paper, number, if number == 1 { link } else { "" })
    });
    paper.root("/Outlines << /First 3 0 R >>")
}

impl Bench {
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn with(name: &str, bytes: &[u8]) -> Self {
        let mut bench = Self::new(WINDOW, true);
        bench.write(name, bytes);
        bench.send(Message::Refresh);
        bench.settle();
        bench
    }

    fn word_said(&self) -> String {
        self.app.reader.as_ref().unwrap().word_said()
    }

    /// Until something is so, for what comes from outside of the program.
    fn wait_until(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !is_so(self) {
            assert!(start.elapsed() < Duration::from_secs(60), "never: {what}");
            self.settle_for(2);
        }
    }
}

#[test]
fn a_document_is_read_from_its_first_page_to_its_last_one() {
    let mut bench = Bench::with("Notice.pdf", &document(3).bytes());
    let book = bench.book("Notice.pdf");
    assert!(book.is_document && !book.is_novel && book.problem.is_none());
    assert_eq!((book.pages, book.title.as_str()), (Some(3), "Notice"));
    assert!(book.cover.is_some());
    bench.send(Message::Shelves(shelves::Message::Press(Target::Name(
        Shelf::Documents(PathBuf::new()),
    ))));
    assert!(bench.app.shelves.opened().is_some(), "they have a shelf");
    bench.send(Message::AllShelves);
    bench.settle();

    bench.open_first();
    assert!(bench.reader().is_strip(), "text goes on from page to page");
    let mut last = bench.position();
    for _ in 0..40 {
        bench.key(Named::Space);
        bench.settle_for(2);
        if !bench.app.is_reading() {
            break;
        }
        let place = bench.position();
        assert!((place.page, place.offset) >= (last.page, last.offset));
        last = place;
    }
    assert_eq!(last.page, 2);
    bench.settle();
    assert!(bench.book("Notice.pdf").progress.finished);
}

#[test]
fn slides_are_shown_one_by_one() {
    let slides = (0..4).fold(Paper::default(), |paper, _| {
        paper.page((960, 540), "0 0 1 rg 100 100 200 200 re f", "", "")
    });
    let mut bench = Bench::with("Slides.pdf", &slides.bytes());
    bench.open_first();
    assert!(!bench.reader().is_strip());
    bench.key(Named::ArrowRight);
    bench.settle();
    assert_eq!(bench.position().page, 1);
}

#[test]
fn a_search_shows_each_place_and_keeps_the_one_of_the_reading() {
    let mut bench = Bench::with("Notice.pdf", &document(9).bytes());
    bench.open_first();
    bench.key(Named::Space);
    bench.settle();
    let here = bench.position();

    bench.strike("f", Modifiers::COMMAND);
    bench.type_in_panel("page 7, LINE 3");
    // "line 3" and "line 30" to "line 39".
    bench.wait_until("found", |bench| bench.reader().find_state() == "1 / 11");
    // With a few lines above it, which are the end of the page before.
    let there = bench.position();
    assert!(there.page == 5 && there.offset > 0.5, "{there:?}");
    bench.key(Named::F3);
    bench.settle();
    assert_eq!(bench.reader().find_state(), "2 / 11");
    bench.type_in_panel("nowhere");
    let absent = t("novel_not_found");
    bench.wait_until("not found", |bench| bench.reader().find_state() == absent);

    // Closed there: the place is still the one of the reading.
    bench.close_the_book();
    bench.settle();
    let kept = bench.book("Notice.pdf").progress.place.position;
    assert_eq!(kept, here);
    assert_eq!(bench.position(), here, "beside the shelves too");
    let notice = bench.app.notice.as_ref().unwrap();
    assert_eq!(notice.undo, Some("place_keep_other"));
    bench.send(Message::Undo);
    bench.settle();
    let moved = bench.book("Notice.pdf").progress.place.position;
    assert_eq!(moved.page, 6, "the button keeps the other place");

    // Reading on from the place found makes it the one of the reading.
    bench.open_first();
    bench.strike("f", Modifiers::COMMAND);
    bench.type_in_panel("Page 2, line 5:");
    bench.wait_until("found", |bench| bench.reader().find_state() == "1 / 1");
    bench.key(Named::Escape);
    for _ in 0..3 {
        bench.key(Named::Space);
        bench.settle();
    }
    let there = bench.position();
    bench.close_the_book();
    bench.settle();
    assert_eq!(bench.book("Notice.pdf").progress.place.position, there);
}

#[test]
fn a_document_made_of_pictures_says_that_it_has_no_words() {
    let scan = Paper::default().page((595, 842), "50 50 400 700 re f", "", "");
    let mut bench = Bench::with("Scan.pdf", &scan.bytes());
    bench.open_first();
    bench.strike("/", Modifiers::empty());
    bench.type_in_panel("word");
    let words = t("document_no_words");
    bench.wait_until("said", |bench| bench.reader().find_state() == words);
}

#[test]
fn the_contents_and_the_links_are_one_step_back_away() {
    let mut bench = Bench::with("Notice.pdf", &with_contents().bytes());
    bench.open_first();
    let start = bench.position();
    bench.strike("c", Modifiers::empty());
    let mut ui = bench.ui();
    ui.find("Middle").expect("the contents are listed");
    drop(ui);
    bench.act(Action::GoTo(Position {
        page: 2,
        offset: 0.0,
    }));
    assert_eq!(
        bench.position(),
        Position {
            page: 2,
            offset: 0.0
        }
    );
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!(bench.position(), start);

    // The whole first page is a link, under the pointer and for the keys.
    let middle = Point::new(WINDOW.width / 2.0, WINDOW.height / 2.0);
    bench.point(middle, []);
    bench.settle();
    assert_eq!(
        bench.reader().peek_page(),
        Some(3),
        "it shows before the click"
    );
    bench.click(middle);
    bench.settle();
    let there = bench.position();
    assert_eq!(there.page, 3);
    assert!((there.offset - 0.5).abs() < 0.01);
    bench.key(Named::Backspace);
    bench.settle();
    bench.strike("n", Modifiers::empty());
    bench.key(Named::Enter);
    bench.settle();
    assert_eq!(bench.position(), there);
}

#[test]
fn a_password_is_asked_for_each_time_and_leaves_no_picture() {
    let mut bench = Bench::with("Secret.pdf", LOCKED);
    let book = bench.book("Secret.pdf");
    assert!(book.is_locked() && !book.is_damaged() && book.cover.is_none());

    for round in 0..2 {
        bench.open_first();
        let mut ui = bench.ui();
        ui.find(t("password_needed")).expect("it is asked");
        drop(ui);
        bench.type_in_panel("wrong");
        bench.send(Message::Reading(reading::Message::Submit));
        bench.settle();
        let mut ui = bench.ui();
        ui.find(t("password_wrong")).expect("it is asked again");
        drop(ui);
        bench.type_in_panel("secret");
        bench.send(Message::Reading(reading::Message::Submit));
        bench.settle();
        assert!(bench.reader().is_document(), "round {round}");
        bench.send(Message::Tick(Instant::now() + Duration::from_secs(5)));
        bench.settle();
        bench.close_the_book();
        bench = bench.restart();
        bench.settle();
    }
    assert!(bench.book("Secret.pdf").progress.opened.is_some());
    let kept = fs::read_dir(bench.folder.path().join("covers"));
    assert_eq!(
        kept.into_iter().flatten().count(),
        0,
        "no picture of its pages"
    );
}

#[test]
fn a_file_written_again_takes_the_place_of_the_old_one_at_the_same_line() {
    let mut bench = Bench::with("Draft.pdf", &document(4).bytes());
    bench.open_first();
    for _ in 0..4 {
        bench.key(Named::Space);
        bench.settle();
    }
    let here = bench.position();
    assert!(here.page >= 1 && here.offset > 0.0);
    let pages = |bench: &Bench| bench.reader().pages_counted();
    assert_eq!(pages(&bench), 4);

    // Half of it first, as a program does that writes slowly.
    let new = page_of(Paper::default(), 0, "");
    let new = (1..=6).fold(new, |paper, number| page_of(paper, number, ""));
    let new = new.bytes();
    let path = bench.write("Draft.pdf", &new[..new.len() / 2]);
    std::thread::sleep(Duration::from_millis(200));
    bench.settle_for(2);
    assert_eq!(pages(&bench), 4, "the old pages stay");
    assert!(!bench.reader().is_loading());
    fs::write(&path, &new).unwrap();
    bench.wait_until("the new version", |bench| pages(bench) == 7);
    // A page was added before: the line went with its page.
    let now = bench.position();
    assert_eq!(now.page, here.page + 1);
    assert!((now.offset - here.offset).abs() < 1e-6);
    assert_eq!(bench.word_said(), t("document_reloaded"));

    // What cannot be read changes nothing.
    fs::write(&path, b"%PDF-1.7 not a document").unwrap();
    let words = t("document_not_reloaded");
    bench.wait_until("said", |bench| bench.word_said() == words);
    assert_eq!((pages(&bench), bench.position()), (7, now));
}

#[test]
fn a_file_that_ends_its_process_again_and_again_is_left_alone() {
    let mut bench = Bench::with("Trap.pdf", &deadly(6));
    let book = bench.book("Trap.pdf");
    // The cover tried the first pages.
    assert!(book.cover.is_none());

    bench.open_first();
    bench.wait_until("refused", |bench| bench.reader().has_failed());
    let mut ui = bench.ui();
    let words = t("book_dangerous");
    ui.find(words).expect("it is said");
    drop(ui);
    bench.settle();
    assert_eq!(bench.book("Trap.pdf").problem, Some(BookError::Dangerous));

    // It is not opened by itself, neither now nor at the next start.
    bench.close_the_book();
    bench.settle();
    assert!(bench.app.reader.is_none());
    let mut bench = bench.restart();
    bench.settle();
    assert!(bench.app.reader.is_none());
    assert_eq!(bench.book("Trap.pdf").problem, Some(BookError::Dangerous));

    // One bad page alone only loses itself.
    bench.write("Trap.pdf", &deadly(1));
    bench.send(Message::Refresh);
    bench.settle();
    bench.wait_until("looked at", |bench| {
        bench.book("Trap.pdf").problem.is_none()
    });
    bench.open_first();
    assert!(!bench.reader().has_failed());
    bench.key(Named::End);
    bench.settle();
    assert_eq!(bench.position().page, 1);
}
