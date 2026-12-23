//! What the open book shows: the wide line, two pages, the words between
//! chapters, pages to skip.

use super::*;
use iced::keyboard::{Key, Modifiers};

/// The notice at the end of each chapter: a bubble and some lines on a colour.
fn notice() -> Vec<u8> {
    jpeg(&RgbImage::from_fn(800, 420, |x, y| {
        let line = (150..650).contains(&x)
            && [120, 180, 240]
                .iter()
                .any(|top| (*top..*top + 22).contains(&y));
        let button = (300..500).contains(&x) && (310..350).contains(&y);
        match (line, button) {
            (true, _) => rgb(0xffffff),
            (_, true) => rgb(0xd9a441),
            _ => rgb(0x6d5a8c),
        }
    }))
}

/// The same picture in another file.
fn signed(picture: &[u8], number: u32) -> Vec<u8> {
    let mut picture = ::image::load_from_memory(picture).unwrap().into_rgb8();
    picture.put_pixel(number, 3, Rgb([255, number as u8, 0]));
    jpeg(&picture)
}

/// A printed page: a frame of drawings on paper, with margins.
fn printed(turn: u32, width: u32) -> Vec<u8> {
    let height = 1_000;
    jpeg(&RgbImage::from_fn(width, height, |x, y| {
        let inside = (70..width - 70).contains(&x) && (90..height - 120).contains(&y);
        if !inside {
            return rgb(0xf6f3ec);
        }
        let (across, down) = (x - 70, y - 90);
        let half = (width - 140) / 2;
        let gutter =
            down % 270 > 254 || (down / 270 == 1 && (half - 8..half + 8).contains(&across));
        if gutter {
            return rgb(0xf6f3ec);
        }
        let at = (across as f32 / 560.0 % 1.0, (down % 270) as f32 / 560.0);
        panel((down / 270 + turn) % 3, at, 0.48)
    }))
}

impl Bench {
    fn write_book(&self, name: &str, pages: &[Vec<u8>]) {
        let path = self.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut book = Cbz::new().file("name.txt", name);
        for (number, page) in pages.iter().enumerate() {
            book = book.file(&format!("{number:03}.jpg"), page.clone());
        }
        book.save(&path);
    }

    fn quiet(&mut self) {
        self.send(Message::Tick(Instant::now() + Duration::from_secs(12)));
        self.settle();
    }

    /// The pointer goes to a place and stays there.
    fn picture_at(&mut self, name: &str, at: Point) {
        self.hover(at);
        self.picture_with(name, Some(at), &[]);
    }

    fn go_to(&mut self, page: usize, offset: f64) {
        let position = crate::reader::Position { page, offset };
        self.send(Message::Reading(reading::Message::Do(Action::GoTo(
            position,
        ))));
        self.settle();
    }

    fn letter(&mut self, letter: &str) {
        self.press(Key::Character(letter.into()), Modifiers::empty());
        self.settle();
    }
}

#[test]
#[ignore = "draws pictures to look at, and compares nothing"]
fn pictures_of_the_open_book() {
    strip_pictures();
}

fn tower(bench: &mut Bench) {
    let mut chapters: Vec<u32> = (5..=12).collect();
    chapters.extend(14..=16);
    for chapter in chapters {
        // Two chapters never have the same drawing.
        let own = |page: u32| signed(&panels(chapter + page), chapter * 9 + page);
        let mut pages: Vec<Vec<u8>> = (0..5).map(own).collect();
        pages[0] = cover((chapter % 8) as usize, chapter as f32 / 17.0);
        pages.push(notice());
        bench.write_book(&format!("La Tour/Ch {chapter}.cbz"), &pages);
    }
    for tome in 1..=2 {
        let mut pages: Vec<Vec<u8>> = (0..9).map(|page| printed(page + tome, 700)).collect();
        pages[0] = cover(2, tome as f32 / 3.0);
        pages[5] = printed(1, 1_400);
        bench.write_book(&format!("Album/Tome {tome}.cbz"), &pages);
    }
    let mut book = Cbz::new();
    for (number, part) in ["Le départ", "La mer", "L'île aux oiseaux", "Le retour"]
        .iter()
        .enumerate()
    {
        for page in 0..4 {
            book = book.file(
                &format!("{number} {part}/{page}.jpg"),
                panels(page + number as u32),
            );
        }
    }
    let path = bench.books().join("Voyage/Voyage.cbz");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    book.save(&path);
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);
}

pub fn strip_pictures() {
    let mut bench = Bench::new(DRAWING, true);
    tower(&mut bench);
    thread_pictures(&mut bench);
    between_pictures(&mut bench);
    page_pictures(&mut bench);
}

fn thread_pictures(bench: &mut Bench) {
    bench.open("Ch 10.cbz");
    bench.picture("99-first-opening");
    bench.key(Named::Space);
    bench.quiet();
    bench.key(Named::Space);
    for _ in 0..40 {
        bench.send(Message::Frame(Instant::now()));
        std::thread::sleep(Duration::from_millis(8));
    }
    bench.picture("100-step-ticks");
    bench.quiet();
    let edge = Point::new(1_156.0, 330.0);
    bench.picture_at("101-thread-wide", edge);
    bench.point(
        edge,
        [Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Left,
        ))],
    );
    bench.hover(Point::new(1_130.0, 420.0));
    bench.picture_with("102-thread-dragged", Some(Point::new(1_130.0, 420.0)), &[]);
    bench.key(Named::Escape);
    bench.hover(Point::new(500.0, 300.0));
    bench.go_to(3, 0.4);
    bench.quiet();
    bench.picture("103-place-left");
    bench.picture_at("103-place-left-wide", edge);
    bench.hover(Point::new(500.0, 540.0));
    bench.picture("108-way-back");
    bench.key(Named::Backspace);
    bench.hover(Point::new(500.0, 300.0));
    bench.press(Key::Character("a".into()), Modifiers::empty());
    bench.picture("104-scrolls-by-itself");
    bench.key(Named::Space);
    bench.quiet();
    bench.hover(Point::new(600.0, 200.0));
    bench.send(Message::Reading(reading::Message::Do(Action::Loupe(true))));
    bench.settle();
    bench.picture_with("105-loupe", Some(Point::new(600.0, 200.0)), &[]);
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();

    // Up into a chapter that was already started.
    bench.open("Ch 8.cbz");
    bench.go_to(2, 0.5);
    bench.key(Named::Escape);
    bench.settle();
    bench.open("Ch 9.cbz");
    bench.point(Point::new(500.0, 250.0), [notch(2.0)]);
    bench.settle();
    bench.picture("109-place-kept");
    bench.key(Named::Escape);
    bench.settle();

    bench.open("Voyage.cbz");
    bench.quiet();
    bench.picture_at("106-thread-parts", edge);
    bench.theme("stellar_blade", "kaya");
    bench.resize(Size::new(420.0, 760.0));
    bench.settle();
    bench.picture_at("107-thread-small-window", Point::new(416.0, 200.0));
    bench.theme("stellar_blade", "enya");
    bench.resize(DRAWING);
    bench.key(Named::Escape);
    bench.settle();
}

fn between_pictures(bench: &mut Bench) {
    bench.open("Ch 12.cbz");
    // By reading, to the end and a little more.
    for _ in 0..40 {
        if bench.app.reader.as_ref().unwrap().book().title != "Ch 12" {
            break;
        }
        bench.point(Point::new(500.0, 250.0), [notch(-4.0)]);
        bench.settle();
        if bench.app.reader.as_ref().unwrap().has_proposal() {
            break;
        }
    }
    bench.point(Point::new(500.0, 250.0), [notch(-2.0)]);
    bench.settle();
    bench.picture("110-page-to-skip");
    bench.send(Message::Reading(reading::Message::Do(
        Action::DecideRepeat(true),
    )));
    bench.settle();
    bench.picture("116-skipped-by-mistake");
    bench.quiet();
    bench.point(Point::new(500.0, 250.0), [notch(1.0)]);
    bench.settle();
    bench.picture("111-gap-between-chapters");
    let line = bench.app.reader.as_ref().unwrap().first_skipped_line();
    if let Some(line) = line {
        bench.picture_at("112-skipped-line", line);
    }
    bench.send(Message::Reading(reading::Message::Do(Action::UseAsCover)));
    bench.settle();
    bench.picture("113-chosen-cover");
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();
    bench.picture("114-shelves-with-the-chosen-cover");
    let spot = Spot {
        shelf: super::plan_shelf(bench, bench.book_id("Ch 12.cbz")),
        book: bench.book_id("Ch 12.cbz"),
    };
    bench.resize(Size::new(1_160.0, 760.0));
    let task = bench.app.open_sheet(spot);
    bench.begin(task);
    bench.settle();
    bench.picture("115-sheet-with-skipped-pages");
    bench.key(Named::Escape);
    bench.resize(DRAWING);
    bench.settle();
}

fn notch(y: f32) -> Event {
    Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y },
    })
}

fn page_pictures(bench: &mut Bench) {
    bench.open("Tome 1.cbz");
    if bench.app.reader.as_ref().unwrap().is_strip() {
        bench.letter("l");
    }
    bench.key(Named::ArrowRight);
    bench.quiet();
    bench.picture("120-one-page");
    bench.letter("m");
    bench.quiet();
    bench.picture("121-margins-cut");
    bench.letter("t");
    bench.quiet();
    bench.hover(Point::new(560.0, 540.0));
    bench.picture_with(
        "122-two-pages-controls",
        Some(Point::new(560.0, 440.0)),
        &[],
    );
    for (name, x) in [("129-name-of-a-button", 843.0), ("130-another", 755.0)] {
        bench.hover(Point::new(x, 440.0));
        bench.picture_with(name, Some(Point::new(x, 468.0)), &[]);
    }
    bench.hover(Point::new(560.0, 300.0));
    bench.quiet();
    bench.picture_at("123-thread-of-pages", Point::new(700.0, 556.0));
    bench.hover(Point::new(560.0, 300.0));
    bench.letter("d");
    bench.quiet();
    bench.picture("124-right-to-left");
    bench.letter("d");
    bench.quiet();
    bench.hover(Point::new(400.0, 200.0));
    bench.send(Message::Reading(reading::Message::Do(Action::Loupe(true))));
    bench.settle();
    bench.picture("125-loupe-on-two-pages");
    bench.send(Message::Reading(reading::Message::Do(Action::Loupe(false))));
    for _ in 0..9 {
        bench.key(Named::ArrowRight);
        bench.settle();
        if bench.app.reader.as_ref().unwrap().offered().is_some() {
            break;
        }
    }
    bench.quiet();
    bench.picture("126-page-between-books");
    bench.key(Named::ArrowRight);
    bench.settle();
    for _ in 0..9 {
        if bench.app.reader.as_ref().unwrap().offered().is_some() {
            break;
        }
        bench.key(Named::ArrowRight);
        bench.settle();
    }
    bench.preference(Change::TextSize(TextSize::XLarge));
    bench.quiet();
    bench.picture("127-the-end-large-text");
    bench.preference(Change::TextSize(TextSize::Default));
    bench.key(Named::Escape);
    bench.settle();
    bench.picture("128-the-end-beside");
}
