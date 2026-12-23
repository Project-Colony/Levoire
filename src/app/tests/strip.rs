//! The open book, seen from the window: movements, chapters that follow each
//! other, pages side by side, pages to skip.

use super::*;
use crate::i18n::t_with;
use crate::reader::{Mode, Position};
use ::image::{DynamicImage, Rgb, RgbImage};
use iced::advanced::renderer;
use iced_test::runtime::{UserInterface, user_interface};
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
    fn reader(&self) -> &Reader {
        self.app.reader.as_ref().unwrap()
    }

    fn position(&self) -> Position {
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
    let id = window::Id::unique();
    bench.send(Message::Window(id, window::Event::Unfocused));
    let stopped = bench.position();
    bench.settle();
    assert_eq!(bench.position(), stopped);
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
    let id = window::Id::unique();
    bench.send(Message::Window(id, window::Event::Unfocused));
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
            let picture = bench.draw_at(scale, (pixels.0 as u32, pixels.1 as u32));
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

impl Bench {
    /// The window as a screen of this scale shows it.
    fn draw_at(&mut self, scale: f32, (width, height): (u32, u32)) -> ::image::RgbaImage {
        let theme = self.app.theme();
        let style = renderer::Style {
            text_color: iced::Color::WHITE,
        };
        let cache = user_interface::Cache::default();
        let mut ui =
            UserInterface::build(self.app.view(), self.app.size, cache, &mut self.renderer);
        ui.draw(
            &mut self.renderer,
            &theme,
            &style,
            mouse::Cursor::Unavailable,
        );
        drop(ui);
        let bytes = self
            .renderer
            .screenshot(Size::new(width, height), scale, iced::Color::BLACK);
        ::image::RgbaImage::from_raw(width, height, bytes).unwrap()
    }
}
