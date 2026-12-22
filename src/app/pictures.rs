//! Pictures of every screen, to look at them without opening a window:
//!
//! ```text
//! LEVOIRE_PICTURES=/some/folder cargo test --release -- --ignored pictures
//! ```
//!
//! The books in them are drawn here: a few shapes, in the colours of the
//! approved drawing.

use super::tests::Bench;
use super::*;
use crate::archive::tests::Cbz;
use crate::library::natural;
use ::image::codecs::jpeg::JpegEncoder;
use ::image::{Rgb, RgbImage};
use colony_ui::{FontSize, TextSize};
use iced::Point;
use iced::keyboard::key::Named;
use std::fs;

const COLOURS: [u32; 8] = [
    0x3e90c9, 0x9b4a5a, 0xd9a441, 0x4a6b57, 0x6d5a8c, 0xc8745a, 0x2f4a66, 0x87935a,
];
const VIOLET: usize = 4;

fn rgb(color: u32) -> Rgb<u8> {
    let [_, red, green, blue] = color.to_be_bytes();
    Rgb([red, green, blue])
}

fn mixed(from: Rgb<u8>, to: Rgb<u8>, share: f32) -> Rgb<u8> {
    let channel = |index: usize| {
        let (from, to) = (f32::from(from.0[index]), f32::from(to.0[index]));
        (from + (to - from) * share.clamp(0.0, 1.0)) as u8
    };
    Rgb([channel(0), channel(1), channel(2)])
}

fn jpeg(picture: &RgbImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 90)
        .encode_image(picture)
        .unwrap();
    bytes
}

/// A height of mountains between 0 and 1, never twice the same.
fn ridge(x: f32, seed: f32) -> f32 {
    let folds = |x: f32| 1.0 - (x.fract() * 2.0 - 1.0).abs();
    0.55 * folds(x * 1.7 + seed) + 0.3 * folds(x * 4.1 + seed * 2.3) + 0.15 * folds(x * 9.0 + seed)
}

/// A cover: a sky, a sun or a moon, and mountains in the colour of the book.
fn cover(colour: usize, seed: f32) -> Vec<u8> {
    let (width, height) = (600.0, 860.0);
    let main = rgb(COLOURS[colour % 8]);
    let light = mixed(main, Rgb([255; 3]), 0.55);
    let dark = mixed(main, Rgb([10, 14, 24]), 0.55);
    let sun = (width * (0.3 + 0.4 * (seed * 7.0).fract()), height * 0.42);
    jpeg(&RgbImage::from_fn(width as u32, height as u32, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let distance = ((x - sun.0).powi(2) + (y - sun.1).powi(2)).sqrt();
        let down = y / height;
        if down > 0.95 - 0.3 * ridge(x / width, seed) {
            return dark;
        }
        if down > 0.82 - 0.34 * ridge(x / width, seed + 0.4) {
            return main;
        }
        if distance < 92.0 {
            return mixed(light, Rgb([255, 246, 224]), 0.8);
        }
        mixed(main, light, down * 1.3)
    }))
}

/// Three panels of a strip, as in the approved drawing.
fn panels(turn: u32) -> Vec<u8> {
    const WIDTH: u32 = 800;
    const SPACE: u32 = 26;
    let heights = [470, 664, 560];
    let height: u32 = heights.iter().map(|height| height + SPACE).sum();
    let mut page = RgbImage::from_pixel(WIDTH, height, rgb(0x0b0d10));
    let mut top = 0;
    for (index, height) in heights.into_iter().enumerate() {
        for y in 0..height {
            for x in 0..WIDTH {
                let at = (x as f32 / WIDTH as f32, y as f32 / WIDTH as f32);
                let color = panel((index as u32 + turn) % 3, at, height as f32 / WIDTH as f32);
                page.put_pixel(x, top + y, color);
            }
        }
        top += height + SPACE;
    }
    jpeg(&page)
}

fn panel(which: u32, (x, y): (f32, f32), height: f32) -> Rgb<u8> {
    let disc = |centre: (f32, f32), radius: f32| {
        (x - centre.0).powi(2) + (y - centre.1).powi(2) < radius * radius
    };
    let peak = |top: (f32, f32), slope: f32| y > top.1 + (x - top.0).abs() * slope;
    match which {
        0 => {
            if disc((0.806, 0.132), 0.066) {
                rgb(0xffffff)
            } else if peak((0.225, 0.234), 0.62) || peak((0.729, 0.155), 0.85) {
                rgb(0x7d93ad)
            } else {
                rgb(0xd8e3ee)
            }
        }
        1 => {
            let bubble = (0.61..0.93).contains(&x) && (0.147..0.349).contains(&y);
            let tail = (0.65..0.72).contains(&x) && y > 0.34 && y < 0.41 - (x - 0.65);
            let lines = ((0.667..0.876).contains(&x) && (0.209..0.229).contains(&y))
                || ((0.667..0.814).contains(&x) && (0.264..0.283).contains(&y));
            if lines {
                rgb(0x555555)
            } else if bubble || tail {
                rgb(0xffffff)
            } else if disc((0.364, 0.357), 0.155) {
                rgb(0xc8745a)
            } else if (x - 0.364).abs() < 0.178 * ((y - height + 0.17) / 0.17).max(0.0).sqrt() {
                rgb(0x2f4a66)
            } else {
                rgb(0xf3e6d2)
            }
        }
        _ => {
            if peak((0.341, 0.155), 1.59) || peak((0.767, 0.233), 1.55) {
                rgb(0x3e90c9)
            } else {
                rgb(0x26344a)
            }
        }
    }
}

struct Shelfmaker<'a> {
    bench: &'a mut Bench,
    /// What the reader did, written once the books are known.
    read: Vec<(String, Progress)>,
    now: i64,
}

impl Shelfmaker<'_> {
    fn book(&mut self, name: &str, pages: u32, colour: usize) {
        let path = self.bench.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let seed = natural::fold(name).bytes().fold(0_u32, |seed, byte| {
            seed.wrapping_mul(31).wrapping_add(byte.into())
        });
        let mut book = Cbz::new().file("000.jpg", cover(colour, (seed % 97) as f32 / 97.0));
        for page in 1..pages {
            book = book.file(&format!("{page:03}.jpg"), panels(page - 1));
        }
        book.save(&path);
    }

    /// `share` read, the last time so many hours ago.
    fn under_way(&mut self, name: &str, share: f64, hours: i64) {
        let progress = Progress {
            share,
            finished: share >= 1.0,
            opened: Some(self.now - hours * 3_600_000),
            ..Progress::default()
        };
        self.read.push((name.to_string(), progress));
    }

    fn finish(self) {
        self.bench.send(Message::Refresh);
        self.bench.settle();
        let books = self
            .read
            .iter()
            .map(|(name, progress)| (self.bench.book_id(name), *progress))
            .collect();
        self.bench.app.send(Command::SetProgress(books));
        self.bench.settle();
    }
}

const NOVELS: [&str; 30] = [
    "Roman",
    "Tome 3",
    "La Mer",
    "Un hiver",
    "Cendres",
    "Le Phare",
    "Minuit",
    "Racines",
    "Les Îles",
    "Le Vent",
    "Sable",
    "Octobre",
    "Nord",
    "Le Pont",
    "Rouge",
    "Aurore",
    "Au bord",
    "Brume",
    "Aile",
    "Aube",
    "바다의 노래",
    "Le Très Long Voyage de Monsieur Persil",
    "Ambre",
    "Août",
    "Argile",
    "Aval",
    "Balise",
    "Barque",
    "Bleu",
    "Azur",
];

/// The library of the approved drawing.
fn stock(bench: &mut Bench) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let mut maker = Shelfmaker {
        bench,
        read: Vec::new(),
        now,
    };
    for chapter in 1..=80 {
        let name = format!("Série A/Ch {chapter}.cbz");
        let pages = if (11..=14).contains(&chapter) { 6 } else { 1 };
        maker.book(&name, pages, VIOLET);
        if chapter <= 11 {
            maker.under_way(&name, 1.0, 40);
        }
    }
    maker.under_way("Série A/Ch 12.cbz", 0.42, 1);
    for (index, name) in NOVELS.iter().enumerate() {
        let file = format!("{name}/{name}.cbz");
        let colour = [3, 0, 6, 1, 4, 7, 2, 5, 1][index % 9];
        maker.book(&file, if index == 1 { 4 } else { 2 }, colour);
        match index {
            0 => maker.under_way(&file, 0.8, 30),
            1 => {
                maker.under_way(&file, 0.6, 0);
                maker.read.last_mut().unwrap().1.place.position.page = 1;
            }
            2..=14 => maker.under_way(&file, 0.3 + index as f64 / 40.0, 60 + index as i64),
            20 => {}
            _ => maker.under_way(&file, 1.0, 100),
        }
    }
    maker.finish();
}

impl Bench {
    fn book_id(&self, name: &str) -> BookId {
        let library = self.app.library();
        let mut books = library.series.iter().flat_map(|series| &series.books);
        books.find(|book| book.path.ends_with(name)).unwrap().id
    }

    fn picture(&mut self, name: &str) {
        self.picture_with(name, None, &[]);
    }

    /// Draws the window, with the pointer somewhere and after some keys.
    fn picture_with(&mut self, name: &str, pointer: Option<Point>, keys: &[Named]) {
        let folder = std::env::var_os("LEVOIRE_PICTURES").map_or_else(
            || std::env::temp_dir().join("levoire-pictures"),
            PathBuf::from,
        );
        let theme = self.app.theme();
        let mut ui = self.ui();
        if let Some(pointer) = pointer {
            ui.point_at(pointer);
        }
        for key in keys {
            ui.tap_key(*key);
        }
        let snapshot = ui.snapshot(&theme).unwrap();
        // It would be compared with the one of the last time.
        let _ = fs::remove_file(folder.join(format!("{name}-tiny-skia.png")));
        assert!(snapshot.matches_image(folder.join(name)).unwrap());
    }

    fn preference(&mut self, change: Change) {
        self.send(Message::Preference(change));
        self.send(Message::DismissNotice);
        self.settle();
    }

    fn theme(&mut self, family: &'static str, variant: &'static str) {
        self.preference(Change::Theme { family, variant });
    }

    fn hover(&mut self, at: Point) {
        self.point(at, []);
        self.settle();
    }

    fn open(&mut self, name: &str) {
        let id = self.book_id(name);
        let (series, index) = self.app.library().find(id).unwrap();
        let (book, choice) = (series.books[index].clone(), series.choice);
        let task = self.app.open(book, choice);
        self.begin(task);
        self.settle();
    }
}

const DRAWING: Size = Size::new(1_160.0, 560.0);

#[test]
#[ignore = "draws pictures to look at, and compares nothing"]
fn pictures() {
    empty_pictures();

    let mut bench = Bench::new(DRAWING, true);
    stock(&mut bench);
    shelf_pictures(&mut bench);
    book_pictures(&mut bench);
    preference_pictures(&mut bench);
}

fn empty_pictures() {
    let mut bench = Bench::new(DRAWING, false);
    bench.settle();
    bench.picture("20-first-run");
    bench.picture_with("21-first-run-focus", None, &[Named::Tab, Named::Tab]);
    bench.preference(Change::TextSize(TextSize::XLarge));
    bench.preference(Change::FontSize(FontSize::Large));
    bench.resize(Size::new(420.0, 800.0));
    bench.settle();
    bench.picture("22-first-run-small-large-text");
    drop(bench);

    let mut bench = Bench::new(DRAWING, true);
    bench.app.knows_library = false;
    bench.picture("23-searching");
    for name in ["a.cbr", "b.cbr", "c.pdf"] {
        fs::write(bench.books().join(name), "x").unwrap();
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.picture("24-no-cbz");
}

fn shelf_pictures(bench: &mut Bench) {
    bench.picture("01-shelves-1160x560");
    bench.resize(Size::new(1_920.0, 1_080.0));
    bench.settle();
    bench.picture("02-shelves-1920x1080");
    bench.resize(DRAWING);

    for (name, family, variant) in [
        ("03-light-parchment", "parchment", "light"),
        ("04-dark-kaya", "stellar_blade", "kaya"),
        ("05-dark-lily", "stellar_blade", "lily"),
    ] {
        bench.theme(family, variant);
        bench.picture(name);
    }
    bench.preference(Change::HighContrast(true));
    bench.picture("06-dark-high-contrast");
    bench.theme("stellar_blade", "enya");
    bench.picture("07-light-high-contrast");
    bench.preference(Change::HighContrast(false));

    bench.preference(Change::TextSize(TextSize::XLarge));
    bench.preference(Change::FontSize(FontSize::Large));
    bench.resize(Size::new(1_160.0, 900.0));
    bench.settle();
    bench.picture("08-text-168");
    bench.preference(Change::TextSize(TextSize::Default));
    bench.preference(Change::FontSize(FontSize::Default));
    bench.preference(Change::DyslexiaFont(true));
    bench.picture("09-dyslexia");
    bench.preference(Change::DyslexiaFont(false));

    for (name, width, height) in [
        ("10-small-420x700", 420.0, 700.0),
        ("11-tiny-240x300", 240.0, 300.0),
        ("12-huge-3440x1440", 3_440.0, 1_440.0),
    ] {
        bench.resize(Size::new(width, height));
        bench.settle();
        bench.picture(name);
    }
    bench.resize(DRAWING);
    bench.settle();

    bench.send(Message::Language(Language::En));
    bench.picture("13-english");
    bench.send(Message::Language(Language::Fr));

    let spine = Point::new(190.0, 420.0);
    bench.hover(spine);
    bench.picture_with("14-hover-spine", Some(spine), &[]);
    let cover = Point::new(220.0, 200.0);
    bench.hover(cover);
    bench.picture_with("15-hover-cover", Some(cover), &[]);
    let name = Point::new(80.0, 318.0);
    bench.hover(name);
    bench.picture_with("16-hover-name", Some(name), &[]);

    for _ in 0..3 {
        bench.key(Named::ArrowRight);
    }
    bench.key(Named::ArrowDown);
    bench.settle();
    bench.picture("17-keyboard-focus");
    bench.key(Named::F10);
    bench.settle();
    bench.picture_with("18-sheet", None, &[Named::Tab, Named::Tab]);
    bench.key(Named::Escape);
    bench.type_text("a 4");
    bench.settle();
    bench.picture("19-search");
    bench.type_text("zzz");
    bench.settle();
    bench.picture("19-search-nothing");
    bench.key(Named::Escape);
    let series = bench.app.library().find(bench.book_id("Ch 12.cbz"));
    let folder = series.unwrap().0.folder.clone();
    bench.send(Message::Shelves(shelves::Message::Press(Target::Name(
        folder,
    ))));
    bench.resize(Size::new(1_160.0, 860.0));
    bench.settle();
    bench.picture("19-whole-series");
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.resize(DRAWING);
    bench.settle();

    let id = bench.book_id("Ch 30.cbz");
    bench.app.sheet = Some(Sheet::new(id));
    bench.send(Message::Sheet(SheetAction::AllBefore));
    bench.settle();
    bench.picture("19-undo");
    bench.send(Message::Undo);
    bench.settle();
    let damaged = bench.books().join("Abîmé/Abîmé.cbz");
    fs::create_dir_all(damaged.parent().unwrap()).unwrap();
    fs::write(&damaged, "nothing").unwrap();
    fs::rename(
        bench.books().join("Série A/Ch 9.cbz"),
        bench.folder.path().join("away.cbz"),
    )
    .unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.picture("19-missing-and-damaged");
}

fn book_pictures(bench: &mut Bench) {
    bench.open("Ch 12.cbz");
    for _ in 0..4 {
        bench.key(Named::Space);
    }
    bench.settle();
    bench.picture("30-strip");
    bench.hover(Point::new(600.0, 540.0));
    bench.picture_with("31-strip-controls", Some(Point::new(600.0, 540.0)), &[]);
    bench.hover(Point::new(1_152.0, 300.0));
    bench.picture_with("32-thread", Some(Point::new(1_152.0, 300.0)), &[]);
    bench.press(
        iced::keyboard::Key::Character("d".into()),
        iced::keyboard::Modifiers::COMMAND,
    );
    bench.settle();
    bench.send(Message::Reading(reading::Message::Typed(
        "Le pont, la nuit".into(),
    )));
    bench.picture("33-bookmark-note");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    bench.type_text("b");
    bench.settle();
    bench.picture("34-bookmarks");
    bench.key(Named::Escape);
    bench.key(Named::End);
    bench.settle();
    bench.picture("35-between-chapters");
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();

    bench.open("Ch 13.cbz");
    bench.type_text("l");
    bench.settle();
    bench.picture("36-page");
    bench.resize(Size::new(420.0, 760.0));
    bench.settle();
    bench.hover(Point::new(200.0, 740.0));
    bench.picture("37-page-small-controls");
    bench.resize(DRAWING);
    for _ in 0..6 {
        bench.key(Named::ArrowRight);
    }
    bench.settle();
    bench.point(Point::new(600.0, 300.0), []);
    bench.picture("38-end-of-chapter");
    bench.key(Named::Escape);
    bench.type_text("l");
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();

    let broken = bench.books().join("Zut/Zut.cbz");
    fs::create_dir_all(broken.parent().unwrap()).unwrap();
    Cbz::new()
        .file("0.jpg", cover(5, 0.3))
        .file("1.jpg", "not a picture")
        .file("2.jpg", cover(2, 0.7))
        .save(&broken);
    bench.send(Message::Refresh);
    bench.settle();
    bench.open("Zut.cbz");
    bench.key(Named::ArrowRight);
    bench.settle();
    bench.picture("39-damaged-page");
    bench.key(Named::Escape);
    bench.settle();
    bench.open("Abîmé.cbz");
    bench.picture("39-damaged-book");
    bench.key(Named::Escape);
    bench.settle();
    bench.theme("stellar_blade", "kaya");
    bench.open("Ch 12.cbz");
    bench.hover(Point::new(600.0, 540.0));
    bench.picture_with(
        "39-strip-dark-controls",
        Some(Point::new(700.0, 520.0)),
        &[],
    );
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.theme("stellar_blade", "enya");
    bench.settle();
}

fn preference_pictures(bench: &mut Bench) {
    bench.resize(Size::new(1_160.0, 760.0));
    bench.send(Message::TogglePreferences);
    for (name, category) in [
        ("40-preferences", 0),
        ("41-preferences-appearance", 1),
        ("42-preferences-library", 3),
        ("43-preferences-shortcuts", 4),
        ("44-preferences-about", 5),
    ] {
        bench.send(Message::Category(category));
        bench.settle();
        bench.picture_with(name, None, &[Named::Tab]);
    }
    bench.send(Message::TogglePreferences);
}
