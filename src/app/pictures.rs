//! Pictures of every screen, to look at them without opening a window:
//!
//! ```text
//! LEVOIRE_PICTURES=/some/folder cargo test --release -- --ignored pictures
//! ```
//!
//! `LEVOIRE_RENDERER=wgpu` draws them with the graphics card.
//!
//! The books in them are drawn here: a few shapes, in the colours of the
//! approved drawing.

#[cfg(target_os = "linux")]
mod document;
mod novel;
mod strip;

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

impl<'a> Shelfmaker<'a> {
    fn new(bench: &'a mut Bench) -> Self {
        Self {
            bench,
            read: Vec::new(),
            now: now(),
        }
    }

    fn book(&mut self, name: &str, pages: u32, colour: usize) {
        let path = self.bench.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let seed = natural::fold(name).bytes().fold(0_u32, |seed, byte| {
            seed.wrapping_mul(31).wrapping_add(byte.into())
        });
        // Two files that are the same down to the last byte are one book.
        let mut book = Cbz::new()
            .file("name.txt", name)
            .file("000.jpg", cover(colour, (seed % 97) as f32 / 97.0));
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
            .map(|(name, progress)| (self.bench.book_id(name), progress.clone()))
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

fn now() -> i64 {
    let age = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    age.unwrap().as_millis() as i64
}

/// The library of the approved drawing.
fn stock(bench: &mut Bench) {
    let mut maker = Shelfmaker {
        bench,
        read: Vec::new(),
        // Everything was there before it was read.
        now: now() + 2 * 3_600_000,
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
    bench.send(Message::DismissNotice);
}

impl Bench {
    fn book_id(&self, name: &str) -> BookId {
        let library = self.app.library();
        let mut books = library.series.iter().flat_map(|series| &series.books);
        books
            .find(|book| book.path.ends_with(name))
            .unwrap_or_else(|| panic!("{name} is not in the library"))
            .id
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
        // For what the window does of them, which the picture below does not see.
        let mut ui = self.ui();
        for key in keys {
            ui.tap_key(*key);
        }
        let messages: Vec<_> = ui.into_messages().collect();
        for message in messages {
            self.send(message);
        }
        fs::create_dir_all(&folder).unwrap();
        let picture = self.draw(2.0, pointer, keys);
        picture.save(folder.join(format!("{name}.png"))).unwrap();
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
        let task = self.app.open(book, choice, None);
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
    drop(bench);

    let mut bench = Bench::new(DRAWING, true);
    long_names(&mut bench);
    long_name_pictures(&mut bench);
    drop(bench);

    let mut bench = Bench::new(DRAWING, true);
    white_covers(&mut bench);
    drop(bench);

    truth_pictures();
    strip::strip_pictures();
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
    for name in ["a.epub", "b.epub", "c.mobi"] {
        fs::write(bench.books().join(name), "x").unwrap();
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.picture("24-no-book");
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
    bench.key(Named::ArrowLeft);
    bench.settle();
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
        shelves::Shelf::Series(folder),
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
    bench.send(Message::Language(Language::En));
    bench.picture("31-strip-controls-english");
    bench.send(Message::Language(Language::Fr));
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
    bench.type_text("l");
    bench.settle();
    bench.picture("39-damaged-page-in-a-strip");
    bench.type_text("l");
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    bench.open("Abîmé.cbz");
    bench.picture_with("39-damaged-book", None, &[Named::Tab]);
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

/// Series as people have them: long names, accents, Korean, many chapters.
const SERIES: [(&str, usize, usize); 12] = [
    ("Solo Leveling", 120, 112),
    ("Omniscient Reader's Viewpoint", 30, 7),
    ("Tower of God", 9, 0),
    ("The Beginning After the End", 45, 1),
    ("Lookism", 3, 2),
    ("Noblesse", 2, 0),
    ("Sweet Home", 14, 5),
    ("Vagabond", 7, 3),
    ("나 혼자만 레벨업", 20, 4),
    ("Berserk", 41, 1),
    (
        "Le Très Long Voyage de Monsieur Persil au Pays des Merveilles",
        6,
        1,
    ),
    ("One Piece", 12, 0),
];

fn long_names(bench: &mut Bench) {
    let mut maker = Shelfmaker {
        bench,
        read: Vec::new(),
        now: 1_790_000_000_000,
    };
    for (index, (name, count, at)) in SERIES.into_iter().enumerate() {
        let word = if [7, 9, 11].contains(&index) {
            "T"
        } else {
            "Ch."
        };
        for chapter in 1..=count {
            let file = format!("{name}/{name} {word}{chapter}.cbz");
            maker.book(&file, 2, index);
            if chapter < at {
                maker.under_way(&file, 1.0, 100);
            } else if chapter == at {
                maker.under_way(&file, 0.2 + index as f64 / 14.0, index as i64 + 1);
            }
        }
    }
    maker.finish();
}

fn long_name_pictures(bench: &mut Bench) {
    bench.picture("50-long-names");
    for (name, width, height) in [
        ("51-long-names-1920x1080", 1_920.0, 1_080.0),
        ("52-long-names-3440x1440", 3_440.0, 1_440.0),
    ] {
        bench.resize(Size::new(width, height));
        bench.settle();
        bench.picture(name);
    }
    bench.resize(DRAWING);
    bench.settle();

    let one_read = bench.app.library().find(bench.book_id("Lookism Ch.1.cbz"));
    let folder = one_read.unwrap().0.folder.clone();
    bench.send(Message::Shelves(shelves::Message::Press(Target::Name(
        shelves::Shelf::Series(folder),
    ))));
    bench.settle();
    bench.picture("53-series-with-one-read");
    bench.key(Named::Escape);

    bench.open("Tower of God Ch.9.cbz");
    bench.picture("54-first-of-a-series");
    bench.key(Named::End);
    bench.settle();
    bench.picture("55-jumped-to-the-end");
    bench.key(Named::Space);
    bench.settle();
    bench.picture_with("56-end-of-the-last", None, &[Named::Tab]);
    let bottom = Point::new(600.0, 540.0);
    bench.hover(bottom);
    bench.picture_with("57-end-with-the-controls", Some(bottom), &[]);
    bench.key(Named::Space);
    bench.settle();

    let id = bench.book_id("Solo Leveling Ch.112.cbz");
    bench.app.sheet = Some(Sheet::new(id));
    bench.send(Message::Sheet(SheetAction::FromStart));
    bench.settle();
    bench.picture("58-from-the-start");
    bench.key(Named::Escape);
    bench.settle();
    bench.picture("59-place-left");
    bench.send(Message::Undo);
    bench.settle();

    let mut folders = bench.app.prefs.folders.clone();
    let away = "/run/media/tester/Disque Externe 4 To/Lectures/BD et manhwa";
    folders.push(away.into());
    fs::write(bench.books().join("a.mobi"), "x").unwrap();
    fs::write(bench.books().join("b.epub"), "x").unwrap();
    bench.app.send(Command::SetFolders(folders));
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.picture("60-folder-away");
    bench.resize(Size::new(600.0, 560.0));
    bench.settle();
    bench.picture("61-folder-away-600");
    bench.key(Named::ArrowDown);
    for _ in 0..12 {
        bench.key(Named::PageDown);
        bench.settle();
    }
    bench.picture("62-foot-600");

    bench.preference(Change::TextSize(TextSize::XLarge));
    bench.preference(Change::FontSize(FontSize::Large));
    bench.send(Message::DismissTrouble);
    bench.resize(Size::new(420.0, 600.0));
    bench.key(Named::Home);
    bench.settle();
    bench.picture("63-small-large-text");
    bench.type_text("solo");
    bench.settle();
    bench.picture("64-search-small-large-text");
    bench.type_text("zzz");
    bench.settle();
    bench.picture("65-search-nothing-small-large-text");
    bench.key(Named::Escape);
    bench.send(Message::TogglePreferences);
    for (name, category) in [("66-preferences-small", 3), ("67-shortcuts-small", 4)] {
        bench.send(Message::Category(category));
        bench.settle();
        bench.picture(name);
    }
    bench.send(Message::TogglePreferences);
    bench.preference(Change::TextSize(TextSize::Default));
    bench.preference(Change::FontSize(FontSize::Default));
}

/// Covers with a title of their own at the top, one of them wide.
fn white_covers(bench: &mut Bench) {
    for (name, width, height) in [("Akira", 600, 860), ("Paysage", 900, 600)] {
        let page = jpeg(&RgbImage::from_fn(width, height, |x, y| {
            let is_title = (60..160).contains(&y) && (x / 24) % 3 != 0 && x > 60 && x < width - 60;
            if is_title {
                Rgb([20, 20, 20])
            } else if y > height / 2 && (x + y) % 90 < 8 {
                Rgb([200, 60, 60])
            } else {
                Rgb([250, 250, 250])
            }
        }));
        let path = bench.books().join(format!("{name}/{name}.cbz"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let book = Cbz::new().file("0.jpg", &page).file("1.jpg", &page);
        book.file("2.jpg", &page).save(&path);
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.open("Akira.cbz");
    bench.picture("70-first-opening-of-all");
    bench.hover(Point::new(600.0, 540.0));
    bench.picture("71-page-controls");
    for _ in 0..3 {
        bench.key(Named::ArrowRight);
    }
    bench.settle();
    bench.point(Point::new(600.0, 300.0), []);
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(12)));
    bench.settle();
    bench.picture("72-end-of-a-single-book");
    bench.key(Named::Enter);
    bench.settle();
    for name in ["Paysage.cbz", "Akira.cbz"] {
        bench.open(name);
        bench.key(Named::ArrowRight);
        bench.key(Named::Escape);
        bench.settle();
    }
    bench.key(Named::ArrowRight);
    bench.settle();
    bench.picture_with("73-white-covers", None, &[Named::Tab]);
}

/// The other test only draws these: they take less time.
#[test]
#[ignore = "draws pictures to look at, and compares nothing"]
fn pictures_of_the_truth() {
    truth_pictures();
}

/// Series with all that a shelf can say: volumes, new chapters, absent ones,
/// files that are gone, bookmarks.
fn truth_pictures() {
    let mut bench = Bench::new(DRAWING, true);
    let mut books = Shelfmaker::new(&mut bench);
    for chapter in (1..=80).filter(|chapter| *chapter != 64) {
        let pages = if chapter > 60 { 4 } else { 1 };
        books.book(&format!("Série A/Ch {chapter}.cbz"), pages, VIOLET);
    }
    for volume in 1..=12 {
        books.book(&format!("Le Long Hiver/Tome {volume}.cbz"), 2, 0);
    }
    for (index, name) in NOVELS[..8].iter().enumerate() {
        books.book(&format!("{name}.cbz"), 2, index);
    }
    books.finish();

    // Read after these came, and before the next ones do.
    let mut reading = Shelfmaker::new(&mut bench);
    for chapter in 1..63 {
        reading.under_way(&format!("Série A/Ch {chapter}.cbz"), 1.0, 200);
    }
    for volume in 1..=4 {
        reading.under_way(&format!("Le Long Hiver/Tome {volume}.cbz"), 1.0, 0);
    }
    reading.now += 1;
    reading.under_way("Série A/Ch 63.cbz", 0.45, 0);
    reading.finish();

    // What happened since: files that are gone, bookmarks, new chapters.
    let away = bench.folder.path().join("away");
    fs::create_dir(&away).unwrap();
    for name in ["Série A/Ch 58.cbz", "Le Long Hiver/Tome 3.cbz"] {
        let gone = bench.books().join(name);
        fs::rename(&gone, away.join(gone.file_name().unwrap())).unwrap();
    }
    for name in ["Ch 61.cbz", "Tome 2.cbz"] {
        bench.app.send(Command::AddBookmark(
            bench.book_id(name),
            crate::library::NewMark {
                place: Place::default(),
                note: "Le pont".into(),
                ..Default::default()
            },
        ));
    }
    let mut maker = Shelfmaker::new(&mut bench);
    maker.book("Série A/Ch 81.cbz", 1, VIOLET);
    maker.book("Le Long Hiver/Tome 13.cbz", 1, 0);
    maker.book("Le Long Hiver/Tome 14.cbz", 1, 0);
    maker.finish();
    bench.send(Message::DismissNotice);
    bench.settle();

    bench.picture("80-truth");
    for (name, family, variant) in [
        ("81-truth-parchment", "parchment", "light"),
        ("81-truth-kaya", "stellar_blade", "kaya"),
        ("81-truth-lily", "stellar_blade", "lily"),
    ] {
        bench.theme(family, variant);
        bench.picture(name);
    }
    bench.preference(Change::HighContrast(true));
    bench.picture("82-truth-dark-high-contrast");
    bench.theme("stellar_blade", "enya");
    bench.picture("82-truth-light-high-contrast");
    bench.preference(Change::HighContrast(false));
    for (name, width, height) in [
        ("83-truth-200x400", 200.0, 400.0),
        ("83-truth-420x800", 420.0, 800.0),
        ("83-truth-1920x1080", 1_920.0, 1_080.0),
        ("83-truth-3440x1440", 3_440.0, 1_440.0),
    ] {
        bench.resize(Size::new(width, height));
        bench.settle();
        bench.picture(name);
    }
    bench.preference(Change::TextSize(TextSize::XLarge));
    bench.preference(Change::FontSize(FontSize::Large));
    bench.resize(Size::new(1_160.0, 900.0));
    bench.settle();
    bench.picture("83-truth-text-168");
    bench.preference(Change::TextSize(TextSize::Default));
    bench.preference(Change::FontSize(FontSize::Default));
    bench.resize(DRAWING);
    bench.settle();
    bench.send(Message::Language(Language::En));
    bench.picture("83-truth-english");
    bench.send(Message::Language(Language::Fr));

    // A volume: under the keyboard, then opened.
    let series = |bench: &Bench, name: &str| {
        let (series, _) = bench.app.library().find(bench.book_id(name)).unwrap();
        series.folder.clone()
    };
    let spot = |bench: &Bench, name: &str| Spot {
        shelf: shelves::Shelf::Series(series(bench, name)),
        book: bench.book_id(name),
    };
    let first = spot(&bench, "Série A/Ch 1.cbz");
    let _ = bench.app.shelves.set_focus(Some(first.clone()));
    bench.settle();
    bench.picture("84-volume-focus");
    bench.key(Named::Enter);
    bench.settle();
    bench.picture("85-volume-opened");
    bench.resize(Size::new(1_160.0, 1_000.0));
    bench.settle();
    bench.picture("85-volume-opened-high");
    bench.resize(DRAWING);
    bench.settle();
    bench.key(Named::Escape);
    let _ = bench.app.shelves.set_focus(None);
    bench.settle();
    bench.type_text("ch 5");
    bench.settle();
    bench.picture("86-search-with-volumes");
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    let folder = series(&bench, "Série A/Ch 1.cbz");
    bench.send(Message::Shelves(shelves::Message::Press(Target::Name(
        shelves::Shelf::Series(folder),
    ))));
    bench.resize(Size::new(1_160.0, 860.0));
    bench.settle();
    bench.picture("87-whole-series");
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();

    sheet_pictures(&mut bench);
    secret_pictures(&mut bench);
    copy_pictures(&mut bench);
    drop(bench);

    lost_pictures();
}

#[test]
#[ignore = "draws pictures to look at, and compares nothing"]
fn pictures_of_what_is_lost() {
    lost_pictures();
}

/// A series that has just received eight chapters, then lost many files, and a
/// file that is damaged.
fn lost_pictures() {
    let mut bench = Bench::new(DRAWING, true);
    let mut books = Shelfmaker::new(&mut bench);
    for chapter in (1..=70).filter(|chapter| *chapter != 12) {
        books.book(&format!("Série A/Ch {chapter}.cbz"), 1, VIOLET);
    }
    for volume in 1..=12 {
        books.book(&format!("Le Long Hiver/Tome {volume}.cbz"), 2, 0);
    }
    books.finish();
    let mut reading = Shelfmaker::new(&mut bench);
    for chapter in (1..63).filter(|chapter| *chapter != 12) {
        reading.under_way(&format!("Série A/Ch {chapter}.cbz"), 1.0, 200);
    }
    reading.now += 1;
    reading.under_way("Série A/Ch 63.cbz", 0.45, 0);
    reading.finish();
    let mut maker = Shelfmaker::new(&mut bench);
    for chapter in 71..=78 {
        maker.book(&format!("Série A/Ch {chapter}.cbz"), 1, VIOLET);
    }
    maker.finish();
    bench.send(Message::DismissNotice);
    bench.settle();
    bench.picture("95-many-new");

    let focus = |bench: &mut Bench, name: &str| {
        let id = bench.book_id(name);
        let shelf = plan_shelf(bench, id);
        let _ = bench.app.shelves.set_focus(Some(Spot { shelf, book: id }));
        bench.settle();
    };
    focus(&mut bench, "Série A/Ch 78.cbz");
    bench.picture("95-many-new-card");

    let folder = bench.books().join("Série A");
    for chapter in 40..63 {
        fs::remove_file(folder.join(format!("Ch {chapter}.cbz"))).unwrap();
    }
    bench.send(Message::Refresh);
    bench.settle();
    let _ = bench.app.shelves.set_focus(None);
    bench.picture("96-many-gone");
    focus(&mut bench, "Série A/Ch 45.cbz");
    bench.picture("96-many-gone-card");
    let marked = bench.book_id("Série A/Ch 5.cbz");
    bench.app.send(Command::AddBookmark(
        marked,
        crate::library::NewMark {
            place: Place::default(),
            note: String::new(),
            ..Default::default()
        },
    ));
    bench.settle();
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);
    let _ = bench.app.shelves.set_focus(None);
    for (name, width, height) in [
        ("97-lost-240x400", 240.0, 400.0),
        ("97-lost-420x700", 420.0, 700.0),
        ("97-lost-1920x1080", 1_920.0, 1_080.0),
    ] {
        bench.resize(Size::new(width, height));
        bench.settle();
        bench.picture(name);
    }
    bench.resize(Size::new(420.0, 700.0));
    bench.settle();
    focus(&mut bench, "Série A/Ch 5.cbz");
    bench.picture("97-lost-card");
    bench.theme("stellar_blade", "kaya");
    bench.picture("97-lost-card-dark");
    bench.theme("stellar_blade", "enya");
    bench.resize(DRAWING);
    bench.settle();

    let path = bench.books().join("Le Long Hiver/Tome 5.cbz");
    let mut book = Cbz::new();
    for page in 0..8 {
        book = book.file(&format!("{page:03}.jpg"), cover(page, 0.1 * page as f32));
    }
    let whole = book.bytes();
    fs::write(&path, &whole[..whole.len() / 2]).unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);
    focus(&mut bench, "Tome 5.cbz");
    bench.picture("98-damaged-card");
    bench.app.sheet = Some(Sheet::new(bench.book_id("Tome 5.cbz")));
    bench.picture("98-damaged-sheet");
    bench.app.sheet = None;
    bench.open("Tome 5.cbz");
    bench.picture("98-damaged-opened");
    for _ in 0..9 {
        bench.key(Named::ArrowRight);
        bench.settle();
        if bench.app.reader.as_ref().unwrap().offered().is_some() {
            break;
        }
    }
    bench.picture("98-damaged-end");
    bench.type_text("l");
    bench.settle();
    bench.key(Named::End);
    bench.settle();
    bench.picture("98-damaged-end-of-strip");

    // The page of the place is in the part that is lost.
    bench.app.reader = None;
    let book = bench.book_id("Tome 5.cbz");
    let mut place = Place::default();
    place.position.page = 6;
    let share = 0.8;
    bench.app.send(Command::SavePlace {
        book,
        place,
        share,
        is_read: false,
    });
    bench.settle();
    bench.type_text("l");
    bench.app.reader = None;
    bench.open("Tome 5.cbz");
    bench.picture("99-page-lost");
}

fn plan_shelf(bench: &Bench, book: BookId) -> shelves::Shelf {
    let (series, _) = bench.app.library().find(book).unwrap();
    shelves::Shelf::Series(series.folder.clone())
}

fn sheet_pictures(bench: &mut Bench) {
    let copy = bench.books().join("Sauvegarde/Série A");
    fs::create_dir_all(&copy).unwrap();
    let original = bench.books().join("Série A/Ch 70.cbz");
    fs::copy(original, copy.join("Ch 70.cbz")).unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);
    for (name, book) in [
        ("88-sheet-unread", "Ch 70.cbz"),
        ("88-sheet-missing", "Ch 58.cbz"),
        ("88-sheet-under-way", "Ch 63.cbz"),
        ("88-sheet-new", "Tome 13.cbz"),
    ] {
        let id = bench.book_id(book);
        bench.app.sheet = Some(Sheet::new(id));
        bench.app.send(Command::ListBookmarks(id));
        bench.settle();
        bench.picture(name);
    }
    bench.app.sheet = None;
    let gone = bench.books().join("Le Long Hiver");
    fs::rename(&gone, bench.folder.path().join("hiver")).unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.app.sheet = Some(Sheet::new(bench.book_id("Tome 2.cbz")));
    bench.settle();
    bench.picture("89-sheet-missing-series");
    bench.app.sheet = None;
    bench.settle();
}

fn secret_pictures(bench: &mut Bench) {
    bench.resize(DRAWING);
    bench.app.sheet = Some(Sheet::new(bench.book_id("Ch 63.cbz")));
    bench.send(Message::Sheet(SheetAction::Secretly));
    bench.settle();
    bench.key(Named::Space);
    bench.settle();
    bench.picture("90-secret");
    let bottom = Point::new(600.0, 540.0);
    bench.hover(bottom);
    bench.picture_with("90-secret-controls", Some(bottom), &[]);
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();
}

fn copy_pictures(bench: &mut Bench) {
    // The one that closing the program makes.
    let copy = bench
        .folder
        .path()
        .join("data/backups/library-2026-12-01.db");
    bench.send(Message::Copies(CopiesMessage::SavePicked(Some(copy))));
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.resize(Size::new(1_160.0, 860.0));
    bench.send(Message::TogglePreferences);
    bench.send(Message::Category(3));
    bench.settle();
    bench.picture("91-copies");
    bench.send(Message::Copies(CopiesMessage::Choose));
    bench.settle();
    bench.picture_with("92-copies-to-choose", None, &[Named::Tab; 5]);
    let Copies::Choosing(Some(copies)) = &bench.app.copies else {
        panic!("{:?}", bench.app.copies);
    };
    let first = copies[0].path.clone();
    bench.send(Message::Copies(CopiesMessage::Look(first)));
    bench.settle();
    bench.picture("93-copy-chosen");
    bench.theme("stellar_blade", "kaya");
    bench.picture("93-copy-chosen-dark");
    bench.resize(Size::new(420.0, 900.0));
    bench.settle();
    bench.picture("93-copy-chosen-small");
    bench.theme("stellar_blade", "enya");
    bench.send(Message::Copies(CopiesMessage::Cancel));

    bench.send(Message::Category(0));
    bench.send(Message::ToggleSection("elsewhere"));
    bench.settle();
    bench.picture("94-elsewhere-small");
    bench.resize(Size::new(1_160.0, 860.0));
    bench.settle();
    bench.picture("94-elsewhere");
    bench.send(Message::Language(Language::En));
    bench.picture("94-elsewhere-english");
    bench.send(Message::Language(Language::Fr));
    bench.send(Message::TogglePreferences);
}
