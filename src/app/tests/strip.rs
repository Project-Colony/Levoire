//! The open book, seen from the window: movements, chapters that follow each
//! other, pages side by side, pages to skip.

use super::*;
use crate::i18n::t_with;
use crate::reader::{Mode, Position};
use ::image::{DynamicImage, Rgb, RgbImage};
use std::io::Cursor;

/// Pages of a strip, tall enough for several screens.
const TALL: (u32, u32) = (80, 400);

fn chapters(count: u32) -> Bench {
    let mut bench = Bench::new(WINDOW, true);
    for chapter in 1..=count {
        bench.add(&format!("A/Ch {chapter}.cbz"), 3, TALL);
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench
}

impl Bench {
    pub(super) fn reader(&self) -> &Reader {
        self.app.reader.as_ref().unwrap()
    }

    pub(super) fn position(&self) -> Position {
        self.reader().position().unwrap()
    }

    fn press_down(&mut self, key: Key) {
        self.send_key(key, keyboard::Modifiers::empty(), false);
    }

    fn do_now(&mut self, action: Action) {
        self.send(Message::Reading(reading::Message::Do(action)));
    }

    /// The frames of so many seconds, at 100 for each.
    fn frames(&mut self, seconds: f32) {
        let start = Instant::now();
        for frame in 0..(seconds * 100.0) as u64 {
            self.send(Message::Frame(start + Duration::from_millis(frame * 10)));
        }
    }

    /// How far the strip went since a place, in pages.
    fn pages_since(&self, position: Position) -> f64 {
        // The pages have nearly one size here.
        let place = |at: Position| at.page as f64 + at.offset;
        place(self.position()) - place(position)
    }

    fn wheel(&mut self, notches: f32) {
        self.point(Point::new(500.0, 200.0), [wheel(notches)]);
        self.settle();
    }

    /// Reads a little of a book at a place, and closes it.
    fn leave_at(&mut self, name: &str, page: usize, offset: f64) -> Progress {
        self.act_on(name, SheetAction::Open);
        self.do_now(Action::GoTo(Position { page, offset }));
        self.settle();
        self.close_it();
        let progress = self.book(name).progress;
        assert!(progress.is_under_way() && progress.place.position.page == page);
        progress
    }

    fn close_it(&mut self) {
        // The first one can take away what is offered at the end of a chapter.
        for _ in 0..2 {
            if self.reader().is_whole() {
                self.key(Named::Escape);
                self.settle();
            }
        }
        assert!(!self.reader().is_whole());
    }

    /// How many lines a table of the library has.
    fn rows(&self, table: &str) -> i64 {
        let database = self.folder.path().join("data/library.db");
        let database = rusqlite::Connection::open(database).unwrap();
        let count = format!("SELECT count(*) FROM {table}");
        database.query_row(&count, [], |row| row.get(0)).unwrap()
    }

    fn words(&self, key: &str) -> bool {
        self.ui().find(t(key)).is_ok()
    }

    fn read_to_the_end(&mut self, title: &str) {
        for _ in 0..60 {
            if self.reading() != title {
                return;
            }
            self.point(Point::new(500.0, 200.0), [wheel(-9.0)]);
            self.settle_for(3);
        }
        panic!("{title} has no end");
    }
}

fn letter(letter: &str) -> Key {
    Key::Character(letter.into())
}

#[test]
fn a_tap_of_the_space_bar_ends_exactly_where_a_step_does() {
    let mut bench = chapters(1);
    bench.open_first();
    bench.key(Named::Space);
    bench.settle();
    let animated = bench.position();
    bench.key(Named::Home);
    bench.settle();
    bench.send(Message::Preference(Change::ReduceMotion(true)));
    bench.key(Named::Space);
    assert_eq!(bench.position(), animated, "at once, and at the same line");
    // And back, to the very start.
    bench.press(Key::Named(Named::Space), keyboard::Modifiers::SHIFT);
    assert_eq!(bench.position(), Position::default());
    bench.send(Message::Preference(Change::ReduceMotion(false)));
}

#[test]
fn a_key_held_down_glides_until_it_is_let_go() {
    let mut bench = chapters(1);
    bench.open_first();
    let start = bench.position();
    bench.press_down(Key::Named(Named::Space));
    std::thread::sleep(Duration::from_millis(300));
    bench.frames(0.5);
    let first = bench.pages_since(start);
    bench.frames(0.5);
    let second = bench.pages_since(start) - first;
    assert!(
        first > 0.0 && (first / second - 1.0).abs() < 0.1,
        "one speed"
    );
    bench.let_go(Key::Named(Named::Space));
    let stopped = bench.position();
    bench.settle();
    assert_eq!(bench.position(), stopped, "at once");

    // The window can lose the keyboard while a key is held.
    bench.press_down(Key::Named(Named::ArrowDown));
    bench.frames(0.1);
    bench.send(Message::Window(window::Event::Unfocused));
    let stopped = bench.position();
    bench.settle();
    assert_eq!(bench.position(), stopped);
}

/// A fast mouse moves a thousand times a second, and all of it comes at once after
/// a moment without an answer. The key behind it was lost.
#[test]
fn a_key_behind_thousands_of_moves_is_heard() {
    let mut bench = chapters(1);
    bench.open_first();
    let moved = |step: u16| {
        let position = Point::new(f32::from(step % 600), 200.0);
        Event::Mouse(mouse::Event::CursorMoved { position })
    };
    let moves = (0..3_000).map(moved);
    let key = iced_test::simulator::tap_key(Named::Escape, None);
    bench.point(Point::new(500.0, 200.0), moves.chain(key));
    assert!(!bench.app.is_reading());
}

#[test]
fn a_page_goes_on_with_each_picture_of_the_window() {
    let mut bench = chapters(1);
    bench.open_first();
    let now = Instant::now();
    let drawn = |frame: u64| {
        let at = now + Duration::from_millis(10 * frame);
        Event::Window(window::Event::RedrawRequested(at))
    };
    let at = Point::new(500.0, 200.0);
    let start = bench.position();
    bench.point(at, (0..50).map(drawn));
    assert_eq!(bench.position(), start, "nothing moves");

    bench.press(letter("a"), keyboard::Modifiers::empty());
    for frame in 0..100 {
        bench.point(at, [drawn(frame)]);
    }
    assert!(bench.pages_since(start) > 0.0);

    // iced asks for the same picture again after each message.
    let mut ui = bench.ui();
    let _ = ui.simulate([drawn(200), drawn(200), drawn(201)]);
    let told = ui.into_messages();
    let frames = told.filter(|message| matches!(message, Message::Frame(_)));
    assert_eq!(frames.count(), 2);
}

#[test]
fn a_strip_scrolls_by_itself_at_the_speed_of_the_reader() {
    let mut bench = chapters(2);
    let file = bench.folder.path().join("prefs.json");
    bench.app.prefs_path = Some(file.clone());
    bench.open_first();
    let start = bench.position();
    bench.press(letter("a"), keyboard::Modifiers::empty());
    assert!(bench.reader().is_steady() && bench.app.is_moving());
    bench.frames(2.0);
    let slow = bench.pages_since(start);
    assert!(slow > 0.0);

    // The wheel makes it faster, and moves nothing itself.
    let before = bench.position();
    for _ in 0..5 {
        bench.point(Point::new(500.0, 200.0), [wheel(-1.0)]);
    }
    assert_eq!(bench.position(), before);
    bench.frames(2.0);
    let fast = bench.pages_since(before);
    assert!(
        (fast / slow - 1.15_f64.powi(5)).abs() < 0.1,
        "{fast} {slow}"
    );

    // Space pauses and is not a step. A click too.
    bench.key(Named::Space);
    let paused = bench.position();
    bench.settle();
    assert_eq!(bench.position(), paused);
    bench.press(letter("a"), keyboard::Modifiers::empty());
    bench.click(Point::new(500.0, 200.0));
    assert!(!bench.reader().is_steady());

    // A jump, or another window in front, ends it.
    bench.press(letter("a"), keyboard::Modifiers::empty());
    bench.key(Named::End);
    assert!(!bench.reader().is_steady());
    bench.press(letter("a"), keyboard::Modifiers::empty());
    bench.send(Message::Window(window::Event::Unfocused));
    assert!(!bench.reader().is_steady());
    let pace = bench.reader().pace();
    let saved = preferences::load(&file).unwrap().seconds_per_screen;
    assert!(pace < reading::PACE && (saved - pace).abs() < 0.001);
}

#[test]
fn the_scroll_by_itself_goes_through_the_chapters_and_stops_at_the_last_line() {
    let mut bench = chapters(2);
    bench.open_first();
    bench.press(letter("a"), keyboard::Modifiers::empty());
    for _ in 0..200 {
        if !bench.reader().is_steady() {
            break;
        }
        bench.frames(4.0);
        // Meanwhile, the next chapter opens.
        for _ in 0..4 {
            if let Ok(action) = bench.actions.recv_timeout(Duration::from_millis(5)) {
                bench.receive(action);
            }
        }
    }
    assert!(!bench.reader().is_steady());
    bench.settle();
    assert_eq!(bench.reading(), "Ch 2");
    assert!(bench.book("Ch 1.cbz").progress.finished);
    bench.key(Named::Escape);
    bench.settle();
    assert!(bench.book("Ch 2.cbz").progress.finished);
}

#[test]
fn chapters_read_with_the_wheel_are_all_marked_and_a_jump_marks_none() {
    let mut bench = chapters(4);
    bench.open_first();
    for chapter in 1..4 {
        bench.read_to_the_end(&format!("Ch {chapter}"));
    }
    assert_eq!(bench.reading(), "Ch 4");
    bench.key(Named::End);
    bench.settle();
    // Nor does staying there.
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
    bench.key(Named::Escape);
    bench.settle();
    let books = &bench.app.library().series[0].books;
    let read: Vec<bool> = books.iter().map(|book| book.progress.finished).collect();
    assert_eq!(read, [true, true, true, false]);
}

/// Seen, then up again for a drawing before the place is saved.
#[test]
fn the_end_counts_even_when_the_reader_goes_back_up() {
    let mut bench = chapters(1);
    bench.open_first();
    for _ in 0..12 {
        bench.point(Point::new(500.0, 200.0), [wheel(-9.0)]);
        bench.settle_for(2);
    }
    bench.point(Point::new(500.0, 200.0), [wheel(9.0)]);
    bench.point(Point::new(500.0, 200.0), [wheel(9.0)]);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    let progress = bench.book("Ch 1.cbz").progress;
    assert!(progress.finished && progress.share < 1.0);
}

#[test]
fn back_and_forward_go_through_the_places_left_in_any_chapter() {
    let mut bench = chapters(3);
    bench.open_first();
    bench.key(Named::Space);
    bench.settle();
    let first = bench.position();
    let command = keyboard::Modifiers::COMMAND;
    bench.press(Key::Named(Named::PageDown), command);
    bench.settle();
    assert_eq!(bench.reading(), "Ch 2");
    bench.do_now(Action::GoTo(Position {
        page: 2,
        offset: 0.25,
    }));
    bench.settle();

    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!((bench.reading(), bench.page_shown()), ("Ch 2", 0));
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!((bench.reading(), bench.position()), ("Ch 1", first));
    // Forward, with the keyboard and with the mouse.
    bench.press(Key::Named(Named::Backspace), keyboard::Modifiers::SHIFT);
    bench.settle();
    assert_eq!((bench.reading(), bench.page_shown()), ("Ch 2", 0));
    let forward = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Forward));
    bench.point(Point::new(500.0, 200.0), [forward]);
    bench.settle();
    assert_eq!((bench.reading(), bench.page_shown()), ("Ch 2", 2));
}

#[test]
fn the_words_between_two_chapters_say_what_is_missing() {
    let mut bench = Bench::new(WINDOW, true);
    let numbers = [1, 2, 3, 4, 5, 6, 8, 9, 10];
    for number in numbers {
        bench.add(&format!("A/Ch {number}.cbz"), 1, (300, 420));
    }
    let folder = bench.books().join("A");
    let choice = SeriesChoice {
        mode: Some(Mode::Page),
        ..SeriesChoice::default()
    };
    bench.app.send(Command::SetChoice { folder, choice });
    bench.send(Message::Refresh);
    bench.settle();
    // Damaged since the library looked at it.
    fs::write(bench.books().join("A/Ch 9.cbz"), "cut").unwrap();
    let says = |bench: &mut Bench, name: &str, key: &str, (next, missing): (&str, &str)| {
        let book = bench.book(name);
        let task = bench.app.open(book, choice, None);
        bench.begin(task);
        bench.settle();
        bench.key(Named::ArrowRight);
        bench.settle();
        assert_eq!(bench.reader().offered(), Some(true), "{name}");
        let words = t_with(key, &[("next", next), ("missing", missing)]);
        assert!(bench.ui().find(words.as_str()).is_ok(), "{words}");
    };
    let after = ("Chapitre 8", "7");
    says(&mut bench, "Ch 6.cbz", "reading_next_after_missing", after);
    let after = ("Chapitre 10", "Chapitre 9");
    says(&mut bench, "Ch 8.cbz", "reading_next_after_gap", after);
    // And the reading goes on in the one after.
    bench.key(Named::ArrowRight);
    bench.settle();
    assert_eq!(bench.reading(), "Ch 10");
}

fn jpeg(shade: u8, size: (u32, u32)) -> Vec<u8> {
    let page = RgbImage::from_fn(size.0, size.1, |x, y| {
        Rgb([shade, (x * 5 % 200) as u8, (y % 180) as u8])
    });
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::from(page)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

/// Four chapters that end with the same notice.
fn with_notices() -> Bench {
    let mut bench = Bench::new(WINDOW, true);
    for chapter in 1..=4 {
        let path = bench.books().join(format!("A/Ch {chapter}.cbz"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        Cbz::new()
            .file("0.png", jpeg(chapter, (80, 400)))
            .file("1.png", jpeg(chapter + 100, (80, 400)))
            .file("2.png", jpeg(250, (80, 60)))
            .save(&path);
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench
}

#[test]
fn a_page_that_comes_back_is_offered_once_then_skipped_everywhere() {
    let mut bench = with_notices();
    bench.open_first();
    let offer = t_with("repeat_offer", &[("count", "4 chapitres")]);
    let is_offered = |bench: &Bench| bench.ui().find(offer.as_str()).is_ok();
    for _ in 0..40 {
        if is_offered(&bench) {
            break;
        }
        bench.point(Point::new(500.0, 200.0), [wheel(-4.0)]);
        bench.settle_for(3);
    }
    assert!(is_offered(&bench));
    let skip = bench.ui().find(t("repeat_skip")).unwrap();
    bench.click(skip.visible_bounds().unwrap().center());
    bench.settle();
    assert!(!is_offered(&bench));
    let skipped = |bench: &Bench| bench.app.library().series[0].skipped.len();
    assert_eq!(skipped(&bench), 1);

    // In another chapter it is a line, and a click on it shows the page.
    let last = bench.book("Ch 4.cbz");
    let choice = bench.app.library().series[0].choice;
    let task = bench.app.open(last, choice, None);
    bench.begin(task);
    bench.settle();
    bench.key(Named::End);
    bench.settle();
    let line = bench.reader().first_skipped_line().unwrap();
    bench.click(line);
    bench.settle();
    assert!(bench.reader().first_skipped_line().is_none());

    // The sheet shows it again for good, and it is not offered any more.
    bench.key(Named::Escape);
    bench.settle();
    let page = bench.app.library().series[0].skipped[0].clone();
    bench.act_on("Ch 2.cbz", SheetAction::ShowAgain(page));
    assert_eq!(skipped(&bench), 0);
    let mut bench = bench.restart();
    bench.settle();
    bench.act_on("Ch 2.cbz", SheetAction::Open);
    bench.read_to_the_end("Ch 2");
    assert!(!is_offered(&bench));
}

#[test]
fn a_page_becomes_the_cover_of_the_series_and_stays_it() {
    let mut bench = with_notices();
    let own = bench.book("Ch 3.cbz").cover;
    bench.open_first();
    bench.key(Named::Space);
    bench.settle();
    bench.do_now(Action::UseAsCover);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    let chosen = bench.book("Ch 3.cbz").cover;
    assert!(chosen.is_some() && chosen != own);
    assert_eq!(bench.book("Ch 1.cbz").cover, chosen);

    // Neither the cache nor the file is needed to have it back.
    bench.send(Message::ClearCovers);
    fs::remove_file(bench.books().join("A/Ch 1.cbz")).unwrap();
    let mut bench = bench.restart();
    bench.settle();
    assert_eq!(bench.book("Ch 3.cbz").cover, chosen);
    assert!(chosen.unwrap().exists());
    bench.act_on("Ch 3.cbz", SheetAction::OwnCovers);
    assert_eq!(bench.book("Ch 3.cbz").cover, own);
}

#[test]
fn two_pages_and_the_margins_are_kept_for_the_series_and_the_shift_for_the_book() {
    let mut bench = volumes();
    bench.open_first();
    for key in ["t", "m", "p"] {
        bench.press(letter(key), keyboard::Modifiers::empty());
        bench.settle();
    }
    bench.key(Named::ArrowRight);
    bench.settle();
    assert_eq!(bench.page_shown(), 2, "0 and 1 were together");
    bench.key(Named::Escape);
    bench.settle();
    let mut bench = bench.restart();
    bench.settle();
    let choice = bench.app.library().series[0].choice;
    assert!(choice.pairs && choice.margins);
    assert!(bench.book("Tome 1.cbz").is_shifted);
    assert!(!bench.book("Tome 2.cbz").is_shifted);
    bench.act_on("Tome 2.cbz", SheetAction::Open);
    bench.key(Named::ArrowRight);
    bench.key(Named::ArrowRight);
    bench.settle();
    assert_eq!(bench.page_shown(), 3, "the cover was alone");
}

#[test]
fn a_look_at_a_detail_changes_neither_the_place_nor_the_size() {
    for mode in ["", "l"] {
        let mut bench = chapters(1);
        bench.open_first();
        if !mode.is_empty() {
            bench.press(letter(mode), keyboard::Modifiers::empty());
        }
        bench.key(Named::ArrowRight);
        bench.settle();
        let before = bench.position();
        bench.point(Point::new(620.0, 300.0), []);
        bench.press_down(letter("z"));
        bench.settle();
        assert_ne!(bench.position(), before);
        bench.point(Point::new(500.0, 100.0), [wheel(2.0)]);
        bench.settle();
        assert!(bench.ui().snapshot(&bench.app.theme()).is_ok());
        // Long enough to save the place, with the key still down.
        bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
        bench.let_go(letter("z"));
        bench.settle();
        assert_eq!(bench.position(), before);
        bench.key(Named::Escape);
        bench.settle();
        assert_eq!(bench.book("Ch 1.cbz").progress.place.position, before);
    }
}

/// The key is still held when the page moves: the move wins, whatever chapter it
/// ends in, and letting the key go changes nothing.
#[test]
fn a_move_ends_the_look_at_a_detail_and_stays_in_its_own_book() {
    // Over the end of a chapter and back over its start.
    let mut bench = chapters(3);
    bench.open_first();
    for (page, offset, key, title) in [
        (2, 0.9, Named::Space, "Ch 2"),
        (0, 0.0, Named::PageUp, "Ch 1"),
    ] {
        bench.do_now(Action::GoTo(Position { page, offset }));
        bench.settle();
        bench.press_down(letter("z"));
        bench.settle();
        for _ in 0..6 {
            bench.key(key);
            bench.settle();
            if bench.reading() == title {
                break;
            }
        }
        assert_eq!(bench.reading(), title);
        let place = bench.position();
        bench.let_go(letter("z"));
        bench.settle();
        assert_eq!((bench.reading(), bench.position()), (title, place));
    }
    bench.close_it();
    let read = |name: &str| bench.book(name).progress.finished;
    assert!(read("Ch 1.cbz") && !read("Ch 2.cbz"));
}

#[test]
fn a_page_turned_back_during_the_look_goes_to_the_book_before() {
    let mut bench = volumes();
    let was = bench.leave_at("Tome 1.cbz", 4, 0.0);
    bench.act_on("Tome 2.cbz", SheetAction::Open);
    bench.press_down(letter("z"));
    bench.settle();
    bench.key(Named::ArrowLeft);
    bench.settle();
    bench.let_go(letter("z"));
    bench.settle();
    assert_eq!((bench.reading(), bench.page_shown()), ("Tome 1", 8));
    bench.key(Named::ArrowRight);
    bench.settle();
    assert_eq!((bench.reading(), bench.page_shown()), ("Tome 2", 0));
    bench.close_it();
    assert_eq!(bench.book("Tome 1.cbz").progress.place, was.place);
    assert!(!bench.book("Tome 1.cbz").progress.finished);
}

#[test]
fn a_jump_and_a_click_end_the_look_too() {
    let mut bench = volumes();
    bench.open_first();
    bench.press_down(letter("z"));
    bench.settle();
    bench.key(Named::End);
    bench.let_go(letter("z"));
    bench.settle();
    assert_eq!(bench.page_shown(), 8);
    bench.key(Named::Home);
    let side = Point::new(WINDOW.width - 100.0, 300.0);
    bench.point(side, []);
    bench.press_down(letter("z"));
    bench.settle();
    bench.click(side);
    bench.let_go(letter("z"));
    bench.settle();
    assert_eq!(bench.page_shown(), 1);
}

#[test]
fn a_look_over_the_start_of_a_chapter_changes_nothing_of_the_one_before() {
    let mut bench = chapters(3);
    let was = bench.leave_at("Ch 1.cbz", 1, 0.2);
    bench.act_on("Ch 2.cbz", SheetAction::Open);
    bench.wheel(1.0);
    assert_eq!(bench.reading(), "Ch 1");
    assert!(bench.words("reading_return"));
    assert!(!bench.reader().has_proposal(), "only after reading");
    // Long enough to save the place.
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
    bench.wheel(-1.0);
    bench.wheel(-1.0);
    assert_eq!(bench.reading(), "Ch 2");
    assert_eq!(bench.book("Ch 1.cbz").progress, was);

    // Further up, it is a place like another. Leaving by the end gives it back.
    bench.wheel(9.0);
    bench.wheel(9.0);
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
    bench.settle();
    assert_eq!(bench.reading(), "Ch 1");
    let there = bench.book("Ch 1.cbz").progress;
    assert!(there.place != was.place && !there.finished);
    for _ in 0..9 {
        if bench.reading() != "Ch 1" {
            break;
        }
        bench.wheel(-9.0);
    }
    assert_eq!(bench.book("Ch 1.cbz").progress, was);

    // One step back goes to it, and the reading goes on from there to the end.
    bench.key(Named::Home);
    bench.settle();
    bench.wheel(1.0);
    for _ in 0..2 {
        bench.key(Named::Backspace);
        bench.settle();
    }
    assert_eq!(
        (bench.reading(), bench.position()),
        ("Ch 1", was.place.position)
    );
    bench.read_to_the_end("Ch 1");
    bench.settle();
    assert!(bench.book("Ch 1.cbz").progress.finished);
}

#[test]
fn a_chapter_never_opened_is_not_read_after_a_look_from_the_next_one() {
    let mut bench = chapters(3);
    bench.act_on("Ch 2.cbz", SheetAction::Open);
    for notches in [4.0, -9.0] {
        bench.wheel(notches);
        bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
    }
    bench.settle();
    assert_eq!(bench.reading(), "Ch 2");
    assert_eq!(bench.book("Ch 1.cbz").progress, Progress::default());
    // Read from its start, it is.
    for _ in 0..30 {
        bench.wheel(9.0);
        if bench.reading() == "Ch 1" && bench.position() == Position::default() {
            break;
        }
    }
    assert_eq!(bench.position(), Position::default());
    bench.read_to_the_end("Ch 1");
    bench.settle();
    assert!(bench.book("Ch 1.cbz").progress.finished);
}

/// Page by page, there is a page of words between the two.
#[test]
fn a_page_turned_back_into_the_book_before_does_not_finish_it() {
    let mut bench = volumes();
    bench.act_on("Tome 2.cbz", SheetAction::Open);
    for key in [Named::ArrowLeft, Named::ArrowLeft, Named::ArrowRight] {
        bench.key(key);
        bench.settle();
        assert_eq!(bench.reading(), "Tome 1");
    }
    bench.key(Named::ArrowRight);
    bench.settle();
    assert_eq!(bench.reading(), "Tome 2");
    bench.close_it();
    assert_eq!(bench.book("Tome 1.cbz").progress, Progress::default());
}

#[test]
fn going_on_into_a_chapter_already_started_keeps_the_place_in_it() {
    let mut bench = chapters(3);
    let was = bench.leave_at("Ch 2.cbz", 2, 0.2);
    bench.act_on("Ch 1.cbz", SheetAction::Open);
    bench.read_to_the_end("Ch 1");
    bench.settle();
    assert_eq!((bench.reading(), bench.page_shown()), ("Ch 2", 0));
    let words = t_with("reading_place_left", &[("page", "3")]);
    assert!(bench.ui().find(words.as_str()).is_ok());
    let button = bench.ui().find(t("reading_return")).unwrap();
    // Closed at once, the place is where it was, on the shelf and beside it.
    bench.close_it();
    assert_eq!(bench.book("Ch 2.cbz").progress, was);
    assert_eq!(bench.position(), was.place.position);

    // The button goes there. Reading for a screen makes a new place.
    bench.act_on("Ch 1.cbz", SheetAction::Open);
    bench.key(Named::End);
    bench.wheel(-4.0);
    assert_eq!(bench.reading(), "Ch 2");
    bench.click(button.visible_bounds().unwrap().center());
    bench.settle();
    assert_eq!(bench.position(), was.place.position);
    bench.act_on("Ch 1.cbz", SheetAction::Open);
    bench.key(Named::End);
    bench.wheel(-4.0);
    bench.wheel(-9.0);
    let read = bench.position();
    bench.close_it();
    assert_eq!(bench.reader().book().title, "Ch 2");
    assert_eq!(bench.book("Ch 2.cbz").progress.place.position, read);
}

#[test]
fn a_page_of_one_colour_is_never_offered() {
    let mut bench = Bench::new(WINDOW, true);
    for chapter in 1..=5 {
        let path = bench.books().join(format!("A/Ch {chapter}.cbz"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let blank = |shade| {
            let mut bytes = Cursor::new(Vec::new());
            DynamicImage::from(RgbImage::from_pixel(80, 300, Rgb([shade; 3])))
                .write_to(&mut bytes, ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        let mut book = Cbz::new()
            .file("0.png", jpeg(chapter, (80, 400)))
            .file("1.png", blank(255))
            .file("2.png", jpeg(chapter + 100, (80, 400)))
            .file("3.png", blank(0));
        if chapter < 5 {
            book = book.file("4.png", jpeg(250, (80, 60)));
        }
        book.save(&path);
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.open_first();
    bench.key(Named::End);
    bench.settle();
    let offer = t_with("repeat_offer", &[("count", "4 chapitres")]);
    assert!(bench.ui().find(offer.as_str()).is_ok());
}

#[test]
fn a_page_skipped_by_mistake_comes_back_with_the_button() {
    let mut bench = with_notices();
    bench.open_first();
    bench.key(Named::End);
    bench.settle();
    bench.do_now(Action::DecideRepeat(true));
    bench.settle();
    assert_eq!(bench.app.library().series[0].skipped.len(), 1);
    let undo = bench.ui().find(t("undo")).unwrap();
    bench.click(undo.visible_bounds().unwrap().center());
    bench.settle();
    assert_eq!(bench.app.library().series[0].skipped, []);
}

#[test]
fn letting_go_of_another_key_does_not_stop_the_one_that_moves() {
    let mut bench = chapters(1);
    bench.open_first();
    bench.press_down(Key::Named(Named::ArrowDown));
    bench.press_down(Key::Named(Named::Space));
    std::thread::sleep(Duration::from_millis(300));
    bench.let_go(Key::Named(Named::ArrowDown));
    assert!(bench.reader().is_held());
    bench.let_go(Key::Named(Named::Space));
    assert!(!bench.reader().is_held());
}

#[test]
fn a_bookmark_on_the_second_of_two_pages_is_here() {
    let mut bench = volumes();
    bench.open_first();
    bench.do_now(Action::GoTo(Position {
        page: 2,
        offset: 0.0,
    }));
    bench.settle();
    let command = keyboard::Modifiers::COMMAND;
    bench.press(letter("d"), command);
    bench.settle();
    bench.send(Message::Reading(reading::Message::Submit));
    assert_eq!(bench.rows("bookmarks"), 1);
    bench.press(letter("t"), keyboard::Modifiers::empty());
    bench.key(Named::Home);
    bench.key(Named::ArrowRight);
    bench.settle();
    assert_eq!(bench.page_shown(), 1, "beside the bookmark");
    bench.press(letter("d"), command);
    bench.settle();
    assert_eq!(bench.rows("bookmarks"), 0);
}

/// Such archives exist: white pages by the thousand, all the same file.
#[test]
fn thousands_of_pages_that_are_the_same_keep_nothing_from_being_saved() {
    let mut bench = Bench::new(WINDOW, true);
    let same = picture(4, 6, ImageFormat::Png);
    for chapter in 1..=3 {
        let path = bench.books().join(format!("A/Ch {chapter}.cbz"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut book = Cbz::new().file("0000.png", jpeg(chapter, (40, 60)));
        for page in 1..3_000 {
            book = book.file(&format!("{page:04}.png"), same.clone());
        }
        book.save(&path);
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.act_on("Ch 2.cbz", SheetAction::Open);
    bench.do_now(Action::SetMode(Mode::Page));
    bench.do_now(Action::GoTo(Position {
        page: 1_500,
        offset: 0.0,
    }));
    let start = Instant::now();
    let mut bench = bench.restart();
    assert!(start.elapsed() < Duration::from_secs(3), "it gave up");
    bench.settle();
    let place = bench.book("Ch 2.cbz").progress.place;
    assert_eq!(place.position.page, 1_500);
}

#[test]
fn nothing_is_left_of_the_pictures_of_a_series_that_is_forgotten() {
    let mut bench = with_notices();
    // Right in the chosen folder, the series has no folder of its own.
    for chapter in 1..=2 {
        bench.add(&format!("Autre {chapter}.cbz"), 3, (300, 420));
    }
    // A folder that is empty would be the place of a disk that is not there.
    bench.add("Seul/Seul.cbz", 3, (300, 420));
    bench.send(Message::Refresh);
    bench.settle();
    for name in ["Ch 1.cbz", "Autre 1.cbz"] {
        bench.act_on(name, SheetAction::Open);
        bench.do_now(Action::UseAsCover);
        bench.settle();
        bench.key(Named::End);
        bench.settle();
        bench.do_now(Action::DecideRepeat(true));
        bench.close_it();
    }
    let chosen = |bench: &Bench| {
        let covers = fs::read_dir(bench.folder.path().join("covers")).unwrap();
        let names = covers.map(|file| file.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.starts_with("chosen")).count()
    };
    let rows = Bench::rows;
    assert_eq!((chosen(&bench), rows(&bench, "covers")), (2, 2));
    assert_eq!(rows(&bench, "repeats"), 1);

    fs::remove_dir_all(bench.books().join("A")).unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    bench.act_on("Ch 1.cbz", SheetAction::ForgetSeries);
    let mut bench = bench.restart();
    bench.settle();
    assert_eq!((chosen(&bench), rows(&bench, "covers")), (1, 1));
    assert_eq!(rows(&bench, "repeats"), 0);
    assert_eq!(rows(&bench, "books"), 3, "nor of the chapters never opened");

    // One of two books: the series still has its cover. Then the other.
    for (name, left) in [("Autre 1.cbz", 1), ("Autre 2.cbz", 0)] {
        if name == "Autre 2.cbz" {
            bench.act_on(name, SheetAction::Open);
            bench.close_it();
        }
        fs::remove_file(bench.books().join(name)).unwrap();
        bench.send(Message::Refresh);
        bench.settle();
        bench.act_on(name, SheetAction::Forget);
        bench = bench.restart();
        bench.settle();
        assert_eq!(
            (chosen(&bench), rows(&bench, "covers")),
            (left, left as i64)
        );
    }
}

#[test]
fn a_reading_without_a_trace_writes_no_picture_either() {
    let mut bench = with_notices();
    bench.act_on("Ch 1.cbz", SheetAction::Secretly);
    bench.do_now(Action::UseAsCover);
    bench.read_to_the_end("Ch 1");
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
    bench.settle();
    let covers = fs::read_dir(bench.folder.path().join("covers")).unwrap();
    let names = covers.map(|file| file.unwrap().file_name().into_string().unwrap());
    let others: Vec<String> = names
        .filter(|name| name.contains("chosen") || name.contains("pages"))
        .collect();
    assert_eq!(others, [""; 0]);
    assert!(!bench.app.library().series[0].has_chosen_cover);
    assert!(bench.ui().find(t("repeat_skip")).is_err());
}

#[test]
fn the_line_widens_under_the_pointer_and_goes_where_it_is_let_go() {
    let mut bench = chapters(1);
    bench.open_first();
    let edge = Point::new(WINDOW.width - 3.0, WINDOW.height * 0.75);
    let button =
        |event: fn(mouse::Button) -> mouse::Event| [Event::Mouse(event(mouse::Button::Left))];
    // The pointer in the middle of the page brings nothing.
    bench.point(Point::new(WINDOW.width - 40.0, 200.0), []);
    assert!(!bench.reader().is_thread_wide());
    bench.point(edge, []);
    assert!(bench.reader().is_thread_wide());

    // Escape takes the drag back.
    bench.point(edge, button(mouse::Event::ButtonPressed));
    bench.point(Point::new(edge.x - 200.0, 300.0), []);
    assert_eq!(bench.position(), Position::default(), "only a preview");
    bench.key(Named::Escape);
    bench.point(
        Point::new(edge.x - 200.0, 300.0),
        button(mouse::Event::ButtonReleased),
    );
    bench.settle();
    assert_eq!(bench.position(), Position::default());
    assert!(!bench.reader().is_thread_wide());

    bench.click(edge);
    bench.settle();
    assert_eq!(bench.page_shown(), 2);
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!(bench.position(), Position::default());
}

#[test]
fn the_new_modes_can_be_drawn_in_every_window() {
    let mut bench = with_notices();
    bench.open_first();
    bench.do_now(Action::SetMode(Mode::Page));
    bench.do_now(Action::TogglePairs);
    bench.do_now(Action::ToggleMargins);
    let theme = bench.app.theme();
    for size in [(200.0, 200.0), (420.0, 900.0), (1_900.0, 700.0)] {
        for mode in [Mode::Page, Mode::Strip] {
            bench.do_now(Action::SetMode(mode));
            bench.resize(size.into());
            bench.settle();
            for at in [
                Point::new(size.0 - 2.0, size.1 / 2.0),
                Point::new(size.0 / 2.0, size.1 - 2.0),
            ] {
                bench.point(at, []);
                bench.settle();
                assert!(bench.ui().snapshot(&theme).is_ok());
            }
            bench.key(Named::End);
            bench.key(Named::ArrowRight);
            bench.settle();
            assert!(bench.ui().snapshot(&theme).is_ok());
            bench.key(Named::Home);
        }
    }
}

/// A chapter cut anywhere is still one drawing: no line of the background shows
/// between its pages, at any width and on any screen.
#[test]
fn no_line_shows_between_the_pages_of_a_strip() {
    let mut bench = Bench::new(Size::new(300.0, 240.0), true);
    let folder = bench.books().join("Long");
    fs::create_dir_all(&folder).unwrap();
    let mut book = Cbz::new();
    let mut above = 0;
    for page in 0..40_u32 {
        let height = 61 + page * 7 % 23;
        // One red line crosses all the pages on white paper.
        let picture = RgbImage::from_fn(150, height, |x, y| {
            let is_line = ((above + y) / 4 + 150 - x) % 150 < 4;
            Rgb(if is_line { [230, 20, 20] } else { [255; 3] })
        });
        above += height;
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::from(picture)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        book = book.file(&format!("{page:02}.png"), bytes.into_inner());
    }
    book.save(&folder.join("Long.cbz"));
    bench.send(Message::Refresh);
    bench.settle();
    bench.open_first();
    bench.do_now(Action::SetMode(Mode::Strip));
    bench.settle();
    bench.point(Point::new(1.0, 120.0), []);
    // The words about how the book is shown leave.
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(12)));

    for (rank, scale) in [1.0, 1.25, 1.5, 2.0].into_iter().enumerate() {
        bench.send(Message::Scale(scale));
        // Each scale has widths of its own, or this would take minutes.
        for step in (rank..30).step_by(4) {
            // A window is a whole number of pixels of the screen.
            let pixels = (300 + step * 19 + rank * 5, 480);
            let size = Size::new(pixels.0 as f32 / scale, pixels.1 as f32 / scale);
            if step < 4 || step % 5 == 0 {
                bench.key(Named::Home);
                // It says where the reader was.
                bench.send(Message::Tick(Instant::now() + Duration::from_secs(12)));
            }
            bench.resize(size);
            bench.settle_for(2);
            bench.point(Point::new(1.0, 100.0), [wheel(-1.7)]);
            bench.settle_for(2);
            let columns = bench.reader().strip_columns();
            let picture = bench.draw(scale, None, &[]);
            let (left, right) = ((columns.0 * scale).round(), (columns.1 * scale).round());
            // Not under the thin line at the right edge.
            let right = right.min(pixels.0 as f32 - 8.0 * scale);
            let dark = picture
                .enumerate_pixels()
                .filter(|(x, _, pixel)| (left..right).contains(&(*x as f32)) && pixel.0[0] <= 200);
            let dark: Vec<(u32, u32)> = dark.map(|(x, y, _)| (x, y)).collect();
            let ends = (dark.first(), dark.last());
            let count = dark.len();
            assert!(count == 0, "{count} in {ends:?}, {pixels:?} x{scale}");
        }
    }
}
